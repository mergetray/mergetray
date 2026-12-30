import type { Action } from "../bindings/Action";
import type { ApiError } from "../bindings/ApiError";
import { apiErrorOf } from "./backend";

// Keep both maps exhaustive so new actions must choose their feedback copy deliberately.
const labels: Record<Action["type"], string> = {
  save_task_definition: "Save task",
  delete_task_definition: "Delete task",
  set_task_mapping: "Set task mapping",
  check_for_updates: "Check for updates",
  update_and_restart: "Update and restart",
  set_settings: "Save settings",
  set_agent_preference: "Save agent preferences",
  rename_device: "Rename device",
  set_open_ai_key: "Save OpenAI key",
  clear_open_ai_key: "Remove OpenAI key",
  set_dingus_persona: "Save persona",
  reset_dingus_persona: "Reset persona",
  save_dingus_skin: "Save skin",
  rename_dingus_skin: "Rename skin",
  describe_dingus_skin: "Save description",
  delete_dingus_skin: "Delete skin",
  use_dingus_skin: "Change skin",
  import_dingus_skin: "Import skin",
  set_remote_access_config: "Save remote access settings",
  create_pairing_code: "Generate pairing code",
  cancel_pairing_code: "Cancel pairing code",
  revoke_paired_device: "Revoke paired device",
  save_remote_host: "Save remote host",
  remove_remote_host: "Remove remote host",
  register_repository: "Add repository",
  remove_repository: "Remove repository",
  set_repository_agent_config_trust: "Save repository agent config choice",
  set_repository_commands: "Save repository commands",
  set_repository_servers: "Save servers",
  rediscover_preview_servers: "Discover servers",
  set_repository_excluded_files: "Save excluded files",
  create_stream: "Create stream",
  ensure_oracle_stream: "Start Oracle",
  edit_stream: "Save stream",
  add_context_image: "Add image",
  upload_context_image: "Upload image",
  upload_stream_file: "Upload file",
  name_stream: "Name stream",
  move_stream: "Move stream",
  set_parent: "Move streams",
  set_stream_workflow: "Update stream workflow",
  set_involvement: "Change involvement",
  set_attention: "Change stream status",
  commit_changes: "Commit changes",
  add_review_comment: "Add comment",
  add_review_finding: "Add finding",
  report_review_coverage: "Report review coverage",
  reply_to_review_comment: "Reply to comment",
  edit_review_comment: "Edit comment",
  clear_review_comments: "Clear comments",
  sync_review_comments_to_github: "Post replies to GitHub",
  delete_review_comment: "Delete comment",
  set_review_comment_status: "Change comment status",
  stage_files: "Stage files",
  unstage_files: "Unstage files",
  discard_stream: "Discard stream",
  set_note: "Save note",
  set_work_type: "Set label",
  set_stream_kind: "Change type",
  edit_context: "Save context",
  agent_edit_context: "Propose context edit",
  accept_context_edits: "Mark AI edits seen",
  undo_context_edits: "Undo AI edits",
  restore_context_version: "Restore version",
  add_context_comment: "Comment",
  edit_context_comment: "Edit comment",
  check_context_comment_tasks: "Tick task",
  delete_context_comment: "Delete comment",
  react_to_context_comment: "React",
  resolve_context_thread: "Resolve thread",
  link_source: "Link issue",
  unlink_source: "Unlink issue",
  refresh_source: "Refresh issue",
  set_comment_state: "Change comment status",
  set_pull_request_comment_state: "Dismiss comment",
  ensure_environment: "Create worktree",
  release_environment: "Release worktree",
  pull_latest: "Pull latest changes",
  use_local_checkout: "Use local checkout",
  retire_environment: "Retire worktree",
  recreate_environment: "Recreate worktree",
  open_terminal: "Open terminal",
  run_repository_command: "Run repository command",
  start_preview: "Start server",
  close_terminal: "Close terminal",
  stop_preview: "Stop server",
  simulator_input: "Send to the simulator",
  edit_page_styles: "Write styles",
  create_sketch: "Add sketch",
  rename_sketch: "Rename sketch",
  reorder_sketches: "Reorder sketches",
  delete_sketch: "Delete sketch",
  open_sketch: "Open sketch",
  edit_draft: "Change the sketch",
  undo_draft: "Undo in the sketch",
  stamp_draft_ids: "Give new layers ids",
  convert_draft: "Convert to component",
  set_up_preview: "Discover servers",
  detect_design_system: "Build component library",
  create_design_system: "Create your design system",
  add_design_tokens: "Add design tokens",
  restart_preview: "Restart the preview",
  save_preview_setup: "Save preview setup",
  open_setup_terminal: "Open setup terminal",
  close_setup_terminal: "Close setup terminal",
  start_session: "Start session",
  name_session: "Name session",
  suggest_session_follow_up: "Suggest follow-up",
  send_follow_up: "Send message",
  retry_session: "Retry session",
  cancel_refill_resume: "Cancel automatic resume",
  resume_after_refill: "Resume session",
  steer_session: "Send steering message",
  queue_session_message: "Queue message",
  cancel_queued_message: "Remove queued message",
  send_queued_message: "Send queued message",
  interrupt_session: "Stop session",
  resolve_approval: "Answer approval",
  answer_session_question: "Send answer",
  start_agent_task: "Start agent task",
  start_local_review: "Start review",
  start_planning: "Start planning",
  start_building: "Start building",
  start_stream_work: "Start stream work",
  start_delivery: "Build in a delivery stream",
  start_issue_work: "Start issue work",
  respond_to_issue_comment: "Start session",
  set_sources_read: "Mark read status",
  mark_session_reviewed: "Mark session reviewed",
  end_session: "End session",
  prepare_pull_request: "Prepare pull request",
  create_pull_request: "Create pull request",
  attach_pull_request: "Find pull request",
  link_pull_request: "Link pull request",
  track_pull_request: "Track pull request",
  refresh_pull_request: "Refresh pull request",
  re_review_pull_request: "Start another review",
  comment_on_pull_request: "Post comment",
  edit_pull_request: "Save pull request",
  set_pull_request_task: "Tick task on GitHub",
  mark_pull_request_ready: "Mark ready for review",
  close_pull_request: "Close pull request",
  reopen_pull_request: "Reopen pull request",
  push_pull_request: "Push changes",
  update_pull_request: "Update pull request",
  request_review: "Request review",
  merge_pull_request: "Merge pull request",
  dismiss_review_threads: "Dismiss review threads",
  post_agent_review: "Post review",
  resolve_review_threads: "Resolve review thread",
  address_pull_request_comments: "Address review comments",
  remove_worktree: "Remove worktree",
  prune_worktrees: "Prune worktrees",
  clean_up_worktrees: "Clean up worktrees",
  create_trigger: "Create trigger",
  edit_trigger: "Save trigger",
  delete_trigger: "Delete trigger",
  receive_external_event: "Receive event",
  save_trigger_source: "Save trigger source",
  enable_trigger_source: "Enable trigger source",
  pause_trigger_source: "Pause trigger source",
  delete_trigger_source: "Delete trigger source",
  create_workflow: "Create workflow",
  create_attached_workflow: "Create workflow",
  edit_workflow: "Save workflow",
  enable_workflow: "Enable workflow",
  pause_workflow: "Pause workflow",
  archive_workflow: "Archive workflow",
  run_workflow_now: "Run workflow",
  update_review_comment: "Update comment",
  start_workflow_in_stream: "Start workflow",
  retry_workflow_run: "Retry workflow",
  admit_workflow_run: "Admit workflow",
  review_workflow_run: "Mark workflow reviewed",
  answer_workflow_review: "Answer workflow review",
  expire_workflow: "Expire workflow",
  delete_workflow_memory: "Delete workflow memory",
  save_workflow_memory: "Save workflow memory",
  cancel_workflow_run: "Cancel workflow",
  expire_workflow_run: "Expire workflow run",
  advance_workflow_run: "Advance workflow",
  approve_workflow: "Enable workflow",
  attach_workflow: "Change workflow",
  copy_workflow: "Copy workflow",
  import_workflow: "Import workflow",
  set_repository_workflow: "Set default workflow",
  continue_stream_run: "Continue workflow",
  stop_stream_run: "Stop workflow",
  advance_stream_run: "Advance workflow",
  save_shared_node: "Save node",
  archive_shared_node: "Archive node",
};

const completedLabels: Record<Action["type"], string> = {
  save_task_definition: "Task saved",
  delete_task_definition: "Task deleted",
  set_task_mapping: "Task mapping updated",
  check_for_updates: "Checked for updates",
  update_and_restart: "Updating and restarting",
  set_settings: "Settings saved",
  set_agent_preference: "Agent preferences saved",
  rename_device: "Device renamed",
  set_open_ai_key: "OpenAI key saved",
  clear_open_ai_key: "OpenAI key removed",
  set_dingus_persona: "Persona saved",
  reset_dingus_persona: "Persona reset",
  save_dingus_skin: "Skin saved",
  rename_dingus_skin: "Skin renamed",
  describe_dingus_skin: "Description saved",
  delete_dingus_skin: "Skin deleted",
  use_dingus_skin: "Skin changed",
  import_dingus_skin: "Skin imported",
  set_remote_access_config: "Remote access settings saved",
  create_pairing_code: "Pairing code ready",
  cancel_pairing_code: "Pairing code cancelled",
  revoke_paired_device: "Paired device revoked",
  save_remote_host: "Remote host saved",
  remove_remote_host: "Remote host removed",
  register_repository: "Repository added",
  remove_repository: "Repository removed",
  set_repository_agent_config_trust: "Repository choice saved",
  set_repository_commands: "Repository commands saved",
  set_repository_servers: "Servers saved",
  rediscover_preview_servers: "Discovering servers",
  set_repository_excluded_files: "Excluded files saved",
  create_stream: "Stream created",
  ensure_oracle_stream: "Oracle ready",
  edit_stream: "Stream saved",
  add_context_image: "Image added",
  upload_context_image: "Image added",
  upload_stream_file: "File uploaded",
  name_stream: "Stream renamed",
  move_stream: "Stream moved",
  set_parent: "Streams moved",
  set_stream_workflow: "Workflow updated",
  set_involvement: "Involvement updated",
  set_attention: "Stream updated",
  commit_changes: "Changes committed",
  add_review_comment: "Comment added",
  add_review_finding: "Finding added",
  report_review_coverage: "Review coverage reported",
  reply_to_review_comment: "Reply posted",
  edit_review_comment: "Comment updated",
  clear_review_comments: "Comments cleared",
  sync_review_comments_to_github: "Posted to GitHub",
  delete_review_comment: "Comment deleted",
  set_review_comment_status: "Comment status updated",
  stage_files: "Files staged",
  unstage_files: "Files unstaged",
  discard_stream: "Stream discarded",
  set_note: "Note saved",
  set_work_type: "Label updated",
  set_stream_kind: "Type updated",
  edit_context: "Context saved",
  agent_edit_context: "Context edit proposed",
  accept_context_edits: "AI edits marked seen",
  undo_context_edits: "AI edits undone",
  restore_context_version: "Version restored",
  add_context_comment: "Comment posted",
  edit_context_comment: "Comment updated",
  check_context_comment_tasks: "Task updated",
  delete_context_comment: "Comment deleted",
  react_to_context_comment: "Reaction updated",
  resolve_context_thread: "Thread updated",
  link_source: "Issue linked",
  unlink_source: "Issue unlinked",
  refresh_source: "Issue refreshed",
  set_comment_state: "Comment updated",
  set_pull_request_comment_state: "Comment dismissed",
  ensure_environment: "Worktree created",
  release_environment: "Worktree released",
  pull_latest: "Pulled latest changes",
  use_local_checkout: "Using local checkout",
  retire_environment: "Worktree retired",
  recreate_environment: "Worktree recreated",
  open_terminal: "Terminal opened",
  run_repository_command: "Command started",
  start_preview: "Server started",
  close_terminal: "Terminal closed",
  stop_preview: "Server stopped",
  simulator_input: "Sent to the simulator",
  edit_page_styles: "Styles written",
  create_sketch: "Sketch added",
  rename_sketch: "Sketch renamed",
  reorder_sketches: "Sketches reordered",
  delete_sketch: "Sketch deleted",
  open_sketch: "Sketch opened",
  edit_draft: "Sketch changed",
  undo_draft: "Sketch changed",
  stamp_draft_ids: "New layers ready",
  convert_draft: "Converting to a component",
  set_up_preview: "Discovering servers",
  detect_design_system: "Building component library",
  create_design_system: "Creating your design system",
  add_design_tokens: "Adding design tokens",
  restart_preview: "Restarting the preview",
  save_preview_setup: "Preview setup saved",
  open_setup_terminal: "Setup terminal opened",
  close_setup_terminal: "Setup terminal closed",
  start_session: "Session started",
  name_session: "Session renamed",
  suggest_session_follow_up: "Follow-up suggested",
  send_follow_up: "Message sent",
  retry_session: "Session retried",
  cancel_refill_resume: "Automatic resume cancelled",
  resume_after_refill: "Session resumed",
  steer_session: "Steering message sent",
  queue_session_message: "Message queued",
  cancel_queued_message: "Queued message removed",
  send_queued_message: "Queued message sent",
  interrupt_session: "Session stopped",
  resolve_approval: "Approval answered",
  answer_session_question: "Answer sent",
  start_agent_task: "Agent task started",
  start_local_review: "Review started",
  start_planning: "Planning started",
  start_building: "Building started",
  start_stream_work: "Session started",
  start_delivery: "Delivery stream started",
  start_issue_work: "Session started",
  respond_to_issue_comment: "Session started",
  set_sources_read: "Read status updated",
  mark_session_reviewed: "Session marked reviewed",
  end_session: "Session ended",
  prepare_pull_request: "Preparing pull request",
  create_pull_request: "Pull request created",
  attach_pull_request: "Pull request attached",
  link_pull_request: "Pull request linked",
  track_pull_request: "Pull request tracked",
  refresh_pull_request: "Pull request refreshed",
  re_review_pull_request: "Review started",
  comment_on_pull_request: "Comment posted",
  edit_pull_request: "Pull request saved",
  set_pull_request_task: "Task updated on GitHub",
  mark_pull_request_ready: "Marked ready for review",
  close_pull_request: "Pull request closed",
  reopen_pull_request: "Pull request reopened",
  push_pull_request: "Pushed to remote",
  update_pull_request: "Pull request updated",
  request_review: "Review requested",
  merge_pull_request: "Pull request merged",
  dismiss_review_threads: "Review threads dismissed",
  post_agent_review: "Review posted",
  resolve_review_threads: "Review thread resolved",
  address_pull_request_comments: "Started addressing comments",
  remove_worktree: "Worktree removed",
  prune_worktrees: "Worktrees pruned",
  clean_up_worktrees: "Worktrees cleaned up",
  create_trigger: "Trigger created",
  edit_trigger: "Trigger saved",
  delete_trigger: "Trigger deleted",
  receive_external_event: "Event received",
  save_trigger_source: "Trigger source saved",
  enable_trigger_source: "Trigger source enabled",
  pause_trigger_source: "Trigger source paused",
  delete_trigger_source: "Trigger source deleted",
  create_workflow: "Workflow created",
  create_attached_workflow: "Workflow created",
  edit_workflow: "Workflow saved",
  enable_workflow: "Workflow enabled",
  pause_workflow: "Workflow paused",
  archive_workflow: "Workflow archived",
  run_workflow_now: "Workflow queued",
  update_review_comment: "Comment updated",
  start_workflow_in_stream: "Workflow queued",
  retry_workflow_run: "Workflow queued",
  admit_workflow_run: "Workflow admitted",
  review_workflow_run: "Workflow marked reviewed",
  answer_workflow_review: "Review submitted",
  expire_workflow: "Workflow expired",
  delete_workflow_memory: "Workflow memory cleared",
  save_workflow_memory: "Workflow memory saved",
  cancel_workflow_run: "Workflow stopped",
  expire_workflow_run: "Workflow run expired",
  advance_workflow_run: "Workflow advanced",
  approve_workflow: "Workflow enabled",
  attach_workflow: "Workflow updated",
  copy_workflow: "Workflow copied",
  import_workflow: "Workflow imported",
  set_repository_workflow: "Default workflow updated",
  continue_stream_run: "Workflow continued",
  stop_stream_run: "Workflow stopped",
  advance_stream_run: "Workflow advanced",
  save_shared_node: "Node saved",
  archive_shared_node: "Node archived",
};

// Actions whose result is immediately visible inline; stay quiet unless they fail.
const quiet = new Set<Action["type"]>([
  "set_settings",
  "set_agent_preference",
  "rename_device",
  "set_open_ai_key",
  "clear_open_ai_key",
  "set_dingus_persona",
  "reset_dingus_persona",
  "save_dingus_skin",
  "rename_dingus_skin",
  "describe_dingus_skin",
  "use_dingus_skin",
  "set_remote_access_config",
  "create_pairing_code",
  "cancel_pairing_code",
  "revoke_paired_device",
  "save_remote_host",
  "remove_remote_host",
  "set_repository_agent_config_trust",
  "set_repository_commands",
  "set_repository_servers",
  "set_repository_excluded_files",
  "save_task_definition",
  "delete_task_definition",
  "set_task_mapping",
  "create_stream",
  "edit_stream",
  "discard_stream",
  "name_stream",
  "name_session",
  "move_stream",
  "set_parent",
  "set_stream_workflow",
  "set_involvement",
  "set_note",
  "set_work_type",
  "set_stream_kind",
  "edit_context",
  "agent_edit_context",
  "add_context_image",
  "upload_context_image",
  "upload_stream_file",
  "add_context_comment",
  "edit_context_comment",
  "check_context_comment_tasks",
  "set_pull_request_task",
  "delete_context_comment",
  "react_to_context_comment",
  "resolve_context_thread",
  "accept_context_edits",
  "link_source",
  "unlink_source",
  "set_sources_read",
  "stage_files",
  "unstage_files",
  "add_review_comment",
  "add_review_finding",
  "reply_to_review_comment",
  "edit_review_comment",
  "clear_review_comments",
  "delete_review_comment",
  "set_review_comment_status",
  "update_review_comment",
  "report_review_coverage",
  "set_comment_state",
  "set_pull_request_comment_state",
  "use_local_checkout",
  "open_terminal",
  "close_terminal",
  "open_setup_terminal",
  "close_setup_terminal",
  "save_preview_setup",
  "start_session",
  "suggest_session_follow_up",
  "send_follow_up",
  "steer_session",
  "queue_session_message",
  "cancel_queued_message",
  "send_queued_message",
  "interrupt_session",
  "resolve_approval",
  "answer_session_question",
  "mark_session_reviewed",
  "end_session",
  "create_trigger",
  "edit_trigger",
  "save_trigger_source",
  "enable_trigger_source",
  "pause_trigger_source",
  "edit_workflow",
  "enable_workflow",
  "pause_workflow",
  "attach_workflow",
  "set_repository_workflow",
  "save_shared_node",
  "archive_shared_node",
  "receive_external_event",
  "admit_workflow_run",
  "expire_workflow",
  "save_workflow_memory",
  "start_building",
  "expire_workflow_run",
  "advance_workflow_run",
  "advance_stream_run",
]);

function labelOf(action: Action): string {
  if (action.type === "set_attention") {
    switch (action.change.state) {
      case "active":
        return "Restore stream";
      case "snoozed":
        return "Snooze stream";
      case "done":
        return "Archive stream";
      case "cancelled":
        return "Cancel stream";
    }
  }
  return labels[action.type];
}

function completedOf(action: Action): string {
  if (action.type === "set_attention") {
    switch (action.change.state) {
      case "active":
        return "Stream restored";
      case "snoozed":
        return "Stream snoozed";
      case "done":
        return "Stream archived";
      case "cancelled":
        return "Stream cancelled";
    }
  }
  return completedLabels[action.type];
}

interface FeedbackAction {
  label: string;
  onAction: () => void | Promise<void>;
}

interface FeedbackOptions {
  done?: string;
  streamId?: string | null;
  action?: FeedbackAction;
  durationMs?: number;
  quiet?: boolean;
}

interface Feedback {
  id: number;
  label: string;
  streamId: string | null;
  completed: string;
  state: "pending" | "success" | "error";
  error: ApiError | null;
  action?: FeedbackAction | undefined;
  durationMs?: number | undefined;
}

const DEFAULT_DISMISS_MS = 3000;
const ACTIONABLE_DISMISS_MS = 6000;

let nextId = 0;
let entries: readonly Feedback[] = [];
const listeners = new Set<() => void>();
const timers = new Map<number, ReturnType<typeof setTimeout>>();
function publish(next: readonly Feedback[]) {
  entries = next;
  for (const listener of listeners) listener();
}

/** Action feedback outlives the initiating control, menu, and view. */
export const actionFeedback = {
  snapshot: () => entries,
  subscribe: (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
  /** A string names a step of its own, such as a batch ("Snooze 3 streams");
   *  `options.done` is the calm sentence shown once finished. */
  start: (action: Action | string, options?: FeedbackOptions | string): Feedback => {
    const opts: FeedbackOptions = typeof options === "string" ? { done: options } : (options ?? {});
    const isQuiet = opts.quiet ?? (typeof action !== "string" && quiet.has(action.type));
    const entry: Feedback = {
      id: ++nextId,
      label: typeof action === "string" ? action : labelOf(action),
      completed: opts.done ?? (typeof action === "string" ? action : completedOf(action)),
      streamId:
        opts.streamId !== undefined
          ? opts.streamId
          : typeof action !== "string" && "streamId" in action
            ? action.streamId
            : null,
      state: "pending",
      error: null,
      action: opts.action,
      durationMs: opts.durationMs,
    };
    // Quiet actions still retain failures when finish() receives an error.
    if (!isQuiet) publish([...entries, entry]);
    return entry;
  },
  finish: (entry: Feedback, error: unknown) => {
    const { id } = entry;
    if (error !== null) {
      publish([
        ...entries.filter((item) => item.id !== id),
        { ...entry, state: "error", error: apiErrorOf(error) },
      ]);
    } else if (entries.some((item) => item.id === id)) {
      publish(entries.map((item) => (item.id === id ? { ...item, state: "success" } : item)));
      const delay =
        entry.durationMs ??
        (entry.action !== undefined ? ACTIONABLE_DISMISS_MS : DEFAULT_DISMISS_MS);
      timers.set(
        id,
        setTimeout(() => {
          actionFeedback.dismiss(id);
        }, delay),
      );
    }
  },
  dismiss: (id: number) => {
    clearTimeout(timers.get(id));
    timers.delete(id);
    publish(entries.filter((entry) => entry.id !== id));
  },
};
