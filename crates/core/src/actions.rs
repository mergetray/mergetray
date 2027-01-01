//! The action interface for requested changes. Every invocation is logged with
//! its actor, arguments, and outcome. Runtime observations persist through their
//! own core paths. See `Core::dispatch`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{
    Environment, IssueRef, Repository, Stream, StreamLink, TerminalSession, text_enum,
};
use crate::ids::{
    ActionId, ApprovalId, DeviceId, EnvironmentId, EventId, LinkId, PullRequestId, RepositoryId,
    SessionId, StreamId, TerminalId, TriggerId, TriggerSourceId, WorkflowId,
};
use crate::prompts::AgentTask;
use crate::pulls::{PullRequest, PullRequestChange};
use crate::sessions::{ApprovalDecision, Session, SessionProvider};
use crate::settings::{AgentPreference, Settings};
use crate::time::Timestamp;
use crate::triggers::sources::{TriggerSource, TriggerSourceInput};
use crate::triggers::{DeliveryStatus, Trigger, TriggerDefinition};
use crate::workflows::{Workflow, WorkflowDefinition};

pub use crate::domain::ActorKind;

/// The caller's provenance. Coding sessions must carry their existing
/// MergeTray identity when requesting an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Actor {
    Human,
    Hook,
    Sync,
    Automation,
    Agent {
        session_id: SessionId,
    },
    /// A delivery through this source of this trigger, proven by the
    /// source's secret. May only record its own event.
    External {
        trigger_id: TriggerId,
        source_id: TriggerSourceId,
    },
    /// MergeTray polling this source of this trigger. May only record its
    /// own trigger's event, with the item's identity.
    Source {
        trigger_id: TriggerId,
        source_id: TriggerSourceId,
    },
}

impl Actor {
    pub const fn kind(self) -> ActorKind {
        match self {
            Self::Human => ActorKind::Human,
            Self::Hook => ActorKind::Hook,
            Self::Sync => ActorKind::Sync,
            Self::Automation => ActorKind::Automation,
            Self::Agent { .. } => ActorKind::Agent,
            Self::External { .. } => ActorKind::External,
            Self::Source { .. } => ActorKind::Source,
        }
    }

    pub const fn trigger_id(self) -> Option<TriggerId> {
        match self {
            Self::External { trigger_id, .. } | Self::Source { trigger_id, .. } => Some(trigger_id),
            Self::Human | Self::Hook | Self::Sync | Self::Automation | Self::Agent { .. } => None,
        }
    }

    pub const fn source_id(self) -> Option<TriggerSourceId> {
        match self {
            Self::External { source_id, .. } | Self::Source { source_id, .. } => Some(source_id),
            Self::Human | Self::Hook | Self::Sync | Self::Automation | Self::Agent { .. } => None,
        }
    }

    pub const fn session_id(self) -> Option<SessionId> {
        match self {
            Self::Agent { session_id } => Some(session_id),
            Self::Human
            | Self::Hook
            | Self::Sync
            | Self::Automation
            | Self::External { .. }
            | Self::Source { .. } => None,
        }
    }
}

text_enum!(
    /// Which saved repository command to run in a stream's environment.
    RepositoryCommand {
        Launch => "launch",
        Checks => "checks",
        Preview => "preview",
    }
);

text_enum!(
    /// Lifecycle of a logged action.
    ActionStatus {
        Running => "running",
        Succeeded => "succeeded",
        Failed => "failed",
    }
);

/// An external source to create a stream from. Facts are fetched by the core
/// at creation time, so an actor cannot supply invented source details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SourceInput {
    GithubIssue {
        issue: IssueRef,
    },
    /// `id` is Linear's id for the issue, or its identifier, such as `ENG-123`.
    LinearIssue {
        id: String,
    },
}

/// A requested change to a stream's attention state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum AttentionChange {
    Active,
    /// Hidden until `until`, or until new activity when `until` is `None`.
    /// A branch snooze also defers the streams under it, which keep their own
    /// snoozes. Without a scope, a stream with a PR snoozes alone (its stack
    /// stays in view) and any other stream snoozes its branch.
    Snoozed {
        until: Option<Timestamp>,
        #[serde(default)]
        scope: Option<crate::domain::SnoozeScope>,
    },
    /// Closed because its intended work is resolved.
    Done,
    /// Closed because the work was dropped, not delivered.
    Cancelled,
}

/// A requested change to what the person has done about an issue comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum CommentChange {
    /// The person read it.
    Viewed,
    /// Hidden until `until`, or until a newer comment when `until` is `None`.
    Snoozed { until: Option<Timestamp> },
    /// Back in view: wakes a snooze and reopens a done comment.
    Active,
    /// Handled; nothing more to do about it.
    Done,
}

/// Every state-changing operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Action {
    SaveTaskDefinition {
        #[serde(default)]
        execution_policy: crate::sessions::ExecutionPolicy,
        id: Option<crate::ids::TaskDefinitionId>,
        expected_revision: Option<u32>,
        name: String,
        template: String,
        parameters: Vec<crate::tasks::TaskParameter>,
        #[serde(default)]
        result_schema: Option<serde_json::Value>,
    },
    DeleteTaskDefinition {
        definition_id: crate::ids::TaskDefinitionId,
    },
    SetTaskMapping {
        rule: crate::readiness::RuleId,
        definition_id: Option<crate::ids::TaskDefinitionId>,
    },
    CheckForUpdates,
    UpdateAndRestart {
        version: String,
    },
    /// Saves every setting except the default agent and model shortlists,
    /// which `SetAgentPreference` owns. The outcome carries the saved record.
    SetSettings {
        settings: Settings,
    },
    SetAgentPreference {
        preference: AgentPreference,
    },
    /// Rename this MergeTray installation's device identity.
    RenameDevice {
        name: String,
    },
    /// Checks an OpenAI API key for Dingus's voice and keeps it in the
    /// Keychain. The action log never records it.
    SetOpenAiKey {
        key: String,
    },
    /// Forgets the OpenAI API key, which turns Dingus's voice off.
    ClearOpenAiKey,
    /// Saves the person's own persona for Dingus's next conversations.
    SetDingusPersona {
        text: String,
    },
    /// Puts Dingus back on the bundled persona.
    ResetDingusPersona,
    /// Saves a skin for Dingus, or replaces a saved one's look (`skin_id`) when refining it.
    SaveDingusSkin {
        #[serde(default)]
        skin_id: Option<crate::ids::DingusSkinId>,
        name: String,
        #[serde(default)]
        description: String,
        source: String,
        picture: String,
    },
    RenameDingusSkin {
        skin_id: crate::ids::DingusSkinId,
        name: String,
    },
    /// Edits what a skin was asked to be, without rewriting the skin.
    DescribeDingusSkin {
        skin_id: crate::ids::DingusSkinId,
        description: String,
    },
    DeleteDingusSkin {
        skin_id: crate::ids::DingusSkinId,
    },
    /// Puts a saved skin on Dingus, or the wizard when `skin_id` is empty.
    UseDingusSkin {
        #[serde(default)]
        skin_id: Option<crate::ids::DingusSkinId>,
    },
    /// Saves the skin in a shared skin file's `contents` as a new skin.
    ImportDingusSkin {
        contents: String,
    },
    /// Enable or disable host remote access and optionally update its listen port.
    SetRemoteAccessConfig {
        enabled: bool,
        #[serde(default)]
        port: Option<u16>,
    },
    /// Generate a fresh one-time pairing code (replaces any active code).
    CreatePairingCode,
    /// Cancel any currently active one-time pairing code.
    CancelPairingCode,
    /// Revoke a paired client device so its bearer token is immediately rejected.
    RevokePairedDevice {
        device_id: DeviceId,
    },
    /// Save or update a remote host on this client. Omit `token` when updating an
    /// existing host to keep its current bearer token.
    SaveRemoteHost {
        device_id: DeviceId,
        name: String,
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        tailscale_node_id: Option<String>,
        #[serde(default)]
        token: Option<String>,
    },
    /// Remove a saved remote host and its stored bearer token.
    RemoveRemoteHost {
        device_id: DeviceId,
    },
    /// Register the user's existing local clone as a repository.
    RegisterRepository {
        path: String,
    },
    /// Remove a registered repository from MergeTray. Deletes its worktrees in
    /// MergeTray's folder, uncommitted changes included; leaves its local clone
    /// and branches on disk. Refused while the repository has open streams or unarchived
    /// routines or workflows. Keeps archived streams by default unless
    /// `remove_archived_streams` is set.
    RemoveRepository {
        repository_id: RepositoryId,
        #[serde(default)]
        remove_archived_streams: bool,
    },
    SetRepositoryCommands {
        repository_id: RepositoryId,
        launch_command: String,
        checks_command: String,
    },
    /// Replace the repository's servers: the commands that serve its web
    /// pages in Design. Servers keep their ids by id, then by name.
    SetRepositoryServers {
        repository_id: RepositoryId,
        servers: Vec<crate::previews::ServerSpec>,
    },
    /// Start an agent session, in a new stream, that works out the
    /// repository's servers again and saves them after approval.
    RediscoverPreviewServers {
        repository_id: RepositoryId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
    },
    SetRepositoryAgentConfigTrust {
        repository_id: RepositoryId,
        trusted: bool,
    },
    SetRepositoryPostAgentReviewsToGithub {
        repository_id: RepositoryId,
        enabled: bool,
    },
    SetRepositoryExcludedFiles {
        repository_id: RepositoryId,
        patterns: Vec<String>,
    },
    /// Create a stream: freeform, from an issue, and/or as a child.
    CreateStream {
        title: String,
        intent: String,
        repository_id: Option<RepositoryId>,
        parent_id: Option<StreamId>,
        source: Option<SourceInput>,
        /// Work in the repository's local checkout instead of a worktree of its own.
        local_checkout: bool,
        /// Omitted, a stream is an Issue, unless it comes from a linked
        /// GitHub issue or sits under an Issue: those are Delivery.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        kind: Option<crate::domain::StreamKind>,
    },
    /// Idempotently create or return the hidden singleton Oracle system stream.
    EnsureOracleStream,
    /// Change a stream's title or intent. `None` leaves a field unchanged.
    EditStream {
        stream_id: StreamId,
        title: Option<String>,
        intent: Option<String>,
    },
    /// Copy a local image file into the stream's context images, so its
    /// context can show it and agents can open it by path.
    AddContextImage {
        stream_id: StreamId,
        path: String,
    },
    /// Store uploaded image bytes in the stream's context images, so its
    /// context can show it and agents can open it by path.
    UploadContextImage {
        stream_id: StreamId,
        file_name: String,
        /// Standard base64-encoded image bytes.
        data_base64: String,
    },
    /// Store uploaded file bytes for a stream so its sessions and terminals on
    /// this machine can inspect the file by path.
    UploadStreamFile {
        stream_id: StreamId,
        file_name: String,
        /// Standard base64-encoded file bytes.
        data_base64: String,
    },
    /// Replace the title MergeTray gave an unnamed stream with a generated
    /// one. Skipped if the title is no longer `replacing`, so a person's edit
    /// wins. Only MergeTray's own naming takes this action.
    NameStream {
        stream_id: StreamId,
        title: String,
        replacing: String,
    },
    /// Move a stream to another repository, or to none. Refused once the stream
    /// has a worktree or a pull request, which belong to its repository, and
    /// while its working folder is being prepared. A workflow that hasn't
    /// started work and came with the old repository gives way to the new
    /// repository's default; one a person picked stays while it still fits.
    MoveStream {
        stream_id: StreamId,
        repository_id: Option<RepositoryId>,
    },
    /// Make streams sub-streams of `parent_id`, or top-level streams when it's
    /// `None`. Refused if a stream would end up inside itself.
    SetParent {
        stream_ids: Vec<StreamId>,
        parent_id: Option<StreamId>,
    },
    SetStreamWorkflow {
        stream_id: StreamId,
        template: crate::stream_workflow::StreamWorkflowTemplate,
        stage: crate::stream_workflow::StreamWorkflowStage,
        expected_stage: Option<crate::stream_workflow::StreamWorkflowStage>,
        expected_head: Option<String>,
    },
    SetInvolvement {
        stream_id: StreamId,
        involvement: Option<crate::status::Involvement>,
    },
    SetAttention {
        stream_id: StreamId,
        change: AttentionChange,
    },
    /// Commit some of the stream's uncommitted files in its worktree, with the
    /// message given. Other changes, staged or not, stay uncommitted. Refused
    /// while a session is working there.
    ///
    /// With `staged`, it commits the index as it stands instead (the Staged
    /// lens): `paths` is what was staged when the person chose to commit, and
    /// it's refused if that has changed. Unstaged edits stay unstaged.
    CommitChanges {
        stream_id: StreamId,
        paths: Vec<String>,
        title: String,
        body: String,
        staged: bool,
    },
    /// Merge the stream's branch into the main branch of a repository with no
    /// GitHub remote, in its main checkout: a fast-forward when it can be,
    /// otherwise a merge commit. Refused, leaving everything as it was, when
    /// the stream has uncommitted changes or nothing to merge, or the main
    /// checkout isn't on the main branch, has uncommitted changes, or the
    /// merge would conflict. Only a person can merge, and it isn't undone.
    MergeIntoBase {
        stream_id: StreamId,
    },
    /// Commit every uncommitted change in the stream's worktree with the
    /// message given (`paths` must be all of them), then merge as
    /// `MergeIntoBase` does. What would refuse the merge whatever was
    /// committed refuses before committing. Only a person can do it.
    CommitAndMergeIntoBase {
        stream_id: StreamId,
        paths: Vec<String>,
        title: String,
        body: String,
    },
    /// Comment on a line of the stream's diff. `line_text` is that line, so
    /// the comment can find it again as the code moves.
    AddReviewComment {
        stream_id: StreamId,
        path: String,
        side: crate::review_comments::CommentSide,
        line: u32,
        line_text: String,
        body: String,
    },
    /// A finding from the agent's active review turn.
    AddReviewFinding {
        stream_id: StreamId,
        path: String,
        side: crate::review_comments::CommentSide,
        line: u32,
        line_text: String,
        body: String,
        severity: crate::review_comments::CommentSeverity,
    },
    /// Report inspected files and, optionally, completion of this review turn.
    ReportReviewCoverage {
        session_id: SessionId,
        paths: Vec<String>,
        complete: bool,
    },
    /// Reply to a review comment's thread.
    ReplyToReviewComment {
        comment_id: crate::ids::ReviewCommentId,
        body: String,
    },
    /// Rewrite your own comment, or your reply when `reply_id` is given.
    EditReviewComment {
        comment_id: crate::ids::ReviewCommentId,
        reply_id: Option<crate::ids::ReviewReplyId>,
        body: String,
    },
    /// Clear local threads for a fresh review, retaining round history.
    ClearReviewComments {
        stream_id: StreamId,
    },
    /// Publish pending local replies and resolve/reopen changes on GitHub-linked
    /// review comments back to the stream's open pull request. Empty `comment_ids`
    /// syncs all comments with pending changes.
    SyncReviewCommentsToGithub {
        stream_id: StreamId,
        comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    /// Delete your own comment and its replies, or just your reply.
    DeleteReviewComment {
        comment_id: crate::ids::ReviewCommentId,
        reply_id: Option<crate::ids::ReviewReplyId>,
    },
    /// Resolve, won't-fix, or reopen any comment's thread.
    SetReviewCommentStatus {
        comment_id: crate::ids::ReviewCommentId,
        status: crate::review_comments::CommentStatus,
    },
    /// Stage some of the stream's unstaged files, new ones included.
    StageFiles {
        stream_id: StreamId,
        paths: Vec<String>,
    },
    /// Unstage files while keeping their worktree contents.
    UnstageFiles {
        stream_id: StreamId,
        paths: Vec<String>,
    },
    /// A person's edit to the stream's context doc: its whole Markdown.
    /// Refused when the doc moved past `base_revision`, so no one's edit is
    /// lost. Writes a version when the text changes.
    EditContext {
        stream_id: StreamId,
        base_revision: u32,
        markdown: String,
        /// Why, in a line; may be empty.
        reason: String,
    },
    /// An agent's edit to one section of the context doc. It lands at once,
    /// as its own version, marked as not reviewed until a person accepts or
    /// undoes it. `doc` names an issue's doc (`owner/repo#12`); `None` finds
    /// the section in any doc. Refused when the doc moved past `base_revision`.
    AgentEditContext {
        stream_id: StreamId,
        doc: Option<String>,
        section: Option<String>,
        edit: crate::context::ContextEdit,
        reason: String,
        base_revision: u32,
    },
    /// Mark agents' edits as reviewed; the text stays as it is.
    AcceptContextEdits {
        stream_id: StreamId,
        proposal_ids: Vec<crate::ids::ContextProposalId>,
    },
    /// Put back what agents' edits replaced, newest first, as one version.
    UndoContextEdits {
        stream_id: StreamId,
        proposal_ids: Vec<crate::ids::ContextProposalId>,
    },
    /// Write an earlier version's text as a new version. History is kept.
    RestoreContextVersion {
        stream_id: StreamId,
        revision: u32,
        base_revision: u32,
    },
    /// Comment on the context doc: start a thread, optionally about one
    /// section or quote, or answer the comment `reply_to`, at any depth.
    AddContextComment {
        stream_id: StreamId,
        reply_to: Option<crate::ids::ContextCommentId>,
        /// A heading in the doc, for a new thread.
        section: Option<String>,
        /// For an inline thread: the text it's about, as the doc shows it.
        quote: Option<String>,
        body: String,
    },
    /// Change the text of your own comment. With `base`, the text the edit
    /// was made from, it's refused if the comment has changed since.
    EditContextComment {
        stream_id: StreamId,
        comment_id: crate::ids::ContextCommentId,
        base: Option<String>,
        body: String,
    },
    /// Tick or untick task boxes in any comment. `body` is `base`, the text
    /// the person saw, with only the marks inside its `[ ]` and `[x]` boxes
    /// changed; it's refused if the comment has changed since.
    CheckContextCommentTasks {
        stream_id: StreamId,
        comment_id: crate::ids::ContextCommentId,
        base: String,
        body: String,
    },
    /// Delete a comment. With replies after it, it keeps its place without its text.
    DeleteContextComment {
        stream_id: StreamId,
        comment_id: crate::ids::ContextCommentId,
    },
    /// Add or take back a reaction from `context_comments::REACTIONS`.
    ReactToContextComment {
        stream_id: StreamId,
        comment_id: crate::ids::ContextCommentId,
        emoji: String,
        add: bool,
    },
    /// Resolve or reopen the thread `thread_id` is in.
    ResolveContextThread {
        stream_id: StreamId,
        thread_id: crate::ids::ContextCommentId,
        resolved: bool,
    },
    /// Delete a stream nobody has put anything in: no context, issue, note,
    /// worktree, session, terminal, pull request, or sub-stream. A stream with
    /// any of those is archived instead.
    DiscardStream {
        stream_id: StreamId,
    },
    /// Write the stream's note, replacing any earlier one. Blank clears it.
    SetNote {
        stream_id: StreamId,
        text: String,
    },
    /// Label what kind of work the stream is, such as Epic or Issue,
    /// replacing any earlier label. Blank clears it. The label changes no
    /// behavior, so a stream can be reclassified as its scope changes.
    SetWorkType {
        stream_id: StreamId,
        work_type: String,
    },
    /// Make the stream an Issue, which plans, or a Delivery, which builds.
    /// Delivery → Issue is refused once the stream has commits ahead of its
    /// base, uncommitted changes or a pull request, or while it's building:
    /// that work ships from a Delivery stream.
    SetStreamKind {
        stream_id: StreamId,
        kind: crate::domain::StreamKind,
    },
    /// Pin or unpin the stream at the top of the sidebar.
    SetStreamPinned {
        stream_id: StreamId,
        pinned: bool,
    },
    /// Link another external source to an existing stream, such as a second
    /// issue that will be solved in the same pull request. The first issue a
    /// person links moves a stream that hasn't started work to the issue's
    /// repository, when it's registered.
    LinkSource {
        stream_id: StreamId,
        source: SourceInput,
    },
    /// Remove an issue linked to a stream.
    UnlinkSource {
        stream_id: StreamId,
        link_id: LinkId,
    },
    /// Fetch a linked source's facts again, such as an issue's new comments.
    RefreshSource {
        stream_id: StreamId,
        link_id: LinkId,
    },
    /// Record what the person did about a comment on a linked GitHub issue.
    SetCommentState {
        stream_id: StreamId,
        link_id: LinkId,
        comment_id: String,
        change: CommentChange,
    },
    /// Dismiss a comment on the stream's open pull request that waits for an
    /// answer (or bring it back), without replying on GitHub.
    SetPullRequestCommentState {
        stream_id: StreamId,
        /// The pull request's number.
        number: u32,
        /// GitHub's node id for the comment, review, or thread reply.
        comment_id: String,
        dismissed: bool,
    },
    /// Create the stream's worktree if it doesn't have one yet.
    EnsureEnvironment {
        stream_id: StreamId,
    },
    /// Fast-forward the stream's checked-out branch from its upstream.
    PullLatest {
        stream_id: StreamId,
    },
    /// Work in the repository's local checkout instead of a worktree. Only
    /// before the stream has a worktree, and while no other stream uses the
    /// checkout.
    UseLocalCheckout {
        stream_id: StreamId,
    },
    /// Remove the stream's worktree, keeping its branch. Refused while it has
    /// uncommitted changes or running terminals unless `force` is set (which
    /// closes running terminals and discards uncommitted changes). For a local
    /// checkout or a worktree made outside MergeTray, stop using it; nothing is
    /// removed.
    RetireEnvironment {
        stream_id: StreamId,
        #[serde(default)]
        force: bool,
    },
    /// Stop using this exact local checkout or external worktree without deleting it.
    ReleaseEnvironment {
        stream_id: StreamId,
        environment_id: EnvironmentId,
    },
    /// Rebuild a retired or missing worktree from the recorded branch, or use
    /// the local checkout (or a worktree made outside MergeTray) again.
    RecreateEnvironment {
        stream_id: StreamId,
    },
    /// Start a shell in the stream's worktree, creating the worktree if needed.
    OpenTerminal {
        stream_id: StreamId,
        rows: u16,
        cols: u16,
    },
    RunRepositoryCommand {
        stream_id: StreamId,
        command: RepositoryCommand,
        rows: u16,
        cols: u16,
    },
    CloseTerminal {
        terminal_id: TerminalId,
    },
    /// Start one of the repository's servers in the stream.
    StartPreview {
        stream_id: StreamId,
        server_id: crate::ids::ServerId,
        rows: u16,
        cols: u16,
    },
    /// Stop a server in this stream and tear down resources it owns. Without
    /// a server (as logged before servers), every one the stream runs.
    StopPreview {
        stream_id: StreamId,
        #[serde(default)]
        server_id: Option<crate::ids::ServerId>,
        /// A person's correction to this preview's saved cleanup command.
        #[serde(default)]
        teardown_command: Option<String>,
    },
    /// Stop and start again the servers this stream runs, or one of them, so
    /// a dev server that missed new files (such as new routes) serves them.
    RestartPreview {
        stream_id: StreamId,
        #[serde(default)]
        server_id: Option<crate::ids::ServerId>,
    },
    /// Tap, swipe, type, or press a button in the simulator a stream's server
    /// runs in.
    SimulatorInput {
        stream_id: StreamId,
        server_id: crate::ids::ServerId,
        input: crate::simulator::SimulatorInput,
    },
    /// Write style changes made on the previewed page into a rule of the
    /// stream's CSS. `written` is what the last such edit of it returned.
    EditPageStyles {
        stream_id: StreamId,
        rule: crate::page_styles::StyleRule,
        changes: Vec<crate::page_styles::StyleChange>,
        #[serde(default)]
        written: Option<crate::page_styles::WrittenStyles>,
    },
    /// Start an agent session that works out how to serve the stream's
    /// repository as a web page for the Design tab, and saves it.
    SetUpPreview {
        stream_id: StreamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
    },
    /// Start an agent session that finds the components the stream's
    /// repository already has and describes them in `.mergetray/`, so the
    /// Design canvas can list and show them.
    DetectDesignSystem {
        stream_id: StreamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(as = "Option<Vec<String>>", optional)]
        packages: Vec<String>,
    },
    /// Start an agent session that writes a starter set of components for the
    /// stream's repository, for a repository without any, and describes them in
    /// `.mergetray/` like `DetectDesignSystem`.
    CreateDesignSystem {
        stream_id: StreamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
    },
    /// Make a sketch of the stream's repository and open it in the stream.
    CreateSketch {
        stream_id: StreamId,
        name: String,
    },
    /// Rename a sketch. Its folder keeps the key it was made with.
    RenameSketch {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
        name: String,
    },
    /// Put the repository's sketches in this order; any left out follow.
    ReorderSketches {
        stream_id: StreamId,
        sketch_ids: Vec<crate::ids::SketchId>,
    },
    /// Delete a sketch and its drafts, wherever it's open.
    DeleteSketch {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
    },
    /// Open a sketch in the stream's worktree, saving it back from the
    /// stream that had it open.
    OpenSketch {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
    },
    /// One gesture on a sketch open in the stream: its changes to the drafts,
    /// written all at once or not at all. One step of undo.
    EditDraft {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
        ops: Vec<crate::sketches::DraftOp>,
    },
    /// Give an id to each element in the sketch's drafts that has none, such
    /// as one an agent added, so the canvas can select it. Not a step of undo.
    StampDraftIds {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
    },
    /// Undo (or with `redo`, redo) the sketch's last gesture.
    UndoDraft {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
        #[serde(default)]
        redo: bool,
    },
    /// Turn a drawn frame into a real component in the stream's worktree,
    /// with an instance in its place, and start an agent that writes its
    /// design file.
    ConvertDraft {
        stream_id: StreamId,
        sketch_id: crate::ids::SketchId,
        node: String,
        name: String,
        /// Where under `components/` it goes, such as `ui`.
        folder: String,
        #[serde(default)]
        props: Vec<crate::sketches::DraftProp>,
    },
    /// Start an agent session that adds the design tokens a person approved
    /// to the stream's repository's own theme (Tailwind `@theme` or config,
    /// or CSS variables), light and dark, without changing any usage.
    AddDesignTokens {
        stream_id: StreamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
        tokens: Vec<crate::design_tokens::ApprovedToken>,
    },
    /// Save what preview setup found for the stream's repository: the
    /// command that serves it, or why it can't be served.
    SavePreviewSetup {
        stream_id: StreamId,
        setup: crate::previews::PreviewSetup,
    },
    /// Start a shell in the home folder, outside any stream, with an install or
    /// sign-in command typed in for the person to run.
    OpenSetupTerminal {
        target: crate::setup::SetupTarget,
        rows: u16,
        cols: u16,
    },
    CloseSetupTerminal {
        terminal_id: TerminalId,
    },
    /// Start a session in the stream's worktree (created if needed), with the
    /// stream's brief and `prompt` as the first message. Both agents run
    /// inside MergeTray this way.
    StartSession {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        #[serde(default)]
        execution_policy: crate::sessions::ExecutionPolicy,
        /// The agent; actions logged before Claude Code could start here meant Codex.
        #[serde(default = "crate::sessions::codex_provider")]
        provider: SessionProvider,
        stream_id: StreamId,
        prompt: String,
        /// Existing local files to include with the first message.
        #[serde(default)]
        files: Vec<String>,
        /// A model id from `list_models`; `None` uses the agent's own setting.
        model: Option<String>,
        /// A reasoning effort the model supports; `None` uses its default.
        effort: Option<String>,
        /// Said aloud to Dingus: the core adds the voice note for him and keeps
        /// his spoken line out of the chat. Only a person talking to Dingus sets it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        spoken: bool,
    },
    /// Replace the first-line title of a session a person started by typing
    /// with a generated one. Skipped if the title is no longer `replacing`.
    /// Only MergeTray's own naming takes this action.
    NameSession {
        session_id: SessionId,
        title: String,
        replacing: String,
    },
    /// Send another message to an idle session, resuming it if needed.
    SendFollowUp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        session_id: SessionId,
        text: String,
        #[serde(default)]
        files: Vec<String>,
        /// Switch model from this turn on; `None` keeps the current one.
        model: Option<String>,
        /// Switch effort from this turn on; `None` keeps the current one.
        effort: Option<String>,
        /// Said aloud to Dingus: the core adds the voice note for him and keeps
        /// his spoken line out of the chat. Only a person talking to Dingus sets it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        spoken: bool,
    },
    /// Continue a session after a failed turn.
    RetrySession {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        session_id: SessionId,
        model: Option<String>,
        effort: Option<String>,
    },
    /// Generate an optional next message without changing the conversation.
    SuggestSessionFollowUp {
        session_id: SessionId,
        turn_id: String,
    },
    /// Cancel the pending automatic resume after a quota reset.
    CancelRefillResume {
        session_id: SessionId,
    },
    /// Retry a quota-stopped turn after its provider reset. Runner only.
    ResumeAfterRefill {
        session_id: SessionId,
    },
    /// Wake an agent's own session once, when something it names changes after
    /// `after` (by default, from now on). Replaces the watch it had.
    WatchEvents {
        session_id: SessionId,
        filter: crate::sessions::EventWatchFilter,
        #[ts(type = "number | null")]
        after: Option<i64>,
    },
    /// Stop waiting for what a session is watching.
    CancelEventWatch {
        session_id: SessionId,
    },
    /// Queue the message that wakes a session, or end a watch that can't
    /// fire. Runner only.
    FireEventWatch {
        session_id: SessionId,
    },
    /// Add a message to the current agent turn while it is working.
    SteerSession {
        session_id: SessionId,
        text: String,
        #[serde(default)]
        files: Vec<String>,
        /// Said aloud to Dingus: the core adds the voice note for him and keeps
        /// his spoken line out of the chat. Only a person talking to Dingus sets it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        spoken: bool,
    },
    /// Queue a message to run as the next follow-up turn once the current turn finishes.
    QueueSessionMessage {
        session_id: SessionId,
        text: String,
        #[serde(default)]
        files: Vec<String>,
    },
    /// Remove a queued message before it runs.
    CancelQueuedMessage {
        session_id: SessionId,
        message_id: String,
    },
    /// Send a queued message once the session isn't busy. The runner sends the
    /// next one (no `message_id`) and tries it once; after a failed send, a
    /// person names the held message to send it again.
    SendQueuedMessage {
        session_id: SessionId,
        message_id: Option<String>,
    },
    InterruptSession {
        session_id: SessionId,
    },
    /// Answer an agent's request to run a command, change files, or get permissions.
    ResolveApproval {
        approval_id: ApprovalId,
        decision: ApprovalDecision,
    },
    /// Answer an agent's questions during a turn (Codex, or Claude Code's `AskUserQuestion`).
    AnswerSessionQuestion {
        approval_id: ApprovalId,
        answers: BTreeMap<String, Vec<String>>,
    },
    /// Start a session with `provider` that does a recurring job (an agent
    /// task) in the stream, with the task's standing instructions as the
    /// first message. `rows` and `cols` are unused now that every agent
    /// starts inside MergeTray; they stay so existing callers still read.
    StartAgentTask {
        stream_id: StreamId,
        task: AgentTask,
        provider: SessionProvider,
        rows: u16,
        cols: u16,
    },
    /// Review committed and uncommitted local work before opening a pull request.
    StartLocalReview {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        effort: Option<String>,
        stream_id: StreamId,
        provider: SessionProvider,
    },
    /// Have an agent help plan from the stream's intent, without building.
    StartPlanning {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        stream_id: StreamId,
        provider: SessionProvider,
        model: Option<String>,
        effort: Option<String>,
        /// The person's own message, from the new-session composer. Empty
        /// plans from the stream's intent alone.
        #[serde(default)]
        prompt: String,
        /// Existing local files to include with the person's message.
        #[serde(default)]
        files: Vec<String>,
    },
    /// An agent in the stream says it's about to change code: ends Planning
    /// and moves an attached workflow from Planning to Build. Agents only.
    StartBuilding {
        stream_id: StreamId,
    },
    /// Build from the stream's intent, leaving the changes for review. Ends
    /// Planning once the agent starts.
    StartStreamWork {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        stream_id: StreamId,
        provider: SessionProvider,
        rows: u16,
        cols: u16,
        /// A model id; None uses the provider's configured default.
        model: Option<String>,
        /// A reasoning effort; None uses the provider's default.
        effort: Option<String>,
    },
    /// Build an Issue's plan: create a Delivery sub-stream titled "BUILD: "
    /// and the Issue's title, with its repository and plan, and start
    /// building there. The Issue keeps planning.
    StartDelivery {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        /// The Issue.
        stream_id: StreamId,
        provider: SessionProvider,
        /// A model id; None uses the provider's configured default.
        model: Option<String>,
        /// A reasoning effort; None uses the provider's default.
        effort: Option<String>,
    },
    /// Start work on the stream's origin issue, leaving the changes for review.
    StartIssueWork {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        effort: Option<String>,
        stream_id: StreamId,
        provider: SessionProvider,
        rows: u16,
        cols: u16,
    },
    /// Start a session to respond to a comment on a linked GitHub issue.
    RespondToIssueComment {
        stream_id: StreamId,
        link_id: LinkId,
        comment_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
    },
    /// Change read marks for exactly the captured output and PR-update sources.
    SetSourcesRead {
        stream_id: StreamId,
        sources: Vec<crate::reading::ReadSource>,
        read: bool,
    },
    /// Legacy latest-turn review cursor, retained for existing workflows.
    MarkSessionReviewed {
        session_id: SessionId,
    },
    /// "Nothing more to do in this session." The stream stays open.
    EndSession {
        session_id: SessionId,
    },
    /// Attach a pull request to the stream: by number, or (`None`) the one
    /// opened from the stream's branch.
    AttachPullRequest {
        stream_id: StreamId,
        number: Option<u32>,
    },
    /// Manually link a pull request, moving it from another stream if needed.
    LinkPullRequest {
        stream_id: StreamId,
        number: u32,
    },
    /// Prepare the stream's branch to open a pull request: run an agent in the
    /// worktree to follow repository instructions, run checks, and draft the
    /// pull request title and description.
    PreparePullRequest {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        effort: Option<String>,
        stream_id: StreamId,
    },
    /// Push the stream's branch, create a pull request, and attach it. With
    /// `commit_remaining`, uncommitted files are committed first, with the
    /// title as the message.
    CreatePullRequest {
        stream_id: StreamId,
        title: String,
        body: String,
        draft: bool,
        #[serde(default)]
        commit_remaining: bool,
    },
    /// Give a pull request in a repository's repository a stream: the stream
    /// whose branch it was opened from, or else a new top-level one (origin
    /// `pull_request_sync`).
    TrackPullRequest {
        repository_id: RepositoryId,
        number: u32,
    },
    /// Fetch a pull request's latest facts and record what changed.
    RefreshPullRequest {
        pull_request_id: PullRequestId,
    },
    /// Update a reviewed pull request's worktree and continue its review session.
    ReReviewPullRequest {
        session_id: SessionId,
    },
    /// Post a comment on the stream's open pull request.
    CommentOnPullRequest {
        stream_id: StreamId,
        body: String,
    },
    /// Ask people to review the stream's pull request on GitHub.
    RequestReview {
        stream_id: StreamId,
        number: u32,
        reviewers: Vec<String>,
    },
    /// Replace the stream's pull request title and description on GitHub.
    /// `from_title` and `from_body` are what GitHub had when editing began;
    /// the edit is refused if GitHub has changed since, so nobody's edit is
    /// silently overwritten.
    EditPullRequest {
        stream_id: StreamId,
        number: u32,
        title: String,
        body: String,
        from_title: String,
        from_body: String,
    },
    /// Tick or untick a task box (`- [ ]`) in the stream's pull request
    /// description, or in one of its comments, reviews, or review comments
    /// (`comment_id`, GitHub's node id), on GitHub, as ticking it there does.
    /// `index` counts the boxes in `from_body`, the text the person saw; it's
    /// refused if that box has changed on GitHub since.
    SetPullRequestTask {
        stream_id: StreamId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        comment_id: Option<String>,
        index: u32,
        checked: bool,
        from_body: String,
    },
    /// Take the stream's draft pull request out of draft, so reviewers are asked.
    MarkPullRequestReady {
        stream_id: StreamId,
    },
    /// Close the stream's pull request without merging it.
    ClosePullRequest {
        stream_id: StreamId,
    },
    ReopenPullRequest {
        stream_id: StreamId,
    },
    /// Push the stream's branch to its open pull request. Fast-forward only.
    PushPullRequest {
        stream_id: StreamId,
    },
    /// Bring the stream's open pull request up to date with its worktree:
    /// commit every uncommitted file with this message, then push. With
    /// nothing uncommitted, it only pushes. Once the push succeeds, it posts
    /// what's pending on the GitHub threads the person saw listed
    /// (`reply_comment_ids`); a failure there doesn't undo the push.
    UpdatePullRequest {
        stream_id: StreamId,
        title: String,
        body: String,
        #[serde(default)]
        reply_comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    /// Merge the stream's pull request on GitHub. Without a method, it uses
    /// the repository's preferred one; a method given becomes the preference.
    /// It's refused while the worktree has work the pull request doesn't,
    /// unless `leave_local_work` says to merge without it. With `when_ready`,
    /// a pull request still waiting on checks gets GitHub's auto-merge
    /// instead, and one that's ready merges now.
    MergePullRequest {
        stream_id: StreamId,
        #[serde(default)]
        method: Option<crate::pulls::MergeMethod>,
        #[serde(default)]
        leave_local_work: bool,
        #[serde(default)]
        when_ready: bool,
    },
    /// Resolve every open review thread on the stream's pull request on
    /// GitHub, without changing the code.
    DismissReviewThreads {
        stream_id: StreamId,
    },
    /// Post the agent's finished review of the pull request's head to GitHub
    /// as a real review, with its open comments inline. Threads it posted
    /// before and has since verified as fixed are resolved.
    PostAgentReview {
        stream_id: StreamId,
    },
    /// Resolve these review threads on the stream's pull request on GitHub,
    /// and leave the others open.
    ResolveReviewThreads {
        stream_id: StreamId,
        thread_ids: Vec<String>,
    },
    /// Start or continue a coding session on these review threads, and only
    /// these: the ones a person kept.
    AddressPullRequestComments {
        stream_id: StreamId,
        thread_ids: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        provider: Option<SessionProvider>,
    },
    /// Remove a worktree no stream uses, from MergeTray's worktrees folder,
    /// when it has no uncommitted changes (or discarding them when `force` is
    /// set). Its branch stays.
    RemoveWorktree {
        repository_id: RepositoryId,
        path: String,
        #[serde(default)]
        force: bool,
    },
    /// Forget git's records of a repository's worktrees whose folders are gone.
    PruneWorktrees {
        repository_id: RepositoryId,
    },
    /// Clean up every finished, orphaned, or missing worktree that is safe to
    /// remove. When `force` is set, also closes running terminals and discards
    /// uncommitted changes on finished and orphaned worktrees.
    CleanUpWorktrees {
        #[serde(default)]
        force: bool,
    },
    /// Add a trigger with its first source, in one step.
    CreateTrigger {
        definition: TriggerDefinition,
        source: TriggerSourceInput,
    },
    /// Change a trigger's name, match rule, or bindings.
    EditTrigger {
        trigger_id: TriggerId,
        definition: TriggerDefinition,
    },
    /// Remove a trigger no automation uses, with its sources. Its
    /// deliveries stay recorded.
    DeleteTrigger {
        trigger_id: TriggerId,
    },
    /// Verify, deduplicate, and record a delivery to a trigger through one
    /// of its sources: by the External actor for that source (proven by its
    /// secret), or the Source actor when MergeTray polled it.
    ReceiveExternalEvent {
        trigger_id: TriggerId,
        source_id: TriggerSourceId,
        /// Header names in lowercase.
        headers: BTreeMap<String, String>,
        body: String,
        /// A polled item's identity. Other sources name it themselves.
        #[serde(default)]
        external_id: Option<String>,
    },
    /// Add a source to a trigger (`source_id` is `None`), enabled, or
    /// change one. A polled source starts from now unless
    /// `include_existing`; an edit restarts it only when what it watches
    /// changes.
    SaveTriggerSource {
        trigger_id: TriggerId,
        source_id: Option<TriggerSourceId>,
        source: TriggerSourceInput,
    },
    /// Resume a paused source; a polled one starts from now.
    EnableTriggerSource {
        source_id: TriggerSourceId,
    },
    PauseTriggerSource {
        source_id: TriggerSourceId,
    },
    /// Remove a source. Its deliveries stay recorded.
    DeleteTriggerSource {
        source_id: TriggerSourceId,
    },
    /// A new draft workflow: a trigger and an end, for a person to draw between.
    CreateWorkflow {
        repository_id: Option<RepositoryId>,
        time_zone: String,
    },
    /// A new draft that streams can use once it is turned on.
    CreateAttachedWorkflow,
    /// A draft copy of a workflow you attach to a stream.
    CopyWorkflow {
        workflow_id: WorkflowId,
    },
    /// Import a portable workflow YAML document as a new draft workflow.
    ImportWorkflow {
        yaml: String,
    },
    /// Save a new revision of a workflow, named by the definition's id. A
    /// draft or paused one may be incomplete; an enabled one must stay runnable.
    /// The expected revision prevents an old editor from overwriting a newer save.
    EditWorkflow {
        expected_revision: u32,
        definition: WorkflowDefinition,
    },
    /// Enable a workflow that could run, or resume a paused one.
    EnableWorkflow {
        workflow_id: WorkflowId,
    },
    PauseWorkflow {
        workflow_id: WorkflowId,
    },
    /// Stop for good, keeping the definition.
    ArchiveWorkflow {
        workflow_id: WorkflowId,
    },
    /// Queue a valid enabled or draft workflow through the runner.
    RunWorkflowNow {
        workflow_id: WorkflowId,
        request_id: String,
    },
    /// An addressing agent reports progress, with an explanation on completion.
    UpdateReviewComment {
        comment_id: crate::ids::ReviewCommentId,
        status: crate::review_comments::CommentProgress,
        reply: Option<String>,
    },
    /// A person starts a workflow while its readiness rule holds in this stream.
    StartWorkflowInStream {
        stream_id: StreamId,
        workflow_id: WorkflowId,
        #[serde(default = "crate::sessions::codex_provider")]
        provider: SessionProvider,
        /// Omitted or empty means all currently open local comments.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        comment_ids: Option<Vec<crate::ids::ReviewCommentId>>,
    },
    /// Retry the admitted graph and tasks in the same stream.
    RetryWorkflowRun {
        run_id: crate::ids::WorkflowRunId,
        request_id: String,
    },
    /// Admit a workflow occurrence. Automation actor only.
    AdmitWorkflowRun {
        workflow_id: WorkflowId,
    },
    /// Dismiss a finished run's result after review.
    ReviewWorkflowRun {
        run_id: crate::ids::WorkflowRunId,
    },
    /// Answer this exact visit to a human review step.
    AnswerWorkflowReview {
        run_id: crate::ids::WorkflowRunId,
        step_index: u32,
        choice_id: String,
    },
    /// End bounded work after its overall duration. Automation actor only.
    ExpireWorkflow {
        workflow_id: WorkflowId,
    },
    /// Delete a note from future workflow memory.
    DeleteWorkflowMemory {
        run_id: crate::ids::WorkflowRunId,
    },
    /// An agent task leaves a note for later runs of this workflow.
    SaveWorkflowMemory {
        session_id: SessionId,
        did: String,
        takeaway: String,
        learned: String,
        next_step: Option<String>,
    },
    CancelWorkflowRun {
        run_id: crate::ids::WorkflowRunId,
    },
    /// Stop a workflow past its two-hour deadline. Automation actor only.
    ExpireWorkflowRun {
        run_id: crate::ids::WorkflowRunId,
    },
    AdvanceWorkflowRun {
        run_id: crate::ids::WorkflowRunId,
    },
    /// Turn on this exact version of an attached workflow. A person only.
    ApproveWorkflow {
        workflow_id: WorkflowId,
        revision: u32,
    },
    /// Attach a workflow to a stream, or switch the stream to it. A person only.
    AttachWorkflow {
        stream_id: StreamId,
        workflow_id: WorkflowId,
    },
    /// Choose the workflow new streams in a repository get. A person only.
    SetRepositoryWorkflow {
        repository_id: RepositoryId,
        workflow_id: WorkflowId,
        #[serde(default)]
        kind: crate::workflows::RepositoryWorkflowKind,
    },
    /// Choose what happens next at this exact visit to a step. A person only.
    ContinueStreamRun {
        run_id: crate::ids::StreamRunId,
        visit: u32,
        choice: crate::workflows::attached::StreamRunChoice,
    },
    /// Stop the current step, and start nothing until a person continues.
    StopStreamRun {
        run_id: crate::ids::StreamRunId,
    },
    /// Follow the stream's tracked stage, or start its next step. Automation only.
    AdvanceStreamRun {
        run_id: crate::ids::StreamRunId,
    },
    /// Create a shared node, or change it everywhere it's used.
    SaveSharedNode {
        node_id: Option<crate::ids::SharedNodeId>,
        expected_revision: Option<u32>,
        settings: crate::workflows::SharedNodeSettings,
    },
    /// Archive an unused shared node permanently.
    ArchiveSharedNode {
        node_id: crate::ids::SharedNodeId,
    },
}

/// A source input as the action log records it: the secret redacted.
fn redacted_source(source: &TriggerSourceInput) -> serde_json::Value {
    serde_json::json!({
        "definition": source.definition,
        "secret": source.secret.as_ref().filter(|secret| !secret.trim().is_empty()).map(|_| "[redacted]"),
        "includeExisting": source.include_existing,
    })
}

impl Action {
    /// The arguments as the action log records them. Secrets, answers, and
    /// delivery contents stay out; a delivery's event keeps its body.
    #[expect(
        clippy::too_many_lines,
        reason = "List every action explicitly so new variants must choose how their arguments are logged."
    )]
    pub fn logged_arguments(&self) -> Result<String, serde_json::Error> {
        Ok(match self {
            Self::AnswerSessionQuestion { approval_id, .. } => serde_json::json!({
                "type": "answer_session_question", "approvalId": approval_id, "answers": "[redacted]"
            })
            .to_string(),
            Self::CreateTrigger { definition, source } => serde_json::json!({
                "type": "create_trigger",
                "definition": definition,
                "source": redacted_source(source),
            })
            .to_string(),
            Self::SaveTriggerSource {
                trigger_id,
                source_id,
                source,
            } => serde_json::json!({
                "type": "save_trigger_source",
                "triggerId": trigger_id,
                "sourceId": source_id,
                "source": redacted_source(source),
            })
            .to_string(),
            Self::ReceiveExternalEvent {
                trigger_id,
                source_id,
                headers,
                body,
                external_id,
            } => serde_json::json!({
                "type": "receive_external_event",
                "triggerId": trigger_id,
                "sourceId": source_id,
                "headers": headers.keys().collect::<Vec<_>>(),
                "bodyBytes": body.len(),
                "externalId": external_id,
            })
            .to_string(),
            Self::SaveRemoteHost {
                device_id,
                name,
                address,
                tailscale_node_id,
                token,
            } => serde_json::json!({
                "type": "save_remote_host",
                "deviceId": device_id,
                "name": name,
                "address": address,
                "tailscaleNodeId": tailscale_node_id,
                "token": token.as_ref().filter(|token| !token.trim().is_empty()).map(|_| "[redacted]"),
            })
            .to_string(),
            Self::SetOpenAiKey { .. } => serde_json::json!({
                "type": "set_open_ai_key",
                "key": "[redacted]",
            })
            .to_string(),
            // A skin's module and picture stay out of the action log; their sizes are enough.
            Self::SaveDingusSkin {
                skin_id,
                name,
                description,
                source,
                picture,
            } => serde_json::json!({
                "type": "save_dingus_skin",
                "skinId": skin_id,
                "name": name,
                "description": description,
                "sourceBytes": source.len(),
                "pictureBytes": picture.len(),
            })
            .to_string(),
            Self::ImportDingusSkin { contents } => serde_json::json!({
                "type": "import_dingus_skin",
                "contentsBytes": contents.len(),
            })
            .to_string(),
            // Typed text can be a password, so the log keeps only its length.
            Self::SimulatorInput {
                stream_id,
                server_id,
                input: crate::simulator::SimulatorInput::Type { text },
            } => serde_json::json!({
                "type": "simulator_input",
                "streamId": stream_id,
                "serverId": server_id,
                "input": {"kind": "type", "text": format!("[{} characters]", text.chars().count())},
            })
            .to_string(),
            // Uploaded file payloads stay out of the SQLite action log.
            Self::UploadContextImage {
                stream_id,
                file_name,
                data_base64,
            } => serde_json::json!({
                "type": "upload_context_image",
                "streamId": stream_id,
                "fileName": file_name,
                "dataBase64Bytes": data_base64.len(),
            })
            .to_string(),
            Self::UploadStreamFile {
                stream_id,
                file_name,
                data_base64,
            } => serde_json::json!({
                "type": "upload_stream_file",
                "streamId": stream_id,
                "fileName": file_name,
                "dataBase64Bytes": data_base64.len(),
            })
            .to_string(),
            Self::SimulatorInput { .. }
            | Self::SaveTaskDefinition { .. }
            | Self::DeleteTaskDefinition { .. }
            | Self::SetTaskMapping { .. }
            | Self::ClearOpenAiKey
            | Self::CheckForUpdates
            | Self::UpdateAndRestart { .. }
            | Self::SetSettings { .. }
            | Self::SetAgentPreference { .. }
            | Self::RenameDevice { .. }
            | Self::SetDingusPersona { .. }
            | Self::ResetDingusPersona
            | Self::RenameDingusSkin { .. }
            | Self::DescribeDingusSkin { .. }
            | Self::DeleteDingusSkin { .. }
            | Self::UseDingusSkin { .. }
            | Self::SetRemoteAccessConfig { .. }
            | Self::CreatePairingCode
            | Self::CancelPairingCode
            | Self::RevokePairedDevice { .. }
            | Self::RemoveRemoteHost { .. }
            | Self::RegisterRepository { .. }
            | Self::RemoveRepository { .. }
            | Self::SetRepositoryCommands { .. }
            | Self::SetRepositoryServers { .. }
            | Self::RediscoverPreviewServers { .. }
            | Self::SetRepositoryAgentConfigTrust { .. }
            | Self::SetRepositoryPostAgentReviewsToGithub { .. }
            | Self::SetRepositoryExcludedFiles { .. }
            | Self::CreateStream { .. }
            | Self::EnsureOracleStream
            | Self::EditStream { .. }
            | Self::AddContextImage { .. }
            | Self::NameStream { .. }
            | Self::MoveStream { .. }
            | Self::SetParent { .. }
            | Self::SetStreamWorkflow { .. }
            | Self::SetInvolvement { .. }
            | Self::SetAttention { .. }
            | Self::CommitChanges { .. }
            | Self::MergeIntoBase { .. }
            | Self::CommitAndMergeIntoBase { .. }
            | Self::AddReviewComment { .. }
            | Self::AddReviewFinding { .. }
            | Self::ReportReviewCoverage { .. }
            | Self::ReplyToReviewComment { .. }
            | Self::EditReviewComment { .. }
            | Self::ClearReviewComments { .. }
            | Self::SyncReviewCommentsToGithub { .. }
            | Self::DeleteReviewComment { .. }
            | Self::SetReviewCommentStatus { .. }
            | Self::StageFiles { .. }
            | Self::UnstageFiles { .. }
            | Self::EditContext { .. }
            | Self::AgentEditContext { .. }
            | Self::AcceptContextEdits { .. }
            | Self::UndoContextEdits { .. }
            | Self::RestoreContextVersion { .. }
            | Self::AddContextComment { .. }
            | Self::EditContextComment { .. }
            | Self::CheckContextCommentTasks { .. }
            | Self::DeleteContextComment { .. }
            | Self::ReactToContextComment { .. }
            | Self::ResolveContextThread { .. }
            | Self::DiscardStream { .. }
            | Self::SetNote { .. }
            | Self::SetWorkType { .. }
            | Self::SetStreamKind { .. }
            | Self::SetStreamPinned { .. }
            | Self::LinkSource { .. }
            | Self::UnlinkSource { .. }
            | Self::RefreshSource { .. }
            | Self::SetCommentState { .. }
            | Self::SetPullRequestCommentState { .. }
            | Self::EnsureEnvironment { .. }
            | Self::PullLatest { .. }
            | Self::UseLocalCheckout { .. }
            | Self::RetireEnvironment { .. }
            | Self::ReleaseEnvironment { .. }
            | Self::RecreateEnvironment { .. }
            | Self::OpenTerminal { .. }
            | Self::RunRepositoryCommand { .. }
            | Self::CloseTerminal { .. }
            | Self::StartPreview { .. }
            | Self::StopPreview { .. }
            | Self::RestartPreview { .. }
            | Self::EditPageStyles { .. }
            | Self::SetUpPreview { .. }
            | Self::DetectDesignSystem { .. }
            | Self::CreateDesignSystem { .. }
            | Self::CreateSketch { .. }
            | Self::RenameSketch { .. }
            | Self::ReorderSketches { .. }
            | Self::DeleteSketch { .. }
            | Self::OpenSketch { .. }
            | Self::EditDraft { .. }
            | Self::UndoDraft { .. }
            | Self::StampDraftIds { .. }
            | Self::ConvertDraft { .. }
            | Self::AddDesignTokens { .. }
            | Self::SavePreviewSetup { .. }
            | Self::OpenSetupTerminal { .. }
            | Self::CloseSetupTerminal { .. }
            | Self::StartSession { .. }
            | Self::NameSession { .. }
            | Self::SendFollowUp { .. }
            | Self::RetrySession { .. }
            | Self::SuggestSessionFollowUp { .. }
            | Self::CancelRefillResume { .. }
            | Self::ResumeAfterRefill { .. }
            | Self::WatchEvents { .. }
            | Self::CancelEventWatch { .. }
            | Self::FireEventWatch { .. }
            | Self::SteerSession { .. }
            | Self::QueueSessionMessage { .. }
            | Self::CancelQueuedMessage { .. }
            | Self::SendQueuedMessage { .. }
            | Self::InterruptSession { .. }
            | Self::ResolveApproval { .. }
            | Self::StartAgentTask { .. }
            | Self::StartLocalReview { .. }
            | Self::StartPlanning { .. }
            | Self::StartBuilding { .. }
            | Self::StartStreamWork { .. }
            | Self::StartDelivery { .. }
            | Self::StartIssueWork { .. }
            | Self::RespondToIssueComment { .. }
            | Self::SetSourcesRead { .. }
            | Self::MarkSessionReviewed { .. }
            | Self::EndSession { .. }
            | Self::AttachPullRequest { .. }
            | Self::LinkPullRequest { .. }
            | Self::PreparePullRequest { .. }
            | Self::CreatePullRequest { .. }
            | Self::TrackPullRequest { .. }
            | Self::RefreshPullRequest { .. }
            | Self::ReReviewPullRequest { .. }
            | Self::CommentOnPullRequest { .. }
            | Self::RequestReview { .. }
            | Self::EditPullRequest { .. }
            | Self::SetPullRequestTask { .. }
            | Self::MarkPullRequestReady { .. }
            | Self::ClosePullRequest { .. }
            | Self::ReopenPullRequest { .. }
            | Self::PushPullRequest { .. }
            | Self::UpdatePullRequest { .. }
            | Self::MergePullRequest { .. }
            | Self::DismissReviewThreads { .. }
            | Self::PostAgentReview { .. }
            | Self::ResolveReviewThreads { .. }
            | Self::AddressPullRequestComments { .. }
            | Self::RemoveWorktree { .. }
            | Self::PruneWorktrees { .. }
            | Self::CleanUpWorktrees { .. }
            | Self::EditTrigger { .. }
            | Self::DeleteTrigger { .. }
            | Self::EnableTriggerSource { .. }
            | Self::PauseTriggerSource { .. }
            | Self::DeleteTriggerSource { .. }
            | Self::CreateWorkflow { .. }
            | Self::CreateAttachedWorkflow
            | Self::CopyWorkflow { .. }
            | Self::ImportWorkflow { .. }
            | Self::EditWorkflow { .. }
            | Self::EnableWorkflow { .. }
            | Self::PauseWorkflow { .. }
            | Self::ArchiveWorkflow { .. }
            | Self::RunWorkflowNow { .. }
            | Self::UpdateReviewComment { .. }
            | Self::StartWorkflowInStream { .. }
            | Self::RetryWorkflowRun { .. }
            | Self::AdmitWorkflowRun { .. }
            | Self::ReviewWorkflowRun { .. }
            | Self::AnswerWorkflowReview { .. }
            | Self::ExpireWorkflow { .. }
            | Self::DeleteWorkflowMemory { .. }
            | Self::SaveWorkflowMemory { .. }
            | Self::CancelWorkflowRun { .. }
            | Self::ExpireWorkflowRun { .. }
            | Self::AdvanceWorkflowRun { .. }
            | Self::ApproveWorkflow { .. }
            | Self::AttachWorkflow { .. }
            | Self::SetRepositoryWorkflow { .. }
            | Self::ContinueStreamRun { .. }
            | Self::StopStreamRun { .. }
            | Self::AdvanceStreamRun { .. }
            | Self::SaveSharedNode { .. }
            | Self::ArchiveSharedNode { .. } => serde_json::to_string(self)?,
        })
    }

    pub fn kind(&self) -> &'static str {
        self.into()
    }
}

/// The result of a successful action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ActionOutcome {
    ReviewHistoryChanged {
        stream: Stream,
    },
    ReviewCommentsChanged {
        stream: Stream,
        comment_id: crate::ids::ReviewCommentId,
    },
    SourcesReadChanged {
        stream: Stream,
        updated: u32,
    },
    UpdateStatusChanged {
        status: crate::updates::UpdateStatus,
    },
    TaskDefinitionSaved {
        definition: crate::tasks::TaskDefinition,
    },
    TaskMappingSaved {
        mapping: crate::tasks::TaskMapping,
    },
    SettingsSaved {
        settings: Settings,
    },
    DeviceRenamed {
        device: crate::device::DeviceIdentity,
    },
    /// The OpenAI key was saved or forgotten. Only whether one is saved.
    VoiceKeyChanged {
        status: crate::voice::VoiceStatus,
    },
    DingusPersonaSaved {
        persona: crate::sessions::DingusPersona,
    },
    DingusSkinSaved {
        skin: crate::dingus_skins::DingusSkin,
    },
    DingusSkinDeleted {
        skin_id: crate::ids::DingusSkinId,
    },
    /// The skin Dingus wears now; none means the wizard.
    DingusSkinChosen {
        skin_id: Option<crate::ids::DingusSkinId>,
    },
    RemoteAccessConfigSaved {
        config: crate::remote_access::RemoteAccessConfig,
    },
    PairingCodeCreated {
        code: String,
        created_at: Timestamp,
        expires_at: Timestamp,
    },
    PairingCodeCancelled,
    PairedDeviceRevoked {
        device: crate::remote_access::PairedDevice,
    },
    RemoteHostSaved {
        host: crate::remote_access::RemoteHost,
    },
    RemoteHostRemoved {
        device_id: DeviceId,
    },
    RepositoryRegistered {
        repository: Repository,
    },
    RepositoryRemoved {
        repository: Repository,
        archived_streams_removed: u32,
        /// Worktree folders deleted from MergeTray's folder.
        worktrees_removed: u32,
    },
    RepositoryCommandsSaved {
        repository: Repository,
    },
    RepositoryAgentConfigTrustSaved {
        repository: Repository,
    },
    RepositoryPostAgentReviewsToGithubSaved {
        repository: Repository,
    },
    RepositoryExcludedFilesSaved {
        repository: Repository,
    },
    StreamCreated {
        stream: Stream,
    },
    OracleStreamReady {
        stream: Stream,
        /// False when the singleton Oracle stream already existed.
        created: bool,
    },
    StreamEdited {
        stream: Stream,
    },
    /// Where the copy is kept: an absolute path the context links to.
    ContextImageAdded {
        stream: Stream,
        path: String,
    },
    /// Where an uploaded stream attachment is kept on this machine.
    StreamFileUploaded {
        stream: Stream,
        path: String,
    },
    StreamMoved {
        stream: Stream,
    },
    /// Streams given a new parent, in the order asked.
    ParentSet {
        streams: Vec<Stream>,
    },
    StreamWorkflowSet {
        stream: Stream,
    },
    /// `started` is false when the stream had already left Planning.
    BuildingStarted {
        stream: Stream,
        started: bool,
    },
    InvolvementSet {
        stream: Stream,
        involvement: Option<crate::status::Involvement>,
    },
    AttentionSet {
        stream: Stream,
    },
    NoteSet {
        stream: Stream,
    },
    WorkTypeSet {
        stream: Stream,
    },
    StreamKindSet {
        stream: Stream,
    },
    StreamPinnedSet {
        stream: Stream,
    },
    /// The context doc's text or its waiting proposals changed.
    ContextChanged {
        stream: Stream,
        revision: u32,
    },
    AgentContextEdited {
        stream: Stream,
        proposal: Box<crate::context::ContextProposal>,
        revision: u32,
    },
    /// A context comment, its thread or its reactions changed. `comment_id`
    /// is the comment written or changed, or the thread resolved.
    ContextCommentsChanged {
        stream: Stream,
        comment_id: crate::ids::ContextCommentId,
    },
    /// The repository's sketches, after one was made, renamed, reordered,
    /// deleted or opened. `sketch_id` is the one made, renamed or opened.
    SketchesChanged {
        stream_id: StreamId,
        sketches: Vec<crate::sketches::Sketch>,
        sketch_id: Option<crate::ids::SketchId>,
    },
    /// A sketch's board after a gesture (or its undo). `created` names the
    /// layers the gesture's creating ops made, in order.
    DraftEdited {
        stream_id: StreamId,
        board: Box<crate::sketches::SketchBoard>,
        created: Vec<String>,
    },
    ChangesCommitted {
        stream: Stream,
        sha: String,
    },
    /// The stream's branch is in the main branch now, at `sha`.
    MergedIntoBase {
        stream: Stream,
        into: String,
        sha: String,
        fast_forward: bool,
    },
    PageStylesEdited {
        stream_id: StreamId,
        edit: crate::page_styles::StyleEdit,
    },
    SimulatorInputSent {
        stream_id: StreamId,
    },
    StagingChanged {
        stream_id: StreamId,
    },
    StreamDiscarded {
        stream_id: StreamId,
    },
    SourceLinked {
        stream: Stream,
        link: Box<StreamLink>,
    },
    SourceUnlinked {
        stream: Stream,
        link: Box<StreamLink>,
    },
    SourceRefreshed {
        stream: Stream,
        link: Box<StreamLink>,
    },
    CommentStateSet {
        stream: Stream,
        state: crate::domain::CommentState,
    },
    PullRequestCommentStateSet {
        stream: Stream,
        number: u32,
        comment_id: String,
        dismissed: bool,
    },
    EnvironmentReady {
        stream: Stream,
        environment: Box<Environment>,
        /// False when the environment already existed and nothing was done.
        created: bool,
    },
    EnvironmentRetired {
        stream: Stream,
        environment: Box<Environment>,
    },
    EnvironmentPulled {
        stream: Stream,
    },
    TerminalOpened {
        stream: Stream,
        terminal: Box<TerminalSession>,
        environment_created: bool,
    },
    TerminalClosed {
        stream: Stream,
        terminal: Box<TerminalSession>,
    },
    PreviewStopped {
        stream: Stream,
    },
    /// The setup terminal is running with `command` typed in.
    SetupTerminalOpened {
        terminal_id: TerminalId,
        target: crate::setup::SetupTarget,
        command: String,
    },
    SetupTerminalClosed {
        terminal_id: TerminalId,
    },
    SessionStarted {
        stream: Stream,
        session: Box<Session>,
        environment_created: bool,
    },
    SessionUpdated {
        stream: Stream,
        session: Box<Session>,
    },
    SessionMessageQueued {
        stream: Stream,
        session: Box<Session>,
        message_id: String,
    },
    SessionSuggestion {
        session_id: SessionId,
        turn_id: String,
        text: Option<String>,
    },
    PullRequestRecorded {
        stream: Stream,
        pull_request: Box<PullRequest>,
        /// What changed since the previous snapshot; empty when newly attached.
        changes: Vec<PullRequestChange>,
    },
    /// Its commits are pushed. `replies_error` says why the review replies
    /// that go with them weren't all posted.
    PullRequestUpdated {
        stream: Stream,
        pull_request: Box<PullRequest>,
        replies_error: Option<Box<crate::error::ApiError>>,
    },
    WorktreeRemoved {
        repository: Repository,
        path: String,
    },
    WorktreesPruned {
        repository: Repository,
        /// How many records git forgot.
        pruned: u32,
    },
    WorktreesCleanedUp {
        cleaned: u32,
    },
    TriggerSaved {
        trigger: Box<Trigger>,
    },
    TriggerDeleted {
        trigger: Box<Trigger>,
    },
    TriggerSourceSaved {
        source: Box<TriggerSource>,
    },
    TriggerSourceDeleted {
        source: Box<TriggerSource>,
    },
    WorkflowRunUpdated {
        run: Box<crate::workflows::WorkflowRun>,
    },
    RepositoryWorkflowSet {
        repository: Repository,
    },
    StreamRunUpdated {
        run: Box<crate::workflows::attached::StreamRun>,
    },
    SharedNodeSaved {
        node: Box<crate::workflows::SharedNode>,
        updated_workflows: Vec<Workflow>,
    },
    SharedNodeArchived {
        node: Box<crate::workflows::SharedNode>,
    },
    TaskDefinitionDeleted {
        definition_id: crate::ids::TaskDefinitionId,
    },
    WorkflowSaved {
        workflow: Box<Workflow>,
    },
    /// What a delivery did. `event_id` is the recorded event, or for a
    /// duplicate, the earlier one.
    ExternalEventReceived {
        trigger_id: TriggerId,
        status: DeliveryStatus,
        external_id: Option<String>,
        event_id: Option<EventId>,
        detail: Option<String>,
    },
}

impl ActionOutcome {
    fn scope(&self) -> (Option<&Stream>, Option<RepositoryId>) {
        match self {
            Self::ReviewHistoryChanged { stream }
            | Self::ReviewCommentsChanged { stream, .. }
            | Self::SourcesReadChanged { stream, .. }
            | Self::StreamCreated { stream }
            | Self::OracleStreamReady { stream, .. }
            | Self::StreamEdited { stream }
            | Self::ContextImageAdded { stream, .. }
            | Self::StreamFileUploaded { stream, .. }
            | Self::StreamMoved { stream }
            | Self::StreamWorkflowSet { stream }
            | Self::BuildingStarted { stream, .. }
            | Self::InvolvementSet { stream, .. }
            | Self::AttentionSet { stream }
            | Self::ChangesCommitted { stream, .. }
            | Self::MergedIntoBase { stream, .. }
            | Self::NoteSet { stream }
            | Self::WorkTypeSet { stream }
            | Self::StreamKindSet { stream }
            | Self::StreamPinnedSet { stream }
            | Self::ContextChanged { stream, .. }
            | Self::AgentContextEdited { stream, .. }
            | Self::ContextCommentsChanged { stream, .. }
            | Self::SourceLinked { stream, .. }
            | Self::SourceUnlinked { stream, .. }
            | Self::SourceRefreshed { stream, .. }
            | Self::CommentStateSet { stream, .. }
            | Self::PullRequestCommentStateSet { stream, .. }
            | Self::EnvironmentReady { stream, .. }
            | Self::EnvironmentRetired { stream, .. }
            | Self::EnvironmentPulled { stream }
            | Self::TerminalOpened { stream, .. }
            | Self::TerminalClosed { stream, .. }
            | Self::PreviewStopped { stream }
            | Self::SessionStarted { stream, .. }
            | Self::SessionUpdated { stream, .. }
            | Self::SessionMessageQueued { stream, .. }
            | Self::PullRequestRecorded { stream, .. }
            | Self::PullRequestUpdated { stream, .. } => (Some(stream), None),
            Self::ParentSet { streams } => (streams.first(), None),
            Self::RepositoryRegistered { repository }
            | Self::RepositoryRemoved { repository, .. }
            | Self::RepositoryCommandsSaved { repository }
            | Self::RepositoryAgentConfigTrustSaved { repository }
            | Self::RepositoryPostAgentReviewsToGithubSaved { repository }
            | Self::RepositoryExcludedFilesSaved { repository }
            | Self::RepositoryWorkflowSet { repository }
            | Self::WorktreeRemoved { repository, .. }
            | Self::WorktreesPruned { repository, .. } => (None, Some(repository.id)),
            Self::SessionSuggestion { .. }
            | Self::UpdateStatusChanged { .. }
            | Self::SetupTerminalOpened { .. }
            | Self::SetupTerminalClosed { .. }
            | Self::SettingsSaved { .. }
            | Self::DeviceRenamed { .. }
            | Self::VoiceKeyChanged { .. }
            | Self::DingusPersonaSaved { .. }
            | Self::DingusSkinSaved { .. }
            | Self::DingusSkinDeleted { .. }
            | Self::DingusSkinChosen { .. }
            | Self::RemoteAccessConfigSaved { .. }
            | Self::PairingCodeCreated { .. }
            | Self::PairingCodeCancelled
            | Self::PairedDeviceRevoked { .. }
            | Self::RemoteHostSaved { .. }
            | Self::RemoteHostRemoved { .. }
            | Self::TaskDefinitionSaved { .. }
            | Self::TaskMappingSaved { .. }
            | Self::PageStylesEdited { .. }
            | Self::SketchesChanged { .. }
            | Self::DraftEdited { .. }
            | Self::SimulatorInputSent { .. }
            | Self::StagingChanged { .. }
            | Self::StreamDiscarded { .. }
            | Self::WorktreesCleanedUp { .. }
            | Self::TriggerSaved { .. }
            | Self::TriggerDeleted { .. }
            | Self::TriggerSourceSaved { .. }
            | Self::TriggerSourceDeleted { .. }
            | Self::WorkflowRunUpdated { .. }
            | Self::StreamRunUpdated { .. }
            | Self::SharedNodeSaved { .. }
            | Self::SharedNodeArchived { .. }
            | Self::TaskDefinitionDeleted { .. }
            | Self::WorkflowSaved { .. }
            | Self::ExternalEventReceived { .. } => (None, None),
        }
    }

    pub fn stream(&self) -> Option<&Stream> {
        self.scope().0
    }

    pub fn repository_id(&self) -> Option<RepositoryId> {
        let (stream, repository_id) = self.scope();
        repository_id.or_else(|| stream.and_then(|stream| stream.repository_id))
    }

    /// The outcome as the action log records it. One-time secrets stay out.
    pub fn logged_outcome(&self) -> Result<String, serde_json::Error> {
        match self {
            Self::PairingCodeCreated {
                created_at,
                expires_at,
                ..
            } => Ok(serde_json::json!({
                "type": "pairing_code_created",
                "code": "[redacted]",
                "createdAt": created_at,
                "expiresAt": expires_at,
            })
            .to_string()),
            Self::ReviewHistoryChanged { .. }
            | Self::ReviewCommentsChanged { .. }
            | Self::SourcesReadChanged { .. }
            | Self::UpdateStatusChanged { .. }
            | Self::TaskDefinitionSaved { .. }
            | Self::TaskMappingSaved { .. }
            | Self::SettingsSaved { .. }
            | Self::DeviceRenamed { .. }
            | Self::VoiceKeyChanged { .. }
            | Self::DingusPersonaSaved { .. }
            | Self::DingusSkinSaved { .. }
            | Self::DingusSkinDeleted { .. }
            | Self::DingusSkinChosen { .. }
            | Self::RemoteAccessConfigSaved { .. }
            | Self::PairingCodeCancelled
            | Self::PairedDeviceRevoked { .. }
            | Self::RemoteHostSaved { .. }
            | Self::RemoteHostRemoved { .. }
            | Self::RepositoryRegistered { .. }
            | Self::RepositoryRemoved { .. }
            | Self::RepositoryCommandsSaved { .. }
            | Self::RepositoryAgentConfigTrustSaved { .. }
            | Self::RepositoryPostAgentReviewsToGithubSaved { .. }
            | Self::RepositoryExcludedFilesSaved { .. }
            | Self::StreamCreated { .. }
            | Self::OracleStreamReady { .. }
            | Self::StreamEdited { .. }
            | Self::ContextImageAdded { .. }
            | Self::StreamFileUploaded { .. }
            | Self::StreamMoved { .. }
            | Self::ParentSet { .. }
            | Self::StreamWorkflowSet { .. }
            | Self::BuildingStarted { .. }
            | Self::InvolvementSet { .. }
            | Self::AttentionSet { .. }
            | Self::NoteSet { .. }
            | Self::WorkTypeSet { .. }
            | Self::StreamKindSet { .. }
            | Self::StreamPinnedSet { .. }
            | Self::ContextChanged { .. }
            | Self::AgentContextEdited { .. }
            | Self::ContextCommentsChanged { .. }
            | Self::ChangesCommitted { .. }
            | Self::MergedIntoBase { .. }
            | Self::PageStylesEdited { .. }
            | Self::SketchesChanged { .. }
            | Self::DraftEdited { .. }
            | Self::SimulatorInputSent { .. }
            | Self::StagingChanged { .. }
            | Self::StreamDiscarded { .. }
            | Self::SourceLinked { .. }
            | Self::SourceUnlinked { .. }
            | Self::SourceRefreshed { .. }
            | Self::CommentStateSet { .. }
            | Self::PullRequestCommentStateSet { .. }
            | Self::EnvironmentReady { .. }
            | Self::EnvironmentRetired { .. }
            | Self::EnvironmentPulled { .. }
            | Self::TerminalOpened { .. }
            | Self::TerminalClosed { .. }
            | Self::PreviewStopped { .. }
            | Self::SetupTerminalOpened { .. }
            | Self::SetupTerminalClosed { .. }
            | Self::SessionStarted { .. }
            | Self::SessionUpdated { .. }
            | Self::SessionMessageQueued { .. }
            | Self::SessionSuggestion { .. }
            | Self::PullRequestRecorded { .. }
            | Self::PullRequestUpdated { .. }
            | Self::WorktreeRemoved { .. }
            | Self::WorktreesPruned { .. }
            | Self::WorktreesCleanedUp { .. }
            | Self::TriggerSaved { .. }
            | Self::TriggerDeleted { .. }
            | Self::TriggerSourceSaved { .. }
            | Self::TriggerSourceDeleted { .. }
            | Self::WorkflowRunUpdated { .. }
            | Self::RepositoryWorkflowSet { .. }
            | Self::StreamRunUpdated { .. }
            | Self::SharedNodeSaved { .. }
            | Self::SharedNodeArchived { .. }
            | Self::TaskDefinitionDeleted { .. }
            | Self::WorkflowSaved { .. }
            | Self::ExternalEventReceived { .. } => serde_json::to_string(self),
        }
    }
}

/// One entry in the action log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActionRecord {
    pub id: ActionId,
    /// Historical label, including records predating identity-bearing actors.
    pub actor: ActorKind,
    pub actor_session_id: Option<SessionId>,
    /// The trigger an External or Source actor delivered to.
    #[serde(default)]
    pub actor_trigger_id: Option<TriggerId>,
    /// The source it delivered through.
    #[serde(default)]
    pub actor_source_id: Option<TriggerSourceId>,
    /// The remote device that requested this action, if not invoked locally.
    #[serde(default)]
    pub actor_device_id: Option<DeviceId>,
    pub kind: String,
    pub arguments: serde_json::Value,
    pub status: ActionStatus,
    pub outcome: Option<serde_json::Value>,
    pub error: Option<String>,
    pub stream_id: Option<StreamId>,
    pub repository_id: Option<RepositoryId>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}
