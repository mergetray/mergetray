// What a working stream says in the browser preview, approximating the core's
// `readiness::working_label` and `design_progress::status_line`.

import type { AgentTaskKind } from "../bindings/AgentTaskKind";
import type { SessionItem } from "../bindings/SessionItem";

const LONGEST = 60;

function short(text: string): string {
  const line = text.split(/\s+/).filter(Boolean).join(" ");
  const letters = Array.from(line);
  if (letters.length <= LONGEST) return line;
  return `${letters
    .slice(0, LONGEST - 1)
    .join("")
    .trimEnd()}…`;
}

function base(path: string): string {
  return path.trim().replace(/\/+$/, "").split("/").at(-1) ?? path;
}

/** MergeTray's own tools, worded as the core's `design_progress::tool_line` words them. */
const MERGETRAY_TOOLS: Record<string, string> = {
  read_context: "Reading the context doc",
  edit_context: "Updating the context doc",
  add_context_comment: "Commenting on the context doc",
  list_context_comments: "Reading the context comments",
  start_building: "Starting the build",
  get_stream: "Checking the stream",
  get_stream_git_status: "Checking the stream's Git status",
  get_pull_request: "Checking the pull request",
  list_review_comments: "Reading the review comments",
  update_review_comment: "Updating a review comment",
};

/** What the agent is doing, in a few words, from one transcript item. */
export function doingLine(item: SessionItem): string | null {
  switch (item.type) {
    case "tool_call": {
      const name = (item.name.split("__").at(-1) ?? item.name).toLowerCase();
      const file = item.detail === null ? null : base(item.detail);
      if (["read", "view", "read_file", "open"].includes(name))
        return file === null ? "Reading files" : `Reading ${file}`;
      if (["write", "edit", "multiedit", "create", "apply_patch"].includes(name))
        return file === null ? "Writing files" : `Writing ${file}`;
      if (["grep", "glob", "ls", "search", "find"].includes(name))
        return "Looking through the repo";
      if (name === "toolsearch" || name === "tool_search") return null;
      const own = MERGETRAY_TOOLS[name];
      if (own !== undefined) return own;
      return `Using ${name.replaceAll("_", " ")}`;
    }
    case "command":
      return item.description?.trim() ? short(item.description) : "Running a command";
    case "file_change": {
      const change = item.changes[0];
      if (change === undefined) return null;
      const doing =
        change.kind === "add" ? "Writing" : change.kind === "delete" ? "Removing" : "Editing";
      return `${doing} ${base(change.path)}`;
    }
    case "agent_message": {
      const first = (item.text.trim().split(/(?<=[.!?])\s|\n/)[0] ?? "")
        .trim()
        .replace(/[.!?]+$/, "");
      return first === "" ? null : short(first);
    }
    case "reasoning":
      return "Thinking";
    case "plan":
      return "Planning";
    case "web_search":
      return "Searching the web";
    case "warning":
    case "user_message":
    case "turn_diff":
    case "tool_image":
      return null;
  }
}

/** How many of the session's newest items the core looks through (`DESCRIBABLE_SCAN`). */
const SCAN = 32;

/**
 * What the agent did last in a turn's `items` (oldest first), among the newest
 * the core looks through; items that say nothing, like tool lookups, don't
 * hide what came before them.
 */
export function latestDoing(items: readonly SessionItem[]): string | null {
  for (const item of items.slice(-SCAN).reverse()) {
    const line = doingLine(item);
    if (line !== null) return line;
  }
  return null;
}

/** A task's name, as the core's `AgentTaskKind::name` says it. */
export const TASK_NAMES: Record<AgentTaskKind, string> = {
  automation_task: "Stored task",
  local_review: "Review local work",
  address_comments: "Address local comments",
  merge_base_branch: "Merge base branch",
  rebase_branch: "Rebase branch",
  resolve_merge_conflicts: "Resolve conflicts",
  address_review: "Address review",
  fix_failing_checks: "Fix failing checks",
  review_pull_request: "Review PR",
  prepare_pull_request: "Prepare PR",
};

/** `Running the tests` as `running the tests`; `README.md` keeps its capitals. */
function lowercaseFirstWord(line: string): string {
  const first = line.split(/\s/)[0] ?? "";
  return /^\p{Lu}\p{Ll}+$/u.test(first) ? line.charAt(0).toLowerCase() + line.slice(1) : line;
}

/** The workflow's step (else the session's task), then what the agent is doing now. */
export function workingLabel(
  step: string | null,
  task: string | null,
  doing: string | null,
  fallback: string,
): string {
  const work = step ?? task;
  if (doing !== null && work !== null) return `${work} · ${lowercaseFirstWord(doing)}`;
  if (doing !== null) return doing;
  return step === null ? fallback : `${step} · ${fallback}`;
}
