/**
 * Someone's own edit, such as one made on the Design canvas, landing in the
 * Code tab: the old value is deleted and the new one typed in place, rows that
 * come or go slide, and a file's card arrives with its first change and leaves
 * with its last. (Code agents write types out in `liveEdits`.)
 */
import type { CodeFile } from "../bindings/CodeFile";
import type { CodeLine } from "../bindings/CodeLine";
import type { DiffItem } from "./diffRows";

/** A row of the diff at one moment. */
export interface TypedRow {
  /** The same row keeps its id as the diff around it changes. */
  id: string;
  item: DiffItem;
  /** Sliding open or closed, or an unchanged line turning into a removed one. */
  motion: "in" | "out" | "turn" | null;
  /** How many characters come before the caret, in the line being typed. */
  caret: number | null;
}

interface PlannedRow extends TypedRow {
  /** The line before its turn to change, when it isn't just there. */
  was: CodeLine | null;
  typing: {
    from: string[];
    to: string[];
    start: number;
    step: number;
    keep: number;
    cut: number;
  } | null;
}

export interface TypingPlan {
  rows: PlannedRow[];
  /** When the typing is over and what's leaving closes. */
  typedBy: number;
  duration: number;
}

/** How long a row or a card takes to open or close; styles.css has the same. */
export const SLIDE_MS = 220;
const KEY_MS = 55;
/** The caret waits this many keys before it starts and after it ends. */
const BEAT = 3;
/** All the typing together takes no longer than this. */
const MAX_TYPING_MS = 1500;
/** Bigger diffs just change. */
const MAX_ROWS = 600;

type Row = Pick<TypedRow, "id" | "item">;

/** Gives rows ids that hold between two versions of a diff: the base's lines don't move. */
function identified(items: readonly DiffItem[]): Row[] {
  let old = 0;
  let nth = 0;
  return items.map((item) => {
    if (item.kind === "header") return { id: `header:${item.key}`, item };
    if (item.kind === "gap") {
      const id = `gap:${String(item.lines[0]?.oldLine ?? 0)}`;
      old = item.lines.at(-1)?.oldLine ?? old;
      nth = 0;
      return { id, item };
    }
    if (item.line.oldLine !== null && item.line.kind !== "no_newline") {
      old = item.line.oldLine;
      nth = 0;
      return { id: `old:${String(old)}`, item };
    }
    nth += 1;
    return { id: `${item.line.kind}:${String(old)}:${String(nth)}`, item };
  });
}

const lineOf = ({ item }: Row) => (item.kind === "line" ? item.line : null);
const isAdded = (row: Row) => lineOf(row)?.kind === "addition";
/** What a line sets, as in `color: red`, to tell which line became which. */
const nameOf = (row: Row) => /^\s*([\w-]+)\s*[:=]/.exec(lineOf(row)?.text ?? "")?.[1] ?? null;

/** Runs of changed lines, split where both versions have the same unchanged line. */
function runs(rows: readonly Row[], shared: ReadonlySet<string>): Map<string, Row[]> {
  const found = new Map<string, Row[]>();
  let after = "";
  for (const row of rows) {
    if (shared.has(row.id)) after = row.id;
    else found.set(after, [...(found.get(after) ?? []), row]);
  }
  return found;
}

/** Pairs rows of two lists by a trait they share, then the rest in order if as many are left. */
function pairs(
  from: readonly Row[],
  to: readonly Row[],
  traits: ((row: Row) => string | null)[],
): [Row, Row][] {
  let a = [...from];
  let b = [...to];
  const made: [Row, Row][] = [];
  for (const trait of traits) {
    for (const row of a) {
      const match = b.find((other) => trait(other) !== null && trait(other) === trait(row));
      if (match === undefined) continue;
      made.push([row, match]);
      b = b.filter((other) => other !== match);
    }
    a = a.filter((row) => !made.some(([taken]) => taken === row));
  }
  if (a.length === b.length)
    a.forEach((row, index) => {
      const other = b[index];
      if (other !== undefined) made.push([row, other]);
    });
  return made;
}

const textOf = (row: Row) => lineOf(row)?.text ?? "";

/** The way from one version of a file's rows to another, or null when there's none to show. */
export function planTyping(
  before: readonly DiffItem[] | readonly TypedRow[],
  after: readonly DiffItem[],
): TypingPlan | null {
  if (before.length > MAX_ROWS || after.length > MAX_ROWS) return null;
  const earlier: Row[] = [];
  const plain: DiffItem[] = [];
  for (const row of before) {
    if (!("item" in row)) plain.push(row);
    // What was closing already is as good as gone.
    else if (row.motion !== "out") earlier.push(row);
  }
  earlier.push(...identified(plain));
  let later = identified(after);

  const unchanged = (rows: readonly Row[]) =>
    new Set(rows.filter((row) => lineOf(row)?.kind === "context").map((row) => row.id));
  const still = unchanged(later);
  const shared = new Set([...unchanged(earlier)].filter((id) => still.has(id)));
  const oldRuns = runs(earlier, shared);

  // Which added line each added line was, and the base's line it stands in for.
  const same = new Map<Row, Row>();
  const standsFor = new Map<Row, string>();
  for (const [after, run] of runs(later, shared)) {
    const old = oldRuns.get(after) ?? [];
    for (const [was, is] of pairs(old.filter(isAdded), run.filter(isAdded), [textOf, nameOf]))
      same.set(is, was);
    const removed = run.filter((row) => lineOf(row)?.kind === "deletion");
    for (const [was, is] of pairs(removed, run.filter(isAdded), [nameOf]))
      standsFor.set(is, textOf(was));
  }
  const kept = new Set(same.values());
  const removedStill = new Set(
    later.filter((row) => lineOf(row)?.kind === "deletion").map((row) => row.id),
  );
  // An added line on its way out goes back to the code it had replaced.
  for (const run of oldRuns.values()) {
    const removed = run.filter((row) => lineOf(row)?.kind === "deletion");
    for (const [was, is] of pairs(removed, run.filter(isAdded), [nameOf]))
      if (!removedStill.has(was.id) && !kept.has(is)) standsFor.set(is, textOf(was));
  }

  // A line keeps its id from before; a new one gets one nothing else has.
  const taken = new Set(earlier.map((row) => row.id));
  later = later.map((row) => {
    if (!isAdded(row)) return row;
    const was = same.get(row);
    let id = was?.id ?? row.id;
    while (was === undefined && taken.has(id)) id += "+";
    taken.add(id);
    const next = { ...row, id };
    const text = standsFor.get(row);
    if (text !== undefined) standsFor.set(next, text);
    return next;
  });

  const known = new Map(earlier.map((row) => [row.id, row]));
  const planned: PlannedRow[] = later.map((row) => {
    const was = known.get(row.id);
    const line = lineOf(row);
    const old = was === undefined ? null : lineOf(was);
    const from = old?.text ?? standsFor.get(row) ?? "";
    const types = line?.kind === "addition" && from !== line.text;
    return {
      ...row,
      motion:
        was === undefined
          ? "in"
          : old?.kind === "context" && line?.kind === "deletion"
            ? "turn"
            : null,
      caret: null,
      was: old !== null && line?.kind === "context" && old.kind === "deletion" ? old : null,
      typing: types ? typing(from, line.text) : null,
    };
  });
  // What's gone stays where it was until it has closed.
  earlier.forEach((row, index) => {
    if (later.some((other) => other.id === row.id)) return;
    const previous = earlier[index - 1];
    const place = planned.findIndex((other) => other.id === previous?.id) + 1;
    const to = standsFor.get(row) ?? "";
    planned.splice(place, 0, {
      id: row.id,
      item: row.item,
      motion: "out",
      caret: null,
      was: null,
      typing: isAdded(row) && textOf(row) !== to ? typing(textOf(row), to) : null,
    });
  });

  const recolored = planned.some((row) => {
    const old = known.get(row.id);
    return old !== undefined && lineOf(old)?.kind !== lineOf(row)?.kind;
  });
  const opens = planned.some((row) => row.motion === "in");
  const closes = planned.some((row) => row.motion === "out" || row.was !== null);
  const writers = planned.flatMap((row) => (row.typing === null ? [] : [row.typing]));
  if (!recolored && !opens && !closes && writers.length === 0) return null;

  // One line after another, once what's new has opened.
  const keys = writers.reduce((sum, each) => sum + strokes(each), 0);
  const step = Math.min(KEY_MS, MAX_TYPING_MS / Math.max(1, keys));
  let clock = opens ? SLIDE_MS : 0;
  for (const each of writers) {
    each.start = clock;
    each.step = step;
    clock += strokes(each) * step;
  }
  return { rows: planned, typedBy: clock, duration: clock + (closes ? SLIDE_MS : 0) };
}

type Typing = NonNullable<PlannedRow["typing"]>;

/** Only the part that differs is deleted and typed. */
function typing(before: string, after: string): Typing {
  const from = Array.from(before);
  const to = Array.from(after);
  const most = Math.min(from.length, to.length);
  let keep = 0;
  while (keep < most && from[keep] === to[keep]) keep += 1;
  let cut = 0;
  while (cut < most - keep && from[from.length - 1 - cut] === to[to.length - 1 - cut]) cut += 1;
  return { from, to, start: 0, step: 0, keep, cut };
}

/** Every key pressed, and the beats around them. */
const strokes = ({ from, to, keep, cut }: Typing) =>
  from.length + to.length - 2 * (keep + cut) + 2 * BEAT;

/** The rows `elapsed` milliseconds in. Rows that aren't changing keep their item. */
export function typedAt(plan: TypingPlan, elapsed: number): { rows: TypedRow[]; done: boolean } {
  const done = elapsed >= plan.duration;
  const closing = elapsed >= plan.typedBy;
  const rows = plan.rows.flatMap((row): TypedRow[] => {
    const { id, item, was } = row;
    if (done) return row.motion === "out" ? [] : [{ id, item, motion: null, caret: null }];
    const motion = row.motion === "out" && !closing ? null : row.motion;
    if (item.kind !== "line" || (row.typing === null && (was === null || closing)))
      return [{ id, item, motion, caret: null }];
    if (row.typing === null)
      return [{ id, item: { ...item, line: was ?? item.line }, motion, caret: null }];
    const { from, to, start, step, keep, cut } = row.typing;
    const pressed = Math.floor((elapsed - start) / step) - BEAT;
    const deletes = from.length - keep - cut;
    const types = to.length - keep - cut;
    const typed = Math.min(types, Math.max(0, pressed - deletes));
    const left = Math.min(deletes, Math.max(0, deletes - pressed));
    const caret = keep + (typed > 0 ? typed : left);
    const middle = typed > 0 ? to.slice(keep, caret) : from.slice(keep, caret);
    const text = [...to.slice(0, keep), ...middle, ...to.slice(to.length - cut)].join("");
    const busy = elapsed >= start && elapsed < start + strokes(row.typing) * step;
    return [
      { id, item: { ...item, line: { ...item.line, text } }, motion, caret: busy ? caret : null },
    ];
  });
  return { rows, done };
}

/** A file's rows as they'd be without its changes. */
export function untouched(items: readonly DiffItem[]): DiffItem[] {
  return items.flatMap((item): DiffItem[] => {
    if (item.kind !== "line" || item.line.kind === "context") return [item];
    if (item.line.kind !== "deletion") return [];
    return [{ ...item, line: { ...item.line, kind: "context" } }];
  });
}

/** The Code tab's files, and which of them an edit is moving. */
export interface HandEdits {
  files: readonly CodeFile[];
  /** How many edits each file has had typed into it. */
  typed: ReadonlyMap<string, number>;
  entering: ReadonlySet<string>;
  /** Files with nothing left to show, and where they were in the list. */
  leaving: readonly { file: CodeFile; at: number }[];
}

/** Takes in the latest files. Only someone's own edit is typed; anything else just shows. */
export function handEdited(
  state: HandEdits,
  files: readonly CodeFile[],
  byHand: boolean,
): HandEdits {
  if (!byHand) return { files, typed: state.typed, entering: new Set(), leaving: [] };
  const before = new Map(state.files.map((file) => [file.path, file]));
  const going = new Set(state.leaving.map(({ file }) => file.path));
  const typed = new Map(state.typed);
  const entering = new Set(state.entering);
  for (const file of files) {
    if (!before.has(file.path) && !going.has(file.path)) entering.add(file.path);
    else if (before.get(file.path) !== file) typed.set(file.path, (typed.get(file.path) ?? 0) + 1);
  }
  const now = new Set(files.map((file) => file.path));
  const leaving = [
    ...state.leaving.filter(({ file }) => !now.has(file.path)),
    ...state.files.flatMap((file, at) => (now.has(file.path) ? [] : [{ file, at }])),
  ];
  return { files, typed, entering, leaving };
}
