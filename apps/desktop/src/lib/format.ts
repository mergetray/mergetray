import { WEBSITE_DEMO } from "./websiteDemo";

import type { Attention } from "../bindings/Attention";
import type { JsonValue } from "../bindings/serde_json/JsonValue";

export const MINUTE = 60_000;
export const HOUR = 60 * MINUTE;
export const DAY = 24 * HOUR;

export function relativeTime(timestamp: number): string {
  // The website's demo shows no dates or times: they'd only date the picture.
  if (WEBSITE_DEMO) return "";
  const delta = Date.now() - timestamp;
  const future = delta < 0;
  const abs = Math.abs(delta);
  let text: string;
  if (abs < MINUTE) return future ? "in a moment" : "just now";
  if (abs < HOUR) text = `${Math.round(abs / MINUTE)} min`;
  else if (abs < DAY) text = `${Math.round(abs / HOUR)} h`;
  else if (abs < 30 * DAY) {
    const days = Math.round(abs / DAY);
    text = `${days} day${days === 1 ? "" : "s"}`;
  } else return absoluteDate(timestamp);
  return future ? `in ${text}` : `${text} ago`;
}

export function absoluteDate(timestamp: number): string {
  if (WEBSITE_DEMO) return "";
  return new Date(timestamp).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

/**
 * A compact stamp relative to `reference` (now, by default): the time on the
 * same day, the day and time in the same year, else the full date.
 */
export function shortDate(timestamp: number, reference = Date.now()): string {
  if (WEBSITE_DEMO) return "";
  const date = new Date(timestamp);
  const now = new Date(reference);
  if (sameDay(date, now)) {
    return date.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  }
  if (date.getFullYear() !== now.getFullYear()) return absoluteDate(timestamp);
  return date.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

/**
 * Whether a turn starting at `start` deserves its own date: the first turn,
 * one on a new day, or one more than an hour after the last finished.
 */
export function startsNewSitting(previousEnd: number | null, start: number): boolean {
  if (previousEnd === null) return true;
  return !sameDay(new Date(previousEnd), new Date(start)) || start - previousEnd > HOUR;
}

/** Local midnight at the start of `timestamp`'s day. */
export function startOfDay(timestamp: number): number {
  const date = new Date(timestamp);
  date.setHours(0, 0, 0, 0);
  return date.getTime();
}

function sameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

export const attentionLabel: Record<Attention, string> = {
  active: "Active",
  snoozed: "Snoozed",
  done: "Archived",
};

const ACTION_LABELS: Record<string, string> = {
  save_task_definition: "Saved a task",
  delete_task_definition: "Deleted a task",
  set_task_mapping: "Updated a task mapping",
  check_for_updates: "Checked for updates",
  update_and_restart: "Updated and restarted",
  set_settings: "Updated settings",
  set_agent_preference: "Saved agent preferences",
  rename_device: "Renamed device",
  set_open_ai_key: "Saved the OpenAI key",
  clear_open_ai_key: "Removed the OpenAI key",
  set_remote_access_config: "Updated remote access settings",
  create_pairing_code: "Generated pairing code",
  cancel_pairing_code: "Cancelled pairing code",
  revoke_paired_device: "Revoked paired device",
  save_remote_host: "Saved remote host",
  remove_remote_host: "Removed remote host",
  register_repository: "Added repository",
  remove_repository: "Removed repository",
  set_repository_commands: "Updated repository commands",
  set_repository_servers: "Updated servers",
  rediscover_preview_servers: "Started discovering servers",
  set_repository_agent_config_trust: "Updated repository agent config trust",
  set_repository_post_agent_reviews_to_github: "Updated repository GitHub review posting",
  set_repository_excluded_files: "Updated repository file filters",
  set_repository_workflow: "Updated repository default workflow",
  remove_worktree: "Removed worktree",
  join_stack: "Joined its stack",
  prune_worktrees: "Cleaned up worktree records",
  clean_up_worktrees: "Cleaned up worktrees",
  create_stream: "Created stream",
  edit_stream: "Edited stream",
  name_stream: "Named stream",
  discard_stream: "Discarded stream",
  move_stream: "Moved to another repository",
  set_parent: "Changed parent stream",
  set_stream_hold: "Updated stream hold",
  set_stream_workflow: "Updated the stream workflow",
  set_involvement: "Changed involvement",
  set_attention: "Changed attention",
  set_note: "Set the note",
  set_work_type: "Changed the label",
  set_stream_kind: "Changed the type",
  set_stream_pinned: "Changed pin",
  add_context_image: "Added a context image",
  upload_context_image: "Uploaded a context image",
  upload_stream_file: "Uploaded a file attachment",
  edit_context: "Edited context",
  agent_edit_context: "Proposed a context edit",
  accept_context_edits: "Marked AI edits seen",
  undo_context_edits: "Undid context edits",
  restore_context_version: "Restored a context version",
  add_context_comment: "Commented on context",
  edit_context_comment: "Edited a context comment",
  check_context_comment_tasks: "Updated context checklist",
  delete_context_comment: "Deleted a context comment",
  react_to_context_comment: "Reacted to a context comment",
  resolve_context_thread: "Updated a context thread",
  commit_changes: "Committed changes",
  stage_files: "Staged files",
  unstage_files: "Unstaged files",
  add_review_comment: "Added a review comment",
  add_review_finding: "Added a review finding",
  report_review_coverage: "Reported review coverage",
  reply_to_review_comment: "Replied to a review comment",
  edit_review_comment: "Edited a review comment",
  clear_review_comments: "Cleared review comments",
  sync_review_comments_to_github: "Posted review replies to GitHub",
  delete_review_comment: "Deleted a review comment",
  set_review_comment_status: "Updated a review comment status",
  update_review_comment: "Updated a review comment",
  link_source: "Linked an issue",
  unlink_source: "Unlinked an issue",
  refresh_source: "Refreshed an issue",
  set_comment_state: "Updated a comment",
  set_pull_request_comment_state: "Dismissed a pull request comment",
  ensure_environment: "Prepared worktree",
  pull_latest: "Pulled latest changes",
  use_local_checkout: "Switched to local checkout",
  retire_environment: "Retired worktree",
  release_environment: "Released worktree",
  recreate_environment: "Recreated worktree",
  open_terminal: "Opened terminal",
  run_repository_command: "Ran a repository command",
  start_preview: "Started a server",
  close_terminal: "Closed terminal",
  stop_preview: "Stopped a server",
  edit_page_styles: "Wrote styles",
  create_sketch: "Added a sketch",
  rename_sketch: "Renamed a sketch",
  reorder_sketches: "Reordered sketches",
  delete_sketch: "Deleted a sketch",
  open_sketch: "Opened a sketch",
  edit_draft: "Changed a sketch",
  undo_draft: "Undid a sketch change",
  stamp_draft_ids: "Gave a sketch's new layers ids",
  convert_draft: "Converted a drawing to a component",
  set_up_preview: "Started discovering servers",
  detect_design_system: "Started finding components",
  create_design_system: "Started creating components",
  add_design_tokens: "Started adding design tokens",
  restart_preview: "Restarted the preview",
  save_preview_setup: "Saved preview setup",
  open_setup_terminal: "Opened setup terminal",
  close_setup_terminal: "Closed setup terminal",
  start_session: "Started a session",
  name_session: "Named session",
  start_agent_task: "Started an agent task",
  start_local_review: "Started a local review",
  start_planning: "Started planning",
  start_stream_work: "Started stream work",
  start_delivery: "Started a delivery stream",
  start_issue_work: "Started issue work",
  respond_to_issue_comment: "Started a session from an issue comment",
  suggest_session_follow_up: "Suggested a follow-up",
  send_follow_up: "Sent a follow-up",
  steer_session: "Steered a session",
  queue_session_message: "Queued a session message",
  cancel_queued_message: "Cancelled a queued message",
  send_queued_message: "Sent a queued message",
  cancel_refill_resume: "Cancelled automatic resume",
  resume_after_refill: "Resumed after credit refill",
  watch_events: "Started waiting for events",
  cancel_event_watch: "Cancelled waiting for events",
  fire_event_watch: "Woke a waiting session",
  retry_session: "Retried session",
  interrupt_session: "Interrupted a session",
  resolve_approval: "Answered an approval",
  answer_session_question: "Answered a session question",
  set_sources_read: "Changed read marks",
  mark_session_reviewed: "Marked a session reviewed",
  end_session: "Ended a session",
  raise_decision: "Raised a decision",
  resolve_decision: "Resolved a decision",
  attach_pull_request: "Attached a pull request",
  link_pull_request: "Linked a pull request",
  track_pull_request: "Found a pull request",
  refresh_pull_request: "Refreshed a pull request",
  re_review_pull_request: "Re-reviewed a pull request",
  request_review: "Requested review",
  merge_pull_request: "Merged the pull request",
  dismiss_review_threads: "Dismissed review comments",
  post_agent_review: "Posted the agent review",
  resolve_review_threads: "Resolved review threads",
  address_pull_request_comments: "Started addressing kept comments",
  open_pull_request: "Opened a pull request",
  prepare_pull_request: "Started preparing a pull request",
  create_pull_request: "Created a pull request",
  edit_pull_request: "Edited the pull request",
  set_pull_request_task: "Ticked a task on GitHub",
  mark_pull_request_ready: "Marked ready for review",
  close_pull_request: "Closed the pull request",
  reopen_pull_request: "Reopened the pull request",
  push_pull_request: "Pushed to the pull request",
  update_pull_request: "Updated the pull request",
  comment_on_pull_request: "Commented on a pull request",
  create_trigger: "Created a trigger",
  edit_trigger: "Edited a trigger",
  delete_trigger: "Deleted a trigger",
  receive_external_event: "Received a trigger event",
  save_trigger_source: "Saved a trigger source",
  enable_trigger_source: "Enabled a trigger source",
  pause_trigger_source: "Paused a trigger source",
  delete_trigger_source: "Deleted a trigger source",
  create_workflow: "Created a workflow",
  create_attached_workflow: "Created a workflow",
  copy_workflow: "Copied a workflow",
  edit_workflow: "Edited a workflow",
  enable_workflow: "Enabled a workflow",
  pause_workflow: "Paused a workflow",
  archive_workflow: "Archived a workflow",
  run_workflow_now: "Ran a workflow now",
  start_workflow_in_stream: "Started a workflow in stream",
  retry_workflow_run: "Retried a workflow run",
  approve_workflow: "Turned on a workflow",
  attach_workflow: "Attached a workflow",
  continue_stream_run: "Continued stream workflow",
  stop_stream_run: "Stopped stream workflow",
  advance_stream_run: "Advanced stream workflow",
  answer_workflow_review: "Answered a workflow review",
  expire_workflow: "Expired a workflow",
  delete_workflow_memory: "Deleted workflow memory",
  save_shared_node: "Saved a shared node",
  archive_shared_node: "Archived a shared node",
  create_automation: "Created an automation",
  edit_automation: "Edited an automation",
  duplicate_automation: "Duplicated an automation",
  enable_automation: "Enabled an automation",
  pause_automation: "Paused an automation",
  archive_automation: "Archived an automation",
  run_automation_now: "Ran an automation now",
  cancel_automation_run: "Cancelled an automation run",
  retry_automation_run: "Retried an automation run",
  review_automation_run: "Reviewed an automation run",
  review_workflow_run: "Reviewed a workflow result",
  save_workflow_memory: "Saved workflow memory",
  admit_workflow_run: "Scheduled a workflow run",
  cancel_workflow_run: "Cancelled a workflow run",
  expire_workflow_run: "Stopped a workflow run at its time limit",
  advance_workflow_run: "Advanced a workflow run",
  admit_automation_run: "Scheduled an automation run",
  start_automation_run: "Started an automation run",
  expire_automation_run: "Stopped an automation run at its time limit",
};

/** An action log entry's label, from its arguments where they change what it did. */
export function actionRecordLabel(kind: string, args: JsonValue | null): string {
  const redo =
    typeof args === "object" && args !== null && !Array.isArray(args) && args["redo"] === true;
  if (kind === "undo_draft" && redo) return "Redid a sketch change";
  return actionLabel(kind);
}

export function actionLabel(kind: string): string {
  const known = ACTION_LABELS[kind];
  if (known !== undefined) return known;
  const plain = kind.replaceAll("_", " ");
  return plain === "" ? plain : plain.charAt(0).toUpperCase() + plain.slice(1);
}

/** Grammatical count of runs awaiting review: "1 needs review", "2 need review". */
export function reviewCountLabel(count: number): string {
  return count === 1 ? "1 needs review" : `${String(count)} need review`;
}

/** `hours` from now. */
export function hoursFromNow(hours: number): number {
  return Date.now() + hours * HOUR;
}

/** The morning at the chosen local hour, `minDays` calendar days away. */
export function morningAfter(minDays: number, hour: number, now: Date = new Date()): number {
  const target = new Date(now);
  target.setDate(target.getDate() + minDays);
  target.setHours(hour, 0, 0, 0);
  return target.getTime();
}

export function nextMonday(hour: number, now: Date = new Date()): number {
  const target = new Date(now);
  const daysUntil = (8 - target.getDay()) % 7 || 7;
  target.setDate(target.getDate() + daysUntil);
  target.setHours(hour, 0, 0, 0);
  return target.getTime();
}

/**
 * The epoch ms of `hour`:00 local time on a `YYYY-MM-DD` date, or null when
 * the date isn't a real one. Built from local fields, so DST is handled.
 */
export function localWake(date: string, hour: number): number | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
  if (match === null) return null;
  const [year, month, day] = [Number(match[1]), Number(match[2]), Number(match[3])];
  const target = new Date(year, month - 1, day, hour, 0, 0, 0);
  if (target.getFullYear() !== year || target.getMonth() !== month - 1 || target.getDate() !== day)
    return null;
  return target.getTime();
}

/** `timestamp`'s local date as `YYYY-MM-DD`, the value a date input takes. */
export function dateInputValue(timestamp: number): string {
  const date = new Date(timestamp);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(date.getFullYear())}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** One choice per hour of the day, valued 0–23 and labeled "12 AM" … "11 PM". */
export const hourOptions: readonly { value: string; label: string }[] = Array.from(
  { length: 24 },
  (_, hour) => ({
    value: String(hour),
    label: `${String(hour % 12 === 0 ? 12 : hour % 12)} ${hour < 12 ? "AM" : "PM"}`,
  }),
);
