import type { ItemStatus } from "../bindings/ItemStatus";
import type { SessionItem } from "../bindings/SessionItem";

/** Added and removed lines across a set of file changes, with the distinct files touched. */
export interface ChangeTotals {
  files: number;
  additions: number;
  deletions: number;
}

/** Totals for the file changes among `items` that took effect or are still being made. */
export function changeTotals(items: readonly SessionItem[]): ChangeTotals {
  const net = items.find((item) => item.type === "turn_diff");
  if (net) {
    return {
      files: net.changes.length,
      additions: net.changes.reduce((total, change) => total + change.additions, 0),
      deletions: net.changes.reduce((total, change) => total + change.deletions, 0),
    };
  }
  const files = new Set<string>();
  let additions = 0;
  let deletions = 0;
  for (const item of items) {
    if (item.type !== "file_change" || !counted(item.status)) continue;
    for (const change of item.changes) {
      files.add(change.path);
      additions += change.additions;
      deletions += change.deletions;
    }
  }
  return { files: files.size, additions, deletions };
}

/** Whether a change with this status changed (or is changing) the file. */
function counted(status: ItemStatus): boolean {
  return status === "completed" || status === "in_progress";
}

/** "3 files changed" / "1 file changed". */
export function filesLabel(files: number): string {
  return files === 1 ? "1 file changed" : `${String(files)} files changed`;
}

/** A directory and the name within it, so the name can stand out. */
export function splitPath(path: string): { dir: string; name: string } {
  const at = path.lastIndexOf("/");
  if (at === -1) return { dir: "", name: path };
  return { dir: path.slice(0, at + 1), name: path.slice(at + 1) };
}

/** "1m 12s" / "8s" from milliseconds. */
export function formatDuration(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${String(seconds)}s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${String(minutes)}m ${String(seconds % 60)}s`;
  const hours = Math.floor(minutes / 60);
  return `${String(hours)}h ${String(minutes % 60)}m`;
}

/** The verb a tool call reads as, from the tool's name. */
export function toolVerb(name: string): string {
  const base = name.includes(".") ? (name.split(".").at(-1) ?? name) : name;
  switch (base) {
    case "Read":
      return "Read";
    case "Grep":
    case "Glob":
      return "Searched";
    case "Agent":
    case "Task":
      return "Delegated";
    case "WebFetch":
      return "Fetched";
    case "Skill":
      return "Used skill";
    default:
      return "Used";
  }
}

const plural = (count: number, one: string, many: string) =>
  `${String(count)} ${count === 1 ? one : many}`;

/**
 * One line describing a run of tool calls, by what they did: "Read 3 files, ran 2
 * commands, searched twice". Falls back to a count when nothing more specific fits.
 */
export function describeActivity(items: readonly SessionItem[]): string {
  let reads = 0;
  let commands = 0;
  let searches = 0;
  let others = 0;
  for (const item of items) {
    if (item.type === "command") commands += 1;
    else if (item.type === "web_search") searches += 1;
    else if (item.type === "tool_call") {
      const verb = toolVerb(item.name);
      if (verb === "Read") reads += 1;
      else if (verb === "Searched") searches += 1;
      else others += 1;
    }
  }
  const parts: string[] = [];
  if (reads > 0) parts.push(`read ${plural(reads, "file", "files")}`);
  if (commands > 0) parts.push(`ran ${plural(commands, "command", "commands")}`);
  if (searches > 0) parts.push(`searched ${searches === 1 ? "once" : `${String(searches)} times`}`);
  if (others > 0) parts.push(`used ${plural(others, "tool", "tools")}`);
  if (parts.length === 0) return plural(items.length, "step", "steps");
  const sentence = parts.join(", ");
  return sentence.charAt(0).toUpperCase() + sentence.slice(1);
}

/** Whether any item failed, was declined, or finished with an unsuccessful exit code. */
export function anyFailed(items: readonly SessionItem[]): boolean {
  return items.some(
    (item) =>
      ("status" in item && (item.status === "failed" || item.status === "declined")) ||
      (item.type === "command" &&
        item.status === "completed" &&
        item.exitCode !== null &&
        item.exitCode !== 0),
  );
}

/** What an agent has been doing in a turn, from the steps it took. */
type TurnActivity =
  | { kind: "editing"; files: number }
  | { kind: "updating_context" }
  | { kind: "planning" }
  | { kind: "investigating"; summary: string }
  | { kind: "thinking" };

/** A MergeTray tool's own name, from Claude Code's `mcp__mergetray__…` or Codex's `mergetray.…`. */
function mergeTrayTool(name: string): string | null {
  for (const prefix of ["mcp__mergetray__", "mergetray."]) {
    if (name.startsWith(prefix)) return name.slice(prefix.length);
  }
  return null;
}

/** The MergeTray tools that change the stream's context doc or its comments. */
const CONTEXT_TOOLS = new Set([
  "edit_context",
  "add_context_comment",
  "edit_context_comment",
  "add_context_image",
]);

function updatesContext(item: SessionItem): boolean {
  if (item.type !== "tool_call") return false;
  const tool = mergeTrayTool(item.name);
  return tool !== null && CONTEXT_TOOLS.has(tool);
}

/** Reading, searching and running commands; MergeTray's own tools aren't investigation. */
function isTool(item: SessionItem): boolean {
  return (
    item.type === "command" ||
    item.type === "web_search" ||
    (item.type === "tool_call" && mergeTrayTool(item.name) === null)
  );
}

/**
 * Classifies a turn by what the agent has done so far. Changing files
 * outranks everything. Otherwise the latest step decides between planning,
 * updating the context doc and investigating: agents write their plan and
 * approach first and then read and search, so those only count while nothing
 * has followed them.
 */
export function turnActivity(items: readonly SessionItem[]): TurnActivity {
  const files = new Set(
    items.flatMap((item) =>
      item.type === "file_change" && counted(item.status)
        ? item.changes.map((change) => change.path)
        : [],
    ),
  );
  if (files.size > 0) return { kind: "editing", files: files.size };
  const latest = items.findLast(
    (item) => item.type === "plan" || updatesContext(item) || isTool(item),
  );
  if (latest?.type === "plan") return { kind: "planning" };
  if (latest !== undefined && updatesContext(latest)) return { kind: "updating_context" };
  const tools = items.filter(isTool);
  if (tools.length > 0) return { kind: "investigating", summary: describeActivity(tools) };
  return { kind: "thinking" };
}
