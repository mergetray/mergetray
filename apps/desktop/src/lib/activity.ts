import type { IssueCommentEntry } from "../components/CommentEntry";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { Event } from "../bindings/Event";
import type { EventPayload } from "../bindings/EventPayload";
import type { PullRequestChange } from "../bindings/PullRequestChange";
import type { StreamRunState } from "../bindings/StreamRunState";

/** Failed requests may have committed meaningful changes before failing. */
export function activityEvents(events: Event[], actions: ActionRecord[]): Event[] {
  const succeeded = new Set(
    actions.filter((action) => action.status === "succeeded").map((action) => action.id),
  );
  return events.filter((event) => event.actionId === null || !succeeded.has(event.actionId));
}

const ROUTINE_EVENTS = new Set<EventPayload["type"]>([
  "terminal_opened",
  "terminal_closed",
  "session_turn_started",
  "environment_pulled",
  "changes_committed",
]);

/** Timeline entries describe changes, rather than successful requests to check state. */
export function streamActivity(actions: ActionRecord[], events: Event[]) {
  const visibleActions = actions.filter(
    (action) => action.status === "failed" || action.kind === "create_stream",
  );
  const changes = events.flatMap((event) => {
    const payload = event.payload;
    if (ROUTINE_EVENTS.has(payload.type)) return [];
    if (payload.type === "attention_changed" && payload.from === payload.to) return [];
    if (payload.type === "terminal_exited") {
      return payload.exitCode !== null && payload.exitCode !== 0 ? [event] : [];
    }
    if (payload.type === "pull_request_changed") {
      const meaningful = payload.changes.filter((change) => change.type !== "updated");
      return meaningful.length === 0
        ? []
        : [{ ...event, payload: { ...payload, changes: meaningful } }];
    }
    return [event];
  });
  return { actions: visibleActions, events: activityEvents(changes, visibleActions) };
}

function pullChange(change: PullRequestChange): string {
  switch (change.type) {
    case "merged":
      return "merged";
    case "merge_queue_rejected":
      return `rejected by the merge queue (${change.reason.replaceAll("_", " ")})`;
    case "closed":
      return "closed";
    case "reopened":
      return "reopened";
    case "ready_for_review":
      return "ready for review";
    case "converted_to_draft":
      return "converted to draft";
    case "review_requested":
      return `review requested from ${change.from}`;
    case "review_updated":
      return "review updated";
    case "viewer_mentioned":
      return "mentioned you";
    case "viewer_review_requested":
      return "your review requested";
    case "approved":
      return `approved by ${change.by}`;
    case "changes_requested":
      return `changes requested by ${change.by}`;
    case "checks_failed":
      return `checks failed: ${change.checks.join(", ")}`;
    case "checks_settled":
      return "check results updated";
    case "checks_passed":
      return "checks passed";
    case "conflicts_appeared":
      return "conflicts appeared";
    case "conflicts_resolved":
      return "conflicts resolved";
    case "pushed":
      return "new commits pushed";
    case "updated":
      return "updated";
  }
}

/** "AI replied" for an agent's session, "Replied" for a person. */
function byAgent(sessionId: string | null, verb: string): string {
  return sessionId === null ? `${verb.charAt(0).toUpperCase()}${verb.slice(1)}` : `AI ${verb}`;
}

const STREAM_RUN_CHANGE: Record<StreamRunState, string> = {
  ready: "Workflow moved to its next step",
  running: "Workflow step started",
  needs_you: "Workflow is waiting for you",
  finished: "Workflow finished",
  replaced: "Switched to another workflow",
};

export function eventLabel(payload: EventPayload): string {
  switch (payload.type) {
    case "pull_request_changed":
      return `PR #${String(payload.number)}: ${payload.changes.map(pullChange).join("; ")}`;
    case "pull_request_attached":
      return `Attached PR #${String(payload.number)}`;
    case "session_started":
      return `Started ${payload.provider} session: ${payload.title}`;
    case "session_named":
      return `Titled the session “${payload.title}”`;
    case "session_naming_failed":
      return `Couldn't generate a session title: ${payload.detail}`;
    case "session_turn_started":
      return "Session turn started";
    case "session_turn_finished":
      return `Session turn ${payload.status}${payload.error === null ? "" : `: ${payload.error}`}`;
    case "session_refill_cancelled":
      return "Cancelled automatic resume";
    case "session_refill_scheduled":
      return `Will try to resume after credit refill at ${new Date(payload.resumeAt).toLocaleString()}`;
    case "session_failed":
      return `Session failed: ${payload.message}`;
    case "session_needs_you":
      return `Session needs you: ${payload.message}`;
    case "approval_requested":
      return `Session requested ${payload.kind.replaceAll("_", " ")} approval`;
    case "approval_resolved":
      return `Session approval ${payload.status}`;
    case "sources_read_changed":
      return `Marked ${String(payload.sources.length)} sources ${payload.read ? "read" : "unread"}`;
    case "session_reviewed":
      return "Session result reviewed";
    case "pull_request_comment_state_changed":
      return payload.dismissed
        ? `Dismissed a comment on PR #${String(payload.number)}`
        : `Brought back a comment on PR #${String(payload.number)}`;
    case "session_ended":
      return "Session ended";
    case "session_watch_started":
      return "Session is waiting for other work";
    case "session_watch_fired":
      return `Woke the session after ${String(payload.events)} ${payload.events === 1 ? "event" : "events"}`;
    case "session_watch_ended":
      return `Session stopped waiting: ${payload.reason}`;
    case "session_reopened":
      return "Session reopened";
    case "terminal_exited":
      return `Terminal exited${payload.exitCode === null ? "" : ` with code ${String(payload.exitCode)}`}`;
    case "repository_registered":
      return "Repository registered";
    case "repository_removed":
      return "Repository removed";
    case "trigger_saved":
      return `Trigger saved: ${payload.name}`;
    case "trigger_deleted":
      return `Trigger deleted: ${payload.name}`;
    case "trigger_source_changed":
      return `Trigger source ${payload.change}: ${payload.description}`;
    case "task_definition_deleted":
      return "Task deleted";
    case "workflow_run_reviewed":
      return "Workflow result reviewed";
    case "workflow_run_changed":
      return `Workflow run ${payload.status}: ${payload.nodeId}`;
    case "workflow_memory_deleted":
      return "Workflow memory deleted";
    case "workflow_saved":
      return `Workflow saved: ${payload.name}`;
    case "workflow_state_changed":
      return `Workflow ${payload.state}: ${payload.name}`;
    case "external_event_received":
      return payload.matched ? "Trigger delivery received" : "Trigger delivery didn't match";
    case "repository_agent_config_trust_updated":
      return "Repository agent config choice updated";
    case "repository_post_agent_reviews_to_github_updated":
      return "Repository GitHub review posting updated";
    case "repository_commands_updated":
      return "Repository commands updated";
    case "repository_excluded_files_updated":
      return "Repository file filters updated";
    case "stream_created":
      return "Stream created";
    case "stream_edited":
      return `Updated ${payload.fields.join(" and ")}`;
    case "context_edited": {
      const what =
        payload.restoredFrom !== null
          ? `Restored context version ${String(payload.restoredFrom)}`
          : payload.sections.length > 0
            ? `Edited ${payload.sections.join(", ")}`
            : "Edited the context";
      return payload.reason === "" || payload.restoredFrom !== null
        ? what
        : `${what}: ${payload.reason}`;
    }
    case "agent_context_edited":
      return `AI proposed an edit to ${payload.section}${payload.reason === "" ? "" : `: ${payload.reason}`}`;
    // Seeing an AI edit in the doc marks it accepted; only undoing one is a choice.
    case "context_edits_decided":
      return `${payload.accepted ? "Saw" : "Undid"} ${
        payload.count === 1 ? "an AI edit" : `${String(payload.count)} AI edits`
      } to ${payload.sections.join(", ")}`;
    case "context_commented":
      return `${byAgent(payload.sessionId, payload.reply ? "replied" : "commented")}${
        payload.section === null ? "" : ` on ${payload.section}`
      }: ${payload.excerpt}`;
    case "context_comment_edited":
      return "Edited a comment";
    case "context_comment_deleted":
      return "Deleted a comment";
    case "context_comment_reacted":
      return `${payload.added ? "Reacted" : "Took back"} ${payload.emoji} on a comment`;
    case "context_thread_resolved":
      return `${byAgent(payload.sessionId, payload.resolved ? "resolved" : "reopened")} a comment thread`;
    case "stream_named":
      return `Titled “${payload.title}”`;
    case "stream_naming_failed":
      return `Couldn't generate a title: ${payload.detail}`;
    case "stream_moved":
      return "Stream moved to another repository";
    case "parent_changed":
      return payload.to === null ? "Moved to top level" : "Moved under another stream";
    case "parent_relation_changed":
      return payload.to === "stack"
        ? "Its PR builds on the parent stream's PR"
        : "Became required work of its parent stream";
    case "stream_workflow_changed":
      return payload.attached ? "Workflow attached" : "Workflow stage confirmed";
    case "stream_run_changed":
      return STREAM_RUN_CHANGE[payload.state];
    case "involvement_changed":
      return payload.involvement === null
        ? "Restored automatic involvement"
        : `Moved to ${payload.involvement === "team" ? "Team" : "Inbox"}`;
    case "attention_changed":
      return `Attention changed from ${payload.from} to ${payload.to}${
        payload.to === "snoozed" && payload.scope === "branch" ? ", with sub-streams" : ""
      }`;
    case "note_written":
      return `Note written: ${payload.text}`;
    case "note_cleared":
      return `Note cleared: ${payload.text}`;
    case "work_type_changed":
      return payload.to === null
        ? `Label cleared: ${payload.from ?? ""}`
        : `Label set to ${payload.to}`;
    case "stream_kind_changed":
      return payload.to === "issue" ? "Made an Issue" : "Made a Delivery";
    case "stream_pinned_changed":
      return payload.pinned ? "Pinned stream" : "Unpinned stream";
    case "source_linked":
      return `Linked ${payload.externalId}`;
    case "source_unlinked":
      return `Unlinked ${payload.externalId}`;
    case "environment_created":
      return payload.kind === "standalone"
        ? "Created working folder"
        : `Created ${payload.kind.replaceAll("_", " ")}: ${payload.branch}`;
    case "environment_retired":
      return "Environment retired";
    case "sketch_created":
      return `Added sketch “${payload.name}”`;
    case "sketch_renamed":
      return `Renamed a sketch to “${payload.name}”`;
    case "sketches_reordered":
      return "Reordered sketches";
    case "sketch_deleted":
      return `Deleted sketch “${payload.name}”`;
    case "sketch_opened":
      return payload.fromStreamId ? "Opened a sketch here from another stream" : "Opened a sketch";
    case "environment_recreated":
      return "Environment recreated";
    case "review_comments_cleared":
      return `Cleared ${String(payload.count)} local comments`;
    case "review_comments_synced_to_github":
      return `Updated ${String(payload.count)} review ${payload.count === 1 ? "thread" : "threads"} on GitHub`;
    case "code_review_changed":
      return `Code review ${payload.status}`;
    case "agent_review_posted":
      return payload.approved
        ? `Agent approved #${String(payload.number)}`
        : `Agent requested changes on #${String(payload.number)}`;
    case "review_comment_added":
      return `Commented on ${payload.path}:${String(payload.line)}`;
    case "review_comment_replied":
      return "Replied to a code comment";
    case "review_comment_edited":
      return payload.replyId === null ? "Edited a code comment" : "Edited a code reply";
    case "review_comment_deleted":
      return payload.replyId === null ? "Deleted a code comment" : "Deleted a code reply";
    case "review_comment_fixing":
      return "Agent started fixing a code comment";
    case "review_comment_status_changed":
      return payload.status === "open"
        ? "Reopened a code comment"
        : payload.status === "resolved"
          ? "Resolved a code comment"
          : "Marked a code comment won't fix";
    case "changes_committed":
      return `Committed ${String(payload.files)} file${payload.files === 1 ? "" : "s"}: ${payload.title}`;
    case "merged_locally":
      return `Merged ${payload.branch} into ${payload.into}`;
    case "environment_pulled":
      return "Environment pulled";
    case "joined_stack":
      return "Joined another stream's PR stack";
    case "worktree_removed":
      return `Worktree removed: ${payload.path}`;
    case "worktrees_pruned":
      return `Pruned ${String(payload.pruned)} worktrees`;
    case "terminal_opened":
      return "Terminal opened";
    case "terminal_closed":
      return "Terminal closed";
    case "preview_started":
      return "Preview started";
    case "preview_stopped":
      return "Preview stopped and resources cleaned up";
    case "preview_url_discovered":
      return `Preview address: ${payload.url}`;
    case "preview_simulator_discovered":
      return `Preview simulator: ${payload.udid}`;
    case "preview_teardown_updated":
      return "Preview teardown command corrected";
    case "preview_cleanup_failed":
      return `Preview cleanup failed: ${payload.detail}`;
  }
}

type TimelineItem =
  | { kind: "action"; entry: ActionRecord }
  | { kind: "comment"; entry: IssueCommentEntry }
  | { kind: "review" }
  | { kind: "event"; entry: Event };

/** Newest first, with stable identities breaking ties across polling responses. */
export function mergeByTime(
  actions: ActionRecord[],
  comments: IssueCommentEntry[],
  reviewAt: number | null,
  events: Event[],
): TimelineItem[] {
  const items: { at: number; item: TimelineItem }[] = [
    ...events.map((entry) => ({ at: entry.occurredAt, item: { kind: "event" as const, entry } })),
    ...actions.map((entry) => ({ at: entry.startedAt, item: { kind: "action" as const, entry } })),
    ...comments.map((entry) => ({ at: entry.at, item: { kind: "comment" as const, entry } })),
    ...(reviewAt === null ? [] : [{ at: reviewAt, item: { kind: "review" as const } }]),
  ];
  const key = (item: TimelineItem) =>
    item.kind === "review"
      ? "review"
      : item.kind === "comment"
        ? `comment:${item.entry.link.id}:${item.entry.comment.id}`
        : `${item.kind}:${item.entry.id}`;
  return items
    .sort((a, b) => b.at - a.at || key(b.item).localeCompare(key(a.item)))
    .map(({ item }) => item);
}
