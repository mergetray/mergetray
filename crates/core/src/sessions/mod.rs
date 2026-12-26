//! Agent sessions: a provider conversation (a Codex thread, a Claude Code
//! conversation, or a Pi session) attached to a stream and run in the stream's worktree. Transcripts are stored in MergeTray's own
//! normalized shape so a session can be understood without the provider.

mod actions;
pub(crate) mod answer;
pub(crate) mod antigravity;
mod approval_level;
pub mod policy;
pub use approval_level::ApprovalLevel;

pub(crate) mod refill;
pub use policy::{ExecutionPolicy, ObservationTool};
pub(crate) mod results;
pub use results::{TaskResult, TaskResultStatus};
pub(crate) mod brief;
mod completion;
mod suggestions;
pub use completion::{PromptCommand, PromptFile};
pub(crate) mod claude;
pub(crate) mod diffs;
mod headless;
mod headless_pi;
mod headless_provider;
pub(crate) mod pi;
pub(crate) mod processes;
pub(crate) mod runtime;
pub(crate) mod store;
pub(crate) mod tools;
pub(crate) mod usage;
mod worktree_diff;
pub(crate) use worktree_diff::working_tree;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::text_enum;
use crate::ids::{ApprovalId, EnvironmentId, SessionId, StreamId};
use crate::prompts::AgentTask;
use crate::time::Timestamp;

pub(crate) use actions::{LaunchPurpose, SessionLaunch};
pub use headless_provider::HEADLESS_IDLE_TIMEOUT_MILLIS;
pub use runtime::{SessionSink, ViewerGone};

/// The provider `StartSession` meant before it took one.
pub(crate) const fn codex_provider() -> SessionProvider {
    SessionProvider::Codex
}

impl SessionProvider {
    /// The agent's name, for the interface.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::Pi => "Pi",
            Self::Antigravity => "Antigravity",
        }
    }
}

text_enum!(
    /// Which coding agent runs the session.
    SessionProvider {
        Codex => "codex",
        /// Claude Code inside MergeTray (`claude -p` speaking stream-json).
        ClaudeCode => "claude_code",
        /// Pi inside MergeTray (`pi --mode rpc` speaking JSONL).
        Pi => "pi",
        /// Google Antigravity CLI speaking ACP.
        Antigravity => "antigravity",
    }
);

text_enum!(
    /// What a session is doing, as far as MergeTray can observe.
    SessionState {
        Starting => "starting",
        Working => "working",
        WaitingForApproval => "waiting_for_approval",
        WaitingForInput => "waiting_for_input",
        /// The last turn finished. Not proof the stream's work is done.
        Idle => "idle",
        Interrupted => "interrupted",
        Failed => "failed",
    }
);

impl SessionState {
    /// Whether the agent may be changing the worktree right now.
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Working | Self::WaitingForApproval | Self::WaitingForInput
        )
    }

    /// The session's state once a turn ends with `status`.
    pub const fn after_turn(status: TurnStatus) -> Self {
        match status {
            TurnStatus::Completed | TurnStatus::InProgress => Self::Idle,
            TurnStatus::Interrupted => Self::Interrupted,
            TurnStatus::Failed => Self::Failed,
        }
    }
}

text_enum!(
    TurnStatus {
        InProgress => "in_progress",
        Completed => "completed",
        Interrupted => "interrupted",
        Failed => "failed",
    }
);

text_enum!(
    ApprovalKind {
        Command => "command",
        FileChange => "file_change",
        Permissions => "permissions",
        Question => "question",
        WorkflowChange => "workflow_change",
        ContextImage => "context_image",
    }
);

text_enum!(
    ApprovalStatus {
        Pending => "pending",
        Accepted => "accepted",
        Declined => "declined",
        /// The request went away before anyone answered (turn ended, Codex restarted).
        Expired => "expired",
    }
);

text_enum!(
    /// A person's answer to an approval request.
    ApprovalDecision {
        Accept => "accept",
        /// Accept, and don't ask again for similar requests in this session.
        AcceptForSession => "accept_for_session",
        Decline => "decline",
    }
);

text_enum!(
    ItemStatus {
        InProgress => "in_progress",
        Completed => "completed",
        Failed => "failed",
        Declined => "declined",
    }
);

text_enum!(
    FileChangeKind {
        Add => "add",
        Delete => "delete",
        Update => "update",
    }
);

/// Whether a turn carries the session's task or is a person's own message.
/// Only a task turn starts a code review round, so asking a reviewer about its
/// findings doesn't record (and show) the review again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnPurpose {
    Task,
    Message,
}

/// How a follow-up turn runs, and why.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TurnOptions<'a> {
    pub(crate) model: Option<&'a str>,
    pub(crate) effort: Option<&'a str>,
    pub(crate) approval_level: Option<ApprovalLevel>,
    pub(crate) purpose: TurnPurpose,
    /// A person said this message to Dingus: his replies in the turn are
    /// split and spoken. Marked only once the turn is admitted.
    pub(crate) spoken: bool,
}

/// An agent session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Session {
    #[serde(default)]
    pub execution_policy: ExecutionPolicy,
    pub id: SessionId,
    pub stream_id: StreamId,
    pub environment_id: EnvironmentId,
    pub provider: SessionProvider,
    /// The provider's own identifier (a Codex thread id), kept so the session
    /// can be resumed and found in the provider's history.
    pub provider_thread_id: String,
    pub title: String,
    /// Context MergeTray gave the agent at the start: intent, sources, workspace.
    pub brief: String,
    pub state: SessionState,
    /// Why the session is in its state, when there is more to say (errors).
    pub state_detail: Option<String>,
    pub current_turn_id: Option<String>,
    /// The model the session runs with, as the provider last reported or as chosen.
    pub model: Option<String>,
    /// The reasoning effort, such as `medium` or `high`.
    pub reasoning_effort: Option<String>,
    pub approval_level: Option<ApprovalLevel>,
    /// The latest turn a person marked as reviewed.
    pub reviewed_turn_id: Option<String>,
    /// Set when a person ended the session. A follow-up reopens it.
    pub ended_at: Option<Timestamp>,
    /// The agent task that started the session, if one did.
    pub task: Option<AgentTask>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A model the provider offers, for choosing one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelOption {
    pub id: String,
    pub display_name: String,
    /// The full model id `id` stands for today, when `id` is an alias
    /// (Claude Code's "opus"). Sessions record the full id once they start.
    pub resolved_id: Option<String>,
    /// The provider's default model (what the user's config picks if unset).
    pub is_default: bool,
    pub efforts: Vec<String>,
    pub default_effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileChangeSummary {
    pub path: String,
    pub kind: FileChangeKind,
    /// Lines added, from Git or the provider's diff.
    #[serde(default)]
    pub additions: u32,
    /// Lines removed, from Git or the provider's diff.
    #[serde(default)]
    pub deletions: u32,
    /// The unified diff, when available (cut when long).
    #[serde(default)]
    pub diff: Option<String>,
}

/// One transcript entry, normalized from the provider's format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SessionItem {
    /// A provider or runtime warning, kept apart from the agent's messages.
    Warning {
        text: String,
    },
    /// Dingus's quick spoken reaction to something said to him by voice
    /// ("On it, checking that now."), said before his reply.
    Acknowledgement {
        text: String,
    },
    UserMessage {
        text: String,
    },
    AgentMessage {
        text: String,
        /// The turn's final answer, as opposed to commentary along the way.
        final_answer: bool,
    },
    Reasoning {
        summary: String,
    },
    Command {
        command: String,
        cwd: String,
        status: ItemStatus,
        exit_code: Option<i32>,
        /// Combined output, truncated to the last part when long.
        output: String,
        output_truncated: bool,
    },
    FileChange {
        changes: Vec<FileChangeSummary>,
        status: ItemStatus,
    },
    /// Net Git changes during a turn, including commands and generated files.
    TurnDiff {
        changes: Vec<FileChangeSummary>,
    },
    Plan {
        text: String,
    },
    ToolImage {
        source: String,
        // Stored separately so transcript refreshes never carry image bytes.
        #[serde(skip)]
        data_url: String,
    },
    ToolCall {
        name: String,
        status: ItemStatus,
        /// What the tool was pointed at: a path, a pattern, a URL, or a short description.
        #[serde(default)]
        detail: Option<String>,
    },
    WebSearch {
        query: String,
    },
}

/// A stored transcript item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionItemRecord {
    pub item_id: String,
    pub turn_id: String,
    pub item: SessionItem,
    pub completed_at: Timestamp,
}

/// A message queued to run as the next follow-up turn once the active turn finishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub files: Vec<String>,
    /// Why the last attempt to send it failed. It then waits for a person to
    /// send it again or remove it.
    pub send_error: Option<String>,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionTurn {
    pub turn_id: String,
    pub status: TurnStatus,
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

/// What the agent is asking to do, for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApprovalRequest {
    /// The transcript item this is about (for example the pending command).
    pub item_id: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub reason: Option<String>,
    /// For permission requests: what is being asked for, as the provider sent it.
    pub permissions: Option<serde_json::Value>,
    /// Questions from Codex's `request_user_input` or Claude Code's `AskUserQuestion`.
    pub questions: Vec<UserInputQuestion>,
    pub configuration: Option<serde_json::Value>,
    /// For context image approvals: the requested host image path outside the worktree.
    pub path: Option<String>,
    /// For accepted context image approvals: the copied path inside the stream's context images.
    pub copied_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserInputQuestion {
    pub id: String,
    pub header: String,
    pub question: String,
    pub is_other: bool,
    pub is_secret: bool,
    /// Whether several options can be chosen (Claude Code); Codex never sets it.
    #[serde(default)]
    pub multi_select: bool,
    pub options: Option<Vec<UserInputOption>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UserInputOption {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Approval {
    pub id: ApprovalId,
    pub session_id: SessionId,
    pub turn_id: String,
    pub kind: ApprovalKind,
    pub status: ApprovalStatus,
    pub decision: Option<ApprovalDecision>,
    pub request: ApprovalRequest,
    pub created_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
}

/// A harness-provided suggestion for the next user message after a completed turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionSuggestion {
    pub turn_id: String,
    pub text: String,
}

/// Text of an agent message still being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamingText {
    pub item_id: String,
    pub text: String,
}

/// What an attached session viewer receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SessionEvent {
    /// Sent first on attach: agent messages currently being written.
    Snapshot {
        streaming: Vec<StreamingText>,
    },
    /// Something started that isn't stored until it completes (a running command).
    ItemStarted {
        item_id: String,
        item: SessionItem,
    },
    AgentDelta {
        item_id: String,
        delta: String,
    },
    ItemCompleted {
        record: SessionItemRecord,
    },
    /// A line for Dingus to say aloud in a spoken turn: the `<spoken>` line an
    /// agent message opened with, kept out of its text, or the message's
    /// first sentences when it had none.
    Speech {
        item_id: String,
        text: String,
    },
    /// State, turns, or approvals changed; reload the session.
    Changed,
}
