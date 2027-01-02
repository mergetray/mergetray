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

/** The verb a built-in tool call reads as, from the tool's name. */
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

/** How a MergeTray tool reads: "Updated" + "a review comment", or "3 review comments". */
interface MergeTrayLabel {
  verb: string;
  one: string;
  /** The plural noun, when repeats are worth counting. Otherwise repeats read as one. */
  many?: string;
}

const MERGETRAY_LABELS: Record<string, MergeTrayLabel> = {
  read_context: { verb: "Read", one: "the context doc" },
  edit_context: { verb: "Edited", one: "the context doc" },
  context_history: { verb: "Read", one: "the context doc's history" },
  search_history: { verb: "Searched", one: "workspace history" },
  add_context_comment: { verb: "Commented on", one: "the context doc" },
  edit_context_comment: { verb: "Edited", one: "a context comment", many: "context comments" },
  list_context_comments: { verb: "Read", one: "the context comments" },
  resolve_context_thread: { verb: "Resolved", one: "a context thread", many: "context threads" },
  react_to_context_comment: {
    verb: "Reacted to",
    one: "a context comment",
    many: "context comments",
  },
  add_context_image: {
    verb: "Added",
    one: "an image to the context doc",
    many: "images to the context doc",
  },
  get_pull_request: { verb: "Checked", one: "the pull request" },
  refresh_pull_request: { verb: "Refreshed", one: "the pull request" },
  re_review_pull_request: { verb: "Asked for", one: "a re-review" },
  list_reviews: { verb: "Read", one: "the reviews" },
  list_review_comments: { verb: "Read", one: "the review comments" },
  update_review_comment: { verb: "Updated", one: "a review comment", many: "review comments" },
  get_stream: { verb: "Checked", one: "the stream" },
  get_stream_git_status: { verb: "Checked", one: "the stream's Git status" },
  list_streams: { verb: "Listed", one: "streams" },
  list_child_streams: { verb: "Listed", one: "sub-streams" },
  create_stream: { verb: "Created", one: "a stream", many: "streams" },
  create_child_stream: { verb: "Created", one: "a sub-stream", many: "sub-streams" },
  rename_stream: { verb: "Renamed", one: "the stream" },
  set_stream_note: { verb: "Set", one: "the stream's note" },
  list_events: { verb: "Read", one: "the stream's events" },
  wait_for_events: { verb: "Waited for", one: "events" },
  watch_events: { verb: "Started watching", one: "events" },
  list_event_watches: { verb: "Checked", one: "its event watch" },
  cancel_event_watch: { verb: "Cancelled", one: "its event watch" },
  list_stream_sessions: { verb: "Listed", one: "sessions" },
  read_session: { verb: "Read", one: "a session", many: "sessions" },
  start_session: { verb: "Started", one: "a session", many: "sessions" },
  send_follow_up: { verb: "Sent", one: "a follow-up", many: "follow-ups" },
  queue_session_message: { verb: "Queued", one: "a message", many: "messages" },
  list_pending_approvals: { verb: "Checked", one: "pending approvals" },
  list_repositories: { verb: "Listed", one: "repositories" },
  attach_issue: { verb: "Attached", one: "an issue", many: "issues" },
  list_workflows: { verb: "Listed", one: "workflows" },
  get_workflow: { verb: "Read", one: "a workflow", many: "workflows" },
  run_workflow: { verb: "Ran", one: "a workflow", many: "workflows" },
  simulator_screenshot: {
    verb: "Took",
    one: "a simulator screenshot",
    many: "simulator screenshots",
  },
  simulator_input: { verb: "Used", one: "the simulator" },
};

/** A transcript row for a tool call: a verb, what it touched, and a muted tag. */
export interface ToolDescription {
  verb: string;
  subject: string | null;
  /** The server for other tools, or the raw tool name when the verb alone is vague. */
  tag: string | null;
  /** Bookkeeping, like loading tools, that should read quietly. */
  quiet: boolean;
}

/** `server` and `tool` from Claude Code's `mcp__server__tool` or Codex's `server.tool`. */
function mcpTool(name: string): { server: string; tool: string } | null {
  if (name.startsWith("mcp__")) {
    const at = name.indexOf("__", "mcp__".length);
    if (at === -1) return null;
    return { server: name.slice("mcp__".length, at), tool: name.slice(at + 2) };
  }
  const at = name.indexOf(".");
  if (at <= 0) return null;
  return { server: name.slice(0, at), tool: name.slice(at + 1) };
}

/** "update_review_comment" → "Update review comment". */
function humanize(tool: string): string {
  const words = tool.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** The tools a `ToolSearch` loaded, by their own short names. */
function loadedTools(query: string): string {
  return query
    .slice("select:".length)
    .split(",")
    .map((name) => name.trim())
    .filter((name) => name !== "")
    .map((name) => mcpTool(name)?.tool ?? name)
    .join(", ");
}

/** How a tool call reads in the transcript, from its raw name and detail. */
export function describeTool(name: string, detail: string | null): ToolDescription {
  if (name === "ToolSearch") {
    const query = detail ?? "";
    return query.startsWith("select:")
      ? { verb: "Loaded tools", subject: loadedTools(query) || null, tag: null, quiet: true }
      : { verb: "Searched for tools", subject: detail, tag: null, quiet: true };
  }
  const own = mergeTrayTool(name);
  const label = own === null ? undefined : MERGETRAY_LABELS[own];
  if (label)
    return { verb: `${label.verb} ${label.one}`, subject: detail, tag: null, quiet: false };
  const mcp = mcpTool(name);
  if (mcp && toolVerb(mcp.tool) === "Used") {
    return { verb: humanize(mcp.tool), subject: detail, tag: mcp.server, quiet: false };
  }
  const verb = toolVerb(name);
  if (detail === null) return { verb, subject: name, tag: null, quiet: false };
  return { verb, subject: detail, tag: verb === "Used" ? name : null, quiet: false };
}

/** The present tense of each leading verb a tool row can start with. */
const PROGRESSIVE: Record<string, string> = {
  Added: "Adding",
  Asked: "Asking",
  Attached: "Attaching",
  Checked: "Checking",
  Commented: "Commenting",
  Created: "Creating",
  Delegated: "Delegating",
  Edited: "Editing",
  Fetched: "Fetching",
  Listed: "Listing",
  Loaded: "Loading",
  Queued: "Queuing",
  Ran: "Running",
  Reacted: "Reacting",
  Read: "Reading",
  Refreshed: "Refreshing",
  Renamed: "Renaming",
  Resolved: "Resolving",
  Searched: "Searching",
  Sent: "Sending",
  Set: "Setting",
  Started: "Starting",
  Took: "Taking",
  Updated: "Updating",
  Used: "Using",
  Waited: "Waiting",
};

/** How a tool call that's still running reads in the live status: "Updating a review comment". */
export function describeToolInProgress(name: string, detail: string | null): string {
  const tool = describeTool(name, detail);
  const mcp = mcpTool(name);
  let head: string;
  if (mcp?.server === tool.tag) {
    // Other servers' tools are named, not described, so keep the server beside the name.
    head = `Using ${mcp.server} ${mcp.tool.replace(/[_-]+/g, " ").trim()}`;
  } else {
    const space = tool.verb.indexOf(" ");
    const first = space === -1 ? tool.verb : tool.verb.slice(0, space);
    const rest = space === -1 ? "" : tool.verb.slice(space);
    head = `${PROGRESSIVE[first] ?? first}${rest}`;
  }
  return tool.subject === null ? head : `${head} ${tool.subject}`;
}

const plural = (count: number, one: string, many: string) =>
  `${String(count)} ${count === 1 ? one : many}`;

/** "updated 2 review comments" / "edited the context doc". */
function mergeTrayPhrase(label: MergeTrayLabel, count: number): string {
  const verb = label.verb.charAt(0).toLowerCase() + label.verb.slice(1);
  const noun = count > 1 && label.many !== undefined ? `${String(count)} ${label.many}` : label.one;
  return `${verb} ${noun}`;
}

/**
 * One line describing a run of tool calls, by what they did: "Read 3 files, ran 2
 * commands, updated 2 review comments". Loading tools is bookkeeping and isn't counted.
 * Falls back to a count when nothing more specific fits.
 */
export function describeActivity(items: readonly SessionItem[]): string {
  let reads = 0;
  let commands = 0;
  let searches = 0;
  let others = 0;
  let loads = 0;
  const mergeTray = new Map<string, number>();
  for (const item of items) {
    if (item.type === "command") commands += 1;
    else if (item.type === "web_search") searches += 1;
    else if (item.type === "tool_call") {
      const own = mergeTrayTool(item.name);
      if (item.name === "ToolSearch") loads += 1;
      else if (own !== null) mergeTray.set(own, (mergeTray.get(own) ?? 0) + 1);
      else {
        const verb = toolVerb(item.name);
        if (verb === "Read") reads += 1;
        else if (verb === "Searched") searches += 1;
        else others += 1;
      }
    }
  }
  const parts: string[] = [];
  if (reads > 0) parts.push(`read ${plural(reads, "file", "files")}`);
  if (commands > 0) parts.push(`ran ${plural(commands, "command", "commands")}`);
  if (searches > 0) parts.push(`searched ${searches === 1 ? "once" : `${String(searches)} times`}`);
  if (others > 0) parts.push(`used ${plural(others, "tool", "tools")}`);
  // Name MergeTray actions only while that stays short.
  const labels = [...mergeTray].map(([tool, count]) => ({ label: MERGETRAY_LABELS[tool], count }));
  if (labels.length > 0 && labels.length <= 2 && labels.every(({ label }) => label !== undefined)) {
    for (const { label, count } of labels) {
      if (label) parts.push(mergeTrayPhrase(label, count));
    }
  } else if (labels.length > 0) {
    const total = labels.reduce((sum, { count }) => sum + count, 0);
    parts.push(`used ${plural(total, "MergeTray tool", "MergeTray tools")}`);
  }
  if (parts.length === 0) {
    return loads > 0 && loads === items.length
      ? "Loaded tools"
      : plural(items.length, "step", "steps");
  }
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
