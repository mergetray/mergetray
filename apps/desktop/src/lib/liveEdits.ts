/**
 * Code being written, for the Code tab. The worktree is read while agents
 * work; each file that changed since the last look types its new lines into
 * its own card in the file list, one file after another. Until its turn, a
 * changed file shows its last version and a new file stays out of the list.
 */
import type { AgentTask } from "../bindings/AgentTask";
import type { AgentTaskKind } from "../bindings/AgentTaskKind";
import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";
import type { StreamCode } from "../bindings/StreamCode";
import { WEBSITE_DEMO } from "./websiteDemo";

export interface LiveEdit {
  key: string;
  /** The session whose edit tool marked the file; null for a change read from the worktree. */
  sessionId: string | null;
  path: string;
  /**
   * `in_progress` marks a file an agent's edit tool is writing; `completed`
   * is a change read from the worktree, to type out.
   */
  status: "in_progress" | "completed";
  /** The tool call that marked the file, for an in-progress mark. */
  itemId: string | null;
  /** The file as the list showed it before this change: null for a new file. */
  before: CodeFile | null;
  /** The file once changed. */
  after: CodeFile | null;
  /** The changed file's diff lines, in order. */
  lines: CodeLine[];
  /** Lines that were there already: they appear whole instead of typing. */
  settled: ReadonlySet<number>;
  /** When typing starts: null for an in-progress mark. */
  typeFrom: number | null;
  typeFor: number;
}

type LivePhase = "writing" | "typing" | "done";

/** Files with more diff lines than this show at once, without typing. */
const MAX_LINES = 1500;
// The website's demo types slower, so a visitor can read along.
const MS_PER_CHAR = WEBSITE_DEMO ? 14 : 6;
const MIN_TYPING_MS = 400;
const MAX_TYPING_MS = WEBSITE_DEMO ? 4000 : 2400;
const NOTHING_SETTLED: ReadonlySet<number> = new Set();
/** The most line pairs compared to match a file's lines with its last look's. */
const MAX_MATCH_CELLS = MAX_LINES * MAX_LINES;
/** How often the worktree is read while an agent works, at first and at most. */
const LOOK_MS = 2000;
const MAX_LOOK_MS = 16000;

/**
 * How long to wait before the next look at the worktree: soon after a change,
 * then less often while nothing changes.
 */
export function nextLookDelay(delay: number | null, changed: boolean): number {
  if (delay === null || changed) return LOOK_MS;
  return Math.min(MAX_LOOK_MS, delay * 2);
}

/** What typing costs: each added character, and each added line's end. */
const cost = (line: CodeLine, index: number, settled: ReadonlySet<number>) =>
  line.kind === "addition" && !settled.has(index) ? Array.from(line.text).length + 1 : 0;

/** How long typing out these lines takes: longer edits type faster, within bounds. */
function typingDuration(
  lines: readonly CodeLine[],
  settled: ReadonlySet<number> = NOTHING_SETTLED,
): number {
  const chars = lines.reduce((total, line, index) => total + cost(line, index, settled), 0);
  return Math.min(MAX_TYPING_MS, Math.max(MIN_TYPING_MS, chars * MS_PER_CHAR));
}

/**
 * The lines showing `elapsed` milliseconds into typing them out. Unchanged,
 * removed, and settled lines appear whole when reached; added lines type in,
 * the last one partly. Whole lines are the same objects, so they don't redraw.
 */
export function typedLines(
  lines: CodeLine[],
  elapsed: number,
  duration: number,
  settled: ReadonlySet<number> = NOTHING_SETTLED,
): { lines: CodeLine[]; done: boolean } {
  if (elapsed >= duration) return { lines, done: true };
  const total = lines.reduce((sum, line, index) => sum + cost(line, index, settled), 0);
  let budget = Math.floor((total * Math.max(0, elapsed)) / duration);
  const shown: CodeLine[] = [];
  for (const [index, line] of lines.entries()) {
    const price = cost(line, index, settled);
    if (budget >= price) {
      shown.push(line);
      budget -= price;
    } else {
      shown.push({ ...line, text: Array.from(line.text).slice(0, budget).join("") });
      break;
    }
  }
  return { lines: shown, done: false };
}

/** Where an edit is: being written (or waiting its turn), typing out, or done. */
export function phaseOf(edit: LiveEdit, now: number): LivePhase {
  if (edit.typeFrom === null || now < edit.typeFrom) return "writing";
  return now < edit.typeFrom + edit.typeFor ? "typing" : "done";
}

/** Whether a session's task is merging, rebasing, or resolving merge conflicts. */
export function isMergeTask(
  task: { kind: AgentTask["kind"]; purpose?: AgentTaskKind } | null,
): boolean {
  if (task === null) return false;
  const kind = task.kind === "definition" ? task.purpose : task.kind;
  return (
    kind === "resolve_merge_conflicts" || kind === "merge_base_branch" || kind === "rebase_branch"
  );
}

/** Whether a git operation or unresolved conflict is active in the worktree. */
export function hasConflictOrMerge(
  code: Pick<StreamCode, "operationInProgress" | "files"> | null,
): boolean {
  if (code === null) return false;
  return code.operationInProgress || code.files.some((file) => file.conflicted);
}

/** Reviews read code and merge/conflict tasks pause live typing; every other session may write it. */
export function writesCode(
  task: { kind: AgentTask["kind"]; purpose?: AgentTaskKind } | null,
): boolean {
  if (task === null) return true;
  if (isMergeTask(task)) return false;
  const kind = task.kind === "definition" ? task.purpose : task.kind;
  return kind !== "local_review" && kind !== "review_pull_request";
}

/** An agent's edit tool started on these files: mark them as being written. */
export function writingStarted(
  edits: readonly LiveEdit[],
  sessionId: string,
  itemId: string,
  paths: readonly string[],
): LiveEdit[] {
  return [
    ...edits,
    ...paths.map((path) => ({
      key: `${itemId}\n${path}`,
      sessionId,
      path,
      status: "in_progress" as const,
      itemId,
      before: null,
      after: null,
      lines: [],
      settled: NOTHING_SETTLED,
      typeFrom: null,
      typeFor: 0,
    })),
  ];
}

/** The edit tool finished: the worktree shows what it did. */
export function writingFinished(edits: readonly LiveEdit[], itemId: string): LiveEdit[] {
  return edits.filter((edit) => edit.itemId !== itemId);
}

const lineKey = (line: CodeLine) => `${line.kind}\n${line.text}`;

/**
 * Which of `lines` the last look had already: the longest run of them, in
 * order, found among `previous`, so a common line (a brace, a blank) only
 * counts where it stayed.
 */
function stayed(previous: readonly CodeLine[], lines: readonly CodeLine[]): Set<number> {
  const a = previous.map(lineKey);
  const b = lines.map(lineKey);
  const matched = new Set<number>();
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) {
    matched.add(start);
    start += 1;
  }
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA -= 1;
    endB -= 1;
    matched.add(endB);
  }
  const n = endA - start;
  const m = endB - start;
  if (n === 0 || m === 0 || n * m > MAX_MATCH_CELLS) return matched;
  // Longest common run of what's left, from the end: cell (i, j) covers
  // a[start + i..endA) against b[start + j..endB).
  const width = m + 1;
  const table = new Uint16Array((n + 1) * width);
  const at = (i: number, j: number) => table[i * width + j] ?? 0;
  for (let i = n - 1; i >= 0; i -= 1) {
    for (let j = m - 1; j >= 0; j -= 1) {
      table[i * width + j] =
        a[start + i] === b[start + j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
    }
  }
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[start + i] === b[start + j]) {
      matched.add(start + j);
      i += 1;
      j += 1;
    } else if (at(i + 1, j) >= at(i, j + 1)) i += 1;
    else j += 1;
  }
  return matched;
}

/** Whether any file was added, removed, or changed between two looks. */
export function worktreeChanged(before: readonly CodeFile[], after: readonly CodeFile[]): boolean {
  if (before.length !== after.length) return true;
  const earlier = new Map(before.map((file) => [file.path, file]));
  return after.some((file) => {
    const previous = earlier.get(file.path);
    return previous === undefined || JSON.stringify(previous.hunks) !== JSON.stringify(file.hunks);
  });
}

/**
 * Files that changed in the worktree since the last look (`before`; null for
 * the first look, which only sets where things stand). Each types out after
 * whatever is typing already, its lines from the last look settled.
 */
export function worktreeEdits(
  edits: readonly LiveEdit[],
  before: readonly CodeFile[] | null,
  after: readonly CodeFile[],
  now: number,
): LiveEdit[] {
  if (before === null) return [...edits];
  const earlier = new Map(before.map((file) => [file.path, file]));
  let free = edits.reduce(
    (latest, edit) =>
      edit.typeFrom === null ? latest : Math.max(latest, edit.typeFrom + edit.typeFor),
    now,
  );
  const changed: LiveEdit[] = [];
  for (const file of after) {
    const previous = earlier.get(file.path) ?? null;
    if (previous && JSON.stringify(previous.hunks) === JSON.stringify(file.hunks)) continue;
    const lines = file.hunks.flatMap((hunk) => hunk.lines);
    const typing = !file.binary && lines.length <= MAX_LINES;
    const settled = new Set<number>();
    if (typing && previous) {
      const had = stayed(
        previous.hunks.flatMap((hunk) => hunk.lines),
        lines,
      );
      for (const index of had) if (lines[index]?.kind !== "context") settled.add(index);
    }
    const typeFor = typing ? typingDuration(lines, settled) : 0;
    changed.push({
      key: `worktree:${String(now)}\n${file.path}`,
      // Agents edit from the shell too, so a change can't be put down to one.
      sessionId: null,
      path: file.path,
      status: "completed",
      itemId: null,
      before: previous,
      after: file,
      lines,
      settled,
      typeFrom: free,
      typeFor,
    });
    free += typeFor;
  }
  const paths = new Set(changed.map((edit) => edit.path));
  return [
    ...edits.filter((edit) => edit.status !== "in_progress" || !paths.has(edit.path)),
    ...changed,
  ];
}

/** A version of a listed file, with the list's own comments and staging. */
const asListed = (version: CodeFile, listed: CodeFile): CodeFile =>
  version === listed ? listed : { ...version, staging: listed.staging, comments: listed.comments };

/** A card for a file an edit tool is writing that the list doesn't have yet. */
const unlisted = (path: string): CodeFile => ({
  path,
  oldPath: null,
  isNew: true,
  staging: null,
  binary: false,
  conflicted: false,
  additions: 0,
  deletions: 0,
  hunks: [],
  comments: [],
});

/**
 * The file list as it should show right now: a file typing out shows the
 * version being typed (with its edit), one waiting its turn shows its last
 * version (or stays out, if new), and one an edit tool is writing is marked,
 * after the list if the list doesn't have it yet. Comments and staging always
 * come from the list.
 */
export function liveFiles(
  files: readonly CodeFile[],
  edits: readonly LiveEdit[],
  now: number,
): { file: CodeFile; live: LiveEdit | null }[] {
  // The first edit for each path not yet done decides how it shows.
  const current = new Map<string, LiveEdit>();
  for (const edit of edits) {
    if (!current.has(edit.path) && phaseOf(edit, now) !== "done") current.set(edit.path, edit);
  }
  const rows = files.flatMap((file): { file: CodeFile; live: LiveEdit | null }[] => {
    const edit = current.get(file.path);
    if (edit === undefined) return [{ file, live: null }];
    if (edit.status === "in_progress") return [{ file, live: edit }];
    if (phaseOf(edit, now) === "typing")
      return [{ file: asListed(edit.after ?? file, file), live: edit }];
    return edit.before === null ? [] : [{ file: asListed(edit.before, file), live: null }];
  });
  const listed = new Set(files.map((file) => file.path));
  for (const edit of current.values()) {
    if (edit.status === "in_progress" && !listed.has(edit.path))
      rows.push({ file: unlisted(edit.path), live: edit });
  }
  return rows;
}

/** Sessions that stopped working leave their in-progress marks behind: drop those. */
export function editsEnded(edits: readonly LiveEdit[], active: ReadonlySet<string>): LiveEdit[] {
  return edits.filter(
    (edit) =>
      edit.status !== "in_progress" || (edit.sessionId !== null && active.has(edit.sessionId)),
  );
}

/** Edits done typing are gone. */
export function pruneEdits(edits: LiveEdit[], now: number): LiveEdit[] {
  const kept = edits.filter((edit) => edit.typeFrom === null || phaseOf(edit, now) !== "done");
  return kept.length === edits.length ? edits : kept;
}

/** The next moment an edit starts or stops typing, for scheduling a redraw. */
export function nextChange(edits: readonly LiveEdit[], now: number): number | null {
  const later = edits
    .flatMap((edit) =>
      edit.typeFrom === null ? [] : [edit.typeFrom, edit.typeFrom + edit.typeFor],
    )
    .filter((moment) => moment > now);
  return later.length === 0 ? null : Math.min(...later);
}
