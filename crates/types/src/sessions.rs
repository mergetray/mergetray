//! Shared agent session types used across protocol adapters and the core.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::domain::text_enum;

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
        /// The agent's own one-line explanation of why it ran the command.
        #[serde(default)]
        description: Option<String>,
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

/// Token counts. Input includes cached input; output includes reasoning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCounts {
    pub input: i64,
    pub cached_input: i64,
    pub output: i64,
    pub reasoning: i64,
}

impl TokenCounts {
    #[must_use]
    pub fn minus(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_sub(other.input),
            cached_input: self.cached_input.saturating_sub(other.cached_input),
            output: self.output.saturating_sub(other.output),
            reasoning: self.reasoning.saturating_sub(other.reasoning),
        }
    }

    /// Growth since the previous report, or the last turn's usage after a reset.
    #[must_use]
    pub fn increment(self, previous: Option<&(String, Self)>, turn_id: &str, last: Self) -> Self {
        let grown = self.minus(previous.map_or(Self::default(), |(_, counts)| *counts));
        if grown.any_negative()
            || (grown.is_zero() && previous.is_some_and(|(turn, _)| turn != turn_id))
        {
            last
        } else {
            grown
        }
    }

    pub fn is_zero(self) -> bool {
        self == Self::default()
    }

    pub fn any_negative(self) -> bool {
        self.input < 0 || self.cached_input < 0 || self.output < 0 || self.reasoning < 0
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[ts(export)]
pub enum ExecutionPolicy {
    #[default]
    Ordinary,
    /// An automatic workflow step with guarded worktree edits and no escalation.
    /// Antigravity is the exception: in a trusted repository it runs with
    /// `--dangerously-skip-permissions` when `allow_automatic_full_access` is
    /// enabled (the default) or Full access is configured on the step, and in
    /// ACP `auto` mode otherwise.
    WorktreeOnly,
    Observation {
        tools: Vec<ObservationTool>,
    },
}

/// Sanitized provider catalog entry selected by a person. No connection config
/// or credentials are stored. The complete descriptor is pinned across resume.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct ObservationTool {
    pub server: String,
    pub name: String,
    pub http_origin: String,
    pub descriptor: Value,
}

impl ExecutionPolicy {
    pub const fn is_ordinary(&self) -> bool {
        matches!(self, Self::Ordinary)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ApprovalLevel {
    ClaudeManual,
    ClaudeAcceptEdits,
    ClaudeAuto,
    ClaudePlan,
    CodexReadOnly,
    CodexAsk,
    CodexAuto,
    CodexFullAccess,
    PiAskCommands,
    PiAskOutside,
    AntigravityDefault,
    AntigravityAcceptEdits,
    AntigravityAuto,
    AntigravityFullAccess,
    AntigravityPlan,
}

impl ApprovalLevel {
    pub const fn is_full_access(self) -> bool {
        match self {
            Self::CodexFullAccess | Self::AntigravityFullAccess => true,
            Self::ClaudeManual
            | Self::ClaudeAcceptEdits
            | Self::ClaudeAuto
            | Self::ClaudePlan
            | Self::CodexReadOnly
            | Self::CodexAsk
            | Self::CodexAuto
            | Self::PiAskCommands
            | Self::PiAskOutside
            | Self::AntigravityDefault
            | Self::AntigravityAcceptEdits
            | Self::AntigravityAuto
            | Self::AntigravityPlan => false,
        }
    }

    pub const fn default_for(provider: SessionProvider) -> Self {
        match provider {
            SessionProvider::ClaudeCode => Self::ClaudeAuto,
            SessionProvider::Codex => Self::CodexAuto,
            SessionProvider::Pi => Self::PiAskOutside,
            SessionProvider::Antigravity => Self::AntigravityAuto,
        }
    }

    /// Resolves an approval level for a workflow step whose node definition has an
    /// optional step override and an optional Settings -> Agents provider default.
    /// Interactive (`Ordinary`) steps inherit the interactive provider default.
    /// Automatic (`WorktreeOnly`) steps never inherit Full access from the interactive
    /// default: they only run Antigravity with Full access when the step explicitly sets
    /// `AntigravityFullAccess`, or when the step leaves approval unset (`None`) and
    /// `allow_automatic_full_access` is turned on.
    pub const fn resolve_for_step(
        step: Option<Self>,
        default: Option<Self>,
        provider: SessionProvider,
        policy: &ExecutionPolicy,
        allow_automatic_full_access: bool,
    ) -> Option<Self> {
        match policy {
            ExecutionPolicy::Ordinary => match step {
                Some(level) => Some(level),
                None => default,
            },
            ExecutionPolicy::WorktreeOnly => match (provider, step) {
                (SessionProvider::Antigravity, Some(Self::AntigravityFullAccess)) => {
                    Some(Self::AntigravityFullAccess)
                }
                (SessionProvider::Antigravity, None) if allow_automatic_full_access => {
                    Some(Self::AntigravityFullAccess)
                }
                (SessionProvider::Antigravity, Some(_) | None) => Some(Self::AntigravityAuto),
                (SessionProvider::Codex | SessionProvider::ClaudeCode | SessionProvider::Pi, _) => {
                    None
                }
            },
            ExecutionPolicy::Observation { .. } => None,
        }
    }

    /// Resolves a direct session launch's `approval_level` against Settings -> Agents
    /// when no explicit approval level was passed. Automatic (`WorktreeOnly`) launches
    /// never silently inherit Full access from the interactive default; they require
    /// `allow_automatic_full_access` unless an explicit level was passed.
    pub const fn resolve_for_launch(
        explicit: Option<Self>,
        default: Option<Self>,
        provider: SessionProvider,
        policy: &ExecutionPolicy,
        allow_automatic_full_access: bool,
    ) -> Option<Self> {
        if explicit.is_some() {
            return explicit;
        }
        match policy {
            ExecutionPolicy::Ordinary => default,
            ExecutionPolicy::WorktreeOnly => match provider {
                SessionProvider::Antigravity if allow_automatic_full_access => {
                    Some(Self::AntigravityFullAccess)
                }
                SessionProvider::Codex
                | SessionProvider::ClaudeCode
                | SessionProvider::Pi
                | SessionProvider::Antigravity => None,
            },
            ExecutionPolicy::Observation { .. } => None,
        }
    }
}
