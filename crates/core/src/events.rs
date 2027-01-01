//! Recorded changes for history, activity, and durable automation triggers.
//! Current state and live query inputs supply readiness facts; events are not
//! a complete state-replay log.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{Attention, EnvironmentKind, RepoRef, StreamOrigin, text_enum};
use crate::ids::{
    ActionId, ApprovalId, EnvironmentId, EventId, PullRequestId, RepositoryId, SessionId, StreamId,
    TerminalId, TriggerId, TriggerSourceId, WorkflowId,
};
use crate::pulls::PullRequestChange;
use crate::sessions::{ApprovalKind, ApprovalStatus, SessionProvider, TurnStatus};
use crate::time::Timestamp;

text_enum!(
    /// What a person did to a trigger's source.
    SourceChange {
        Saved => "saved",
        Enabled => "enabled",
        Paused => "paused",
        Deleted => "deleted",
    }
);

/// A stream field changed by an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum EditedField {
    Title,
    Intent,
}

const fn worktree_kind() -> EnvironmentKind {
    EnvironmentKind::Worktree
}

/// What happened. Stored as JSON with `type` as its tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum EventPayload {
    CodeReviewChanged {
        review_id: crate::ids::CodeReviewId,
        status: crate::code_reviews::ReviewStatus,
    },
    ReviewCommentsCleared {
        count: u32,
    },
    ReviewCommentsSyncedToGithub {
        count: u32,
    },
    /// The agent's review was posted to the pull request on GitHub.
    AgentReviewPosted {
        review_id: crate::ids::CodeReviewId,
        number: u32,
        /// The head it reviewed. A push past it asks for a re-review.
        head_sha: String,
        /// Its verdict: no open blocking comments. On your own pull request
        /// GitHub takes it as a comment, but the verdict still counts.
        approved: bool,
        /// The comments posted inline with it.
        comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    ReviewCommentAdded {
        comment_id: crate::ids::ReviewCommentId,
        path: String,
        line: u32,
    },
    ReviewCommentReplied {
        comment_id: crate::ids::ReviewCommentId,
    },
    ReviewCommentEdited {
        comment_id: crate::ids::ReviewCommentId,
        reply_id: Option<crate::ids::ReviewReplyId>,
    },
    ReviewCommentDeleted {
        comment_id: crate::ids::ReviewCommentId,
        reply_id: Option<crate::ids::ReviewReplyId>,
    },
    ReviewCommentFixing {
        comment_id: crate::ids::ReviewCommentId,
        session_id: SessionId,
    },
    ReviewCommentStatusChanged {
        comment_id: crate::ids::ReviewCommentId,
        status: crate::review_comments::CommentStatus,
    },

    SourcesReadChanged {
        sources: Vec<crate::reading::ReadSource>,
        read: bool,
    },
    RepositoryRegistered {
        repo: Option<RepoRef>,
        clone_path: String,
    },
    RepositoryRemoved {
        repository_id: RepositoryId,
        repo: Option<RepoRef>,
        clone_path: String,
        archived_streams_removed: u32,
        #[serde(default)]
        worktrees_removed: u32,
    },
    RepositoryCommandsUpdated,
    RepositoryAgentConfigTrustUpdated,
    RepositoryPostAgentReviewsToGithubUpdated,
    RepositoryExcludedFilesUpdated,
    StreamCreated {
        origin: StreamOrigin,
        parent_id: Option<StreamId>,
        repository_id: Option<RepositoryId>,
    },
    StreamEdited {
        fields: Vec<EditedField>,
    },
    /// The context doc's text changed: a person's edit, an accepted
    /// proposal, or a restored version.
    ContextEdited {
        revision: u32,
        /// Headings whose text changed.
        sections: Vec<String>,
        reason: String,
        session_id: Option<SessionId>,
        restored_from: Option<u32>,
    },
    /// An agent edited the context doc; the edit waits for review.
    AgentContextEdited {
        proposal_id: crate::ids::ContextProposalId,
        session_id: SessionId,
        section: String,
        reason: String,
    },
    /// A person accepted or undid agents' edits.
    ContextEditsDecided {
        accepted: bool,
        count: u32,
        sections: Vec<String>,
        revision: u32,
    },
    /// A person or an agent commented on the context doc.
    ContextCommented {
        comment_id: crate::ids::ContextCommentId,
        thread_id: crate::ids::ContextCommentId,
        /// The comment it answers; `None` when it starts a thread.
        parent_id: Option<crate::ids::ContextCommentId>,
        /// The agent's session; `None` for a person.
        session_id: Option<SessionId>,
        /// The heading the thread is about.
        section: Option<String>,
        reply: bool,
        /// The start of the comment, on one line.
        excerpt: String,
    },
    ContextCommentEdited {
        comment_id: crate::ids::ContextCommentId,
    },
    ContextCommentDeleted {
        comment_id: crate::ids::ContextCommentId,
    },
    ContextCommentReacted {
        comment_id: crate::ids::ContextCommentId,
        emoji: String,
        added: bool,
    },
    /// A thread was resolved, or reopened.
    ContextThreadResolved {
        thread_id: crate::ids::ContextCommentId,
        resolved: bool,
        session_id: Option<SessionId>,
    },
    /// MergeTray generated a title for a stream created without one.
    StreamNamed {
        title: String,
    },
    /// Generating a title failed; the stream keeps the one it started with.
    StreamNamingFailed {
        detail: String,
    },
    /// The stream moved to another repository (`None`: no repository).
    StreamMoved {
        from: Option<RepositoryId>,
        to: Option<RepositoryId>,
    },
    /// The stream became a sub-stream of another (`None`: top level).
    ParentChanged {
        from: Option<StreamId>,
        to: Option<StreamId>,
    },
    /// Why the stream sits under its parent changed: required work, or a PR
    /// stacked on the parent's PR. Classified from PR observations.
    ParentRelationChanged {
        from: crate::domain::ParentRelation,
        to: crate::domain::ParentRelation,
    },
    StreamWorkflowChanged {
        template: crate::stream_workflow::StreamWorkflowTemplate,
        stage: crate::stream_workflow::StreamWorkflowStage,
        attached: bool,
    },
    /// The stream's attached workflow moved, started or stopped a step, or ended.
    StreamRunChanged {
        workflow_id: WorkflowId,
        run_id: crate::ids::StreamRunId,
        state: crate::workflows::attached::StreamRunState,
        node_id: String,
    },
    InvolvementChanged {
        involvement: Option<crate::status::Involvement>,
    },
    AttentionChanged {
        from: Attention,
        to: Attention,
        snoozed_until: Option<Timestamp>,
        /// What a snooze covers. Missing from events recorded earlier.
        #[serde(default)]
        scope: Option<crate::domain::SnoozeScope>,
    },
    /// The person wrote a note to themselves, or changed it.
    NoteWritten {
        text: String,
    },
    /// The person cleared the note: it's no longer needed.
    NoteCleared {
        text: String,
    },
    /// The person labelled the stream as a kind of work, relabelled it, or
    /// cleared the label.
    WorkTypeChanged {
        from: Option<String>,
        to: Option<String>,
    },
    /// The stream became an Issue, which plans, or a Delivery, which builds.
    StreamKindChanged {
        from: crate::domain::StreamKind,
        to: crate::domain::StreamKind,
    },
    /// The stream was pinned to, or unpinned from, the top of the sidebar.
    StreamPinnedChanged {
        pinned: bool,
    },
    SourceLinked {
        external_id: String,
        url: String,
    },
    SourceUnlinked {
        external_id: String,
        url: String,
    },
    EnvironmentCreated {
        environment_id: EnvironmentId,
        /// Events recorded before local checkouts existed are all worktrees.
        #[serde(default = "worktree_kind")]
        kind: EnvironmentKind,
        branch: String,
        path: String,
        base_ref: String,
        base_commit: String,
    },
    EnvironmentRetired {
        environment_id: EnvironmentId,
    },
    /// This stream's stacked pull requests moved into the stream below it.
    /// No longer recorded: MergeTray doesn't follow stacks now. Kept so older
    /// history still loads.
    JoinedStack {
        into_stream_id: StreamId,
    },
    /// A worktree no stream used was removed from MergeTray's folder.
    WorktreeRemoved {
        path: String,
    },
    /// Git forgot records of worktrees whose folders were gone.
    WorktreesPruned {
        pruned: u32,
    },
    EnvironmentRecreated {
        environment_id: EnvironmentId,
    },
    ChangesCommitted {
        sha: String,
        title: String,
        files: u32,
    },
    /// A person merged the stream's branch into the repository's main branch
    /// in its main checkout, which is now at `sha`.
    MergedLocally {
        branch: String,
        into: String,
        sha: String,
    },
    EnvironmentPulled {
        environment_id: EnvironmentId,
    },
    TerminalOpened {
        terminal_id: TerminalId,
    },
    TerminalClosed {
        terminal_id: TerminalId,
    },
    PreviewStarted {
        terminal_id: TerminalId,
    },
    PreviewStopped,
    PreviewUrlDiscovered {
        url: String,
    },
    /// A running server said which iOS Simulator it runs in.
    PreviewSimulatorDiscovered {
        udid: String,
    },
    PreviewTeardownUpdated,
    PreviewCleanupFailed {
        detail: String,
    },
    /// The shell ended on its own; not caused by an action.
    TerminalExited {
        terminal_id: TerminalId,
        exit_code: Option<i32>,
    },
    SessionStarted {
        session_id: SessionId,
        provider: SessionProvider,
        title: String,
    },
    /// MergeTray generated a title for a session a person started by typing.
    SessionNamed {
        session_id: SessionId,
        title: String,
    },
    /// Generating a title failed; the session keeps the one it started with.
    SessionNamingFailed {
        session_id: SessionId,
        detail: String,
    },
    SessionTurnStarted {
        session_id: SessionId,
        turn_id: String,
    },
    /// A turn ended. A finished turn is not proof the stream is done.
    SessionTurnFinished {
        session_id: SessionId,
        turn_id: String,
        status: TurnStatus,
        error: Option<String>,
    },
    ApprovalRequested {
        session_id: SessionId,
        approval_id: ApprovalId,
        kind: ApprovalKind,
    },
    ApprovalResolved {
        session_id: SessionId,
        approval_id: ApprovalId,
        status: ApprovalStatus,
        #[serde(default)]
        kind: Option<ApprovalKind>,
    },
    /// The session can't continue (the provider stopped, or resume failed).
    SessionRefillCancelled {
        session_id: SessionId,
    },
    SessionRefillScheduled {
        session_id: SessionId,
        resume_at: Timestamp,
    },
    SessionFailed {
        session_id: SessionId,
        message: String,
    },
    /// An agent asked to be woken when something it named changes.
    SessionWatchStarted {
        session_id: SessionId,
    },
    /// Something a session was watching happened, and it's being woken.
    SessionWatchFired {
        session_id: SessionId,
        events: u32,
    },
    /// A watch ended without waking its session.
    SessionWatchEnded {
        session_id: SessionId,
        reason: String,
    },
    /// A person dismissed a comment on the pull request without answering
    /// it, or brought it back.
    PullRequestCommentStateChanged {
        number: u32,
        comment_id: String,
        dismissed: bool,
    },
    /// A person handled the session's latest result.
    SessionReviewed {
        session_id: SessionId,
        turn_id: String,
    },
    /// A person ended the session; the stream continues.
    SessionEnded {
        session_id: SessionId,
    },
    SessionReopened {
        session_id: SessionId,
    },
    /// An agent running in a terminal is waiting for the person there: an
    /// approval or a question. Answered in the terminal, not in MergeTray.
    SessionNeedsYou {
        session_id: SessionId,
        message: String,
    },
    PullRequestAttached {
        pull_request_id: PullRequestId,
        number: u32,
        url: String,
    },
    PullRequestChanged {
        pull_request_id: PullRequestId,
        number: u32,
        changes: Vec<PullRequestChange>,
    },
    /// A person made a sketch: a free design board of the repository's.
    SketchCreated {
        sketch_id: crate::ids::SketchId,
        name: String,
    },
    SketchRenamed {
        sketch_id: crate::ids::SketchId,
        name: String,
    },
    SketchesReordered {
        sketch_ids: Vec<crate::ids::SketchId>,
    },
    SketchDeleted {
        sketch_id: crate::ids::SketchId,
        name: String,
    },
    /// A person opened a sketch in this stream, from the one that had it open.
    SketchOpened {
        sketch_id: crate::ids::SketchId,
        from_stream_id: Option<StreamId>,
    },
    /// A person added or changed a trigger.
    TriggerSaved {
        trigger_id: TriggerId,
        name: String,
    },
    TriggerDeleted {
        trigger_id: TriggerId,
        name: String,
    },
    /// A person added, changed, resumed, paused, or deleted one of a
    /// trigger's sources.
    TriggerSourceChanged {
        source_id: TriggerSourceId,
        trigger_id: TriggerId,
        /// What the source is, in a line.
        description: String,
        change: SourceChange,
    },
    /// A person deleted a reusable task.
    TaskDefinitionDeleted {
        definition_id: crate::ids::TaskDefinitionId,
    },
    WorkflowRunReviewed {
        workflow_id: WorkflowId,
        run_id: crate::ids::WorkflowRunId,
    },
    WorkflowRunChanged {
        workflow_id: WorkflowId,
        run_id: crate::ids::WorkflowRunId,
        status: crate::workflows::WorkflowRunStatus,
        node_id: String,
    },
    /// A person deleted a workflow memory note.
    WorkflowMemoryDeleted {
        workflow_id: WorkflowId,
        run_id: crate::ids::WorkflowRunId,
    },
    /// A person added or changed a workflow's definition.
    WorkflowSaved {
        workflow_id: WorkflowId,
        name: String,
    },
    /// A workflow was enabled, paused, or archived.
    WorkflowStateChanged {
        workflow_id: WorkflowId,
        name: String,
        state: crate::workflows::WorkflowState,
    },
    /// A delivery to a trigger that proved itself, recorded once per
    /// `external_id` on the trigger. Only a matched delivery triggers
    /// automations.
    ExternalEventReceived {
        trigger_id: TriggerId,
        /// The source it came through.
        source_id: TriggerSourceId,
        /// The delivery's identity, as its source names it: GitHub's ids,
        /// an HTTP delivery ID or `sha256:` and the body's hash, or `link:`
        /// and a fresh id.
        external_id: String,
        /// SHA-256 hash of the raw HTTP body for HMAC sources, so replaying
        /// a signed body with a forged delivery-ID header is still caught.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(skip)]
        body_hash: Option<String>,
        matched: bool,
        /// Template variables bound from the body, by name. Missing values
        /// are absent.
        bindings: BTreeMap<String, String>,
        /// The body as JSON, or as a string when it isn't JSON.
        payload: serde_json::Value,
    },
}

impl EventPayload {
    /// The tag stored in the `kind` column, matching the serialized `type`.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ReviewCommentFixing { .. } => "review_comment_fixing",
            Self::ReviewCommentStatusChanged { .. } => "review_comment_status_changed",
            Self::ReviewCommentDeleted { .. } => "review_comment_deleted",
            Self::ReviewCommentEdited { .. } => "review_comment_edited",
            Self::ReviewCommentReplied { .. } => "review_comment_replied",
            Self::ReviewCommentsCleared { .. } => "review_comments_cleared",
            Self::ReviewCommentsSyncedToGithub { .. } => "review_comments_synced_to_github",
            Self::ReviewCommentAdded { .. } => "review_comment_added",
            Self::CodeReviewChanged { .. } => "code_review_changed",
            Self::AgentReviewPosted { .. } => "agent_review_posted",
            Self::RepositoryRegistered { .. } => "repository_registered",
            Self::RepositoryRemoved { .. } => "repository_removed",
            Self::RepositoryCommandsUpdated => "repository_commands_updated",
            Self::RepositoryAgentConfigTrustUpdated => "repository_agent_config_trust_updated",
            Self::RepositoryPostAgentReviewsToGithubUpdated => {
                "repository_post_agent_reviews_to_github_updated"
            }
            Self::RepositoryExcludedFilesUpdated => "repository_excluded_files_updated",
            Self::StreamCreated { .. } => "stream_created",
            Self::StreamEdited { .. } => "stream_edited",
            Self::ContextEdited { .. } => "context_edited",
            Self::AgentContextEdited { .. } => "agent_context_edited",
            Self::ContextEditsDecided { .. } => "context_edits_decided",
            Self::ContextCommented { .. } => "context_commented",
            Self::ContextCommentEdited { .. } => "context_comment_edited",
            Self::ContextCommentDeleted { .. } => "context_comment_deleted",
            Self::ContextCommentReacted { .. } => "context_comment_reacted",
            Self::ContextThreadResolved { .. } => "context_thread_resolved",
            Self::StreamNamed { .. } => "stream_named",
            Self::StreamNamingFailed { .. } => "stream_naming_failed",
            Self::StreamMoved { .. } => "stream_moved",
            Self::ParentChanged { .. } => "parent_changed",
            Self::ParentRelationChanged { .. } => "parent_relation_changed",
            Self::StreamWorkflowChanged { .. } => "stream_workflow_changed",
            Self::StreamRunChanged { .. } => "stream_run_changed",
            Self::InvolvementChanged { .. } => "involvement_changed",
            Self::AttentionChanged { .. } => "attention_changed",
            Self::NoteWritten { .. } => "note_written",
            Self::NoteCleared { .. } => "note_cleared",
            Self::WorkTypeChanged { .. } => "work_type_changed",
            Self::StreamKindChanged { .. } => "stream_kind_changed",
            Self::StreamPinnedChanged { .. } => "stream_pinned_changed",
            Self::SourceLinked { .. } => "source_linked",
            Self::SourceUnlinked { .. } => "source_unlinked",
            Self::EnvironmentCreated { .. } => "environment_created",
            Self::EnvironmentRetired { .. } => "environment_retired",
            Self::JoinedStack { .. } => "joined_stack",
            Self::WorktreeRemoved { .. } => "worktree_removed",
            Self::WorktreesPruned { .. } => "worktrees_pruned",
            Self::EnvironmentRecreated { .. } => "environment_recreated",
            Self::ChangesCommitted { .. } => "changes_committed",
            Self::MergedLocally { .. } => "merged_locally",
            Self::EnvironmentPulled { .. } => "environment_pulled",
            Self::TerminalOpened { .. } => "terminal_opened",
            Self::TerminalClosed { .. } => "terminal_closed",
            Self::PreviewStarted { .. } => "preview_started",
            Self::PreviewStopped => "preview_stopped",
            Self::PreviewUrlDiscovered { .. } => "preview_url_discovered",
            Self::PreviewSimulatorDiscovered { .. } => "preview_simulator_discovered",
            Self::PreviewTeardownUpdated => "preview_teardown_updated",
            Self::PreviewCleanupFailed { .. } => "preview_cleanup_failed",
            Self::TerminalExited { .. } => "terminal_exited",
            Self::SessionStarted { .. } => "session_started",
            Self::SessionNamed { .. } => "session_named",
            Self::SessionNamingFailed { .. } => "session_naming_failed",
            Self::SessionTurnStarted { .. } => "session_turn_started",
            Self::SessionTurnFinished { .. } => "session_turn_finished",
            Self::ApprovalRequested { .. } => "approval_requested",
            Self::ApprovalResolved { .. } => "approval_resolved",
            Self::SessionRefillCancelled { .. } => "session_refill_cancelled",
            Self::SessionRefillScheduled { .. } => "session_refill_scheduled",
            Self::SessionFailed { .. } => "session_failed",
            Self::SessionWatchStarted { .. } => "session_watch_started",
            Self::SessionWatchFired { .. } => "session_watch_fired",
            Self::SessionWatchEnded { .. } => "session_watch_ended",
            Self::SourcesReadChanged { .. } => "sources_read_changed",
            Self::PullRequestCommentStateChanged { .. } => "pull_request_comment_state_changed",
            Self::SessionReviewed { .. } => "session_reviewed",
            Self::SessionEnded { .. } => "session_ended",
            Self::SessionReopened { .. } => "session_reopened",
            Self::SessionNeedsYou { .. } => "session_needs_you",
            Self::PullRequestAttached { .. } => "pull_request_attached",
            Self::PullRequestChanged { .. } => "pull_request_changed",
            Self::SketchCreated { .. } => "sketch_created",
            Self::SketchRenamed { .. } => "sketch_renamed",
            Self::SketchesReordered { .. } => "sketches_reordered",
            Self::SketchDeleted { .. } => "sketch_deleted",
            Self::SketchOpened { .. } => "sketch_opened",
            Self::TriggerSaved { .. } => "trigger_saved",
            Self::TriggerDeleted { .. } => "trigger_deleted",
            Self::TriggerSourceChanged { .. } => "trigger_source_changed",
            Self::TaskDefinitionDeleted { .. } => "task_definition_deleted",
            Self::WorkflowRunChanged { .. } => "workflow_run_changed",
            Self::WorkflowRunReviewed { .. } => "workflow_run_reviewed",
            Self::WorkflowMemoryDeleted { .. } => "workflow_memory_deleted",
            Self::WorkflowSaved { .. } => "workflow_saved",
            Self::WorkflowStateChanged { .. } => "workflow_state_changed",
            Self::ExternalEventReceived { .. } => "external_event_received",
        }
    }
}

/// One recorded event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Event {
    pub id: EventId,
    pub stream_id: Option<StreamId>,
    pub repository_id: Option<RepositoryId>,
    /// The action that caused this event, when there was one.
    pub action_id: Option<ActionId>,
    pub payload: EventPayload,
    pub occurred_at: Timestamp,
}
