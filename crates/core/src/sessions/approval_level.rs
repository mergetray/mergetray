use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{ExecutionPolicy, SessionProvider};
use crate::error::CoreError;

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
    pub(crate) const fn is_full_access(self) -> bool {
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

    pub(crate) const fn default_for(provider: SessionProvider) -> Self {
        match provider {
            SessionProvider::ClaudeCode => Self::ClaudeAuto,
            SessionProvider::Codex => Self::CodexAuto,
            SessionProvider::Pi => Self::PiAskOutside,
            SessionProvider::Antigravity => Self::AntigravityAuto,
        }
    }

    pub(crate) fn validate(
        choice: Option<Self>,
        provider: SessionProvider,
        policy: &ExecutionPolicy,
    ) -> Result<(), CoreError> {
        let Some(level) = choice else { return Ok(()) };
        let expected = match level {
            Self::ClaudeManual | Self::ClaudeAcceptEdits | Self::ClaudeAuto | Self::ClaudePlan => {
                SessionProvider::ClaudeCode
            }
            Self::CodexReadOnly | Self::CodexAsk | Self::CodexAuto | Self::CodexFullAccess => {
                SessionProvider::Codex
            }
            Self::PiAskCommands | Self::PiAskOutside => SessionProvider::Pi,
            Self::AntigravityDefault
            | Self::AntigravityAcceptEdits
            | Self::AntigravityAuto
            | Self::AntigravityFullAccess
            | Self::AntigravityPlan => SessionProvider::Antigravity,
        };
        let policy_ok = match policy {
            ExecutionPolicy::Ordinary => true,
            ExecutionPolicy::WorktreeOnly => {
                provider == SessionProvider::Antigravity
                    && matches!(level, Self::AntigravityAuto | Self::AntigravityFullAccess)
            }
            ExecutionPolicy::Observation { .. } => false,
        };
        if expected != provider || !policy_ok {
            return Err(CoreError::invalid(
                "This approval level is unavailable for the session's provider or execution policy.",
            ));
        }
        Ok(())
    }

    /// Resolves an approval level for a workflow step whose node definition has an
    /// optional step override and an optional Settings -> Agents provider default.
    /// Interactive (`Ordinary`) steps inherit the interactive provider default.
    /// Automatic (`WorktreeOnly`) steps never inherit Full access from the interactive
    /// default: they only run Antigravity with Full access when the step explicitly sets
    /// `AntigravityFullAccess`, or when the step leaves approval unset (`None`) and
    /// `allow_automatic_full_access` is turned on.
    pub(crate) const fn resolve_for_step(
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
    pub(crate) const fn resolve_for_launch(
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

impl ApprovalLevel {
    pub(super) const fn codex_workspace(self) -> bool {
        matches!(self, Self::CodexAsk | Self::CodexAuto)
    }

    const fn codex_approval(self) -> (&'static str, &'static str) {
        match self {
            Self::CodexAsk => ("on-request", "user"),
            Self::CodexAuto => ("on-request", "auto_review"),
            Self::ClaudeManual
            | Self::ClaudeAcceptEdits
            | Self::ClaudeAuto
            | Self::ClaudePlan
            | Self::CodexReadOnly
            | Self::CodexFullAccess
            | Self::PiAskCommands
            | Self::PiAskOutside
            | Self::AntigravityDefault
            | Self::AntigravityAcceptEdits
            | Self::AntigravityAuto
            | Self::AntigravityFullAccess
            | Self::AntigravityPlan => ("never", "user"),
        }
    }

    pub(super) fn apply_codex_thread(self, settings: &mut serde_json::Value) {
        use serde_json::json;
        let (policy, reviewer) = self.codex_approval();
        settings["approvalPolicy"] = json!(policy);
        settings["approvalsReviewer"] = json!(reviewer);
        settings["sandbox"] = json!(match self {
            Self::CodexReadOnly => "read-only",
            Self::CodexFullAccess => "danger-full-access",
            Self::ClaudeManual
            | Self::ClaudeAcceptEdits
            | Self::ClaudeAuto
            | Self::ClaudePlan
            | Self::CodexAsk
            | Self::CodexAuto
            | Self::PiAskCommands
            | Self::PiAskOutside
            | Self::AntigravityDefault
            | Self::AntigravityAcceptEdits
            | Self::AntigravityAuto
            | Self::AntigravityFullAccess
            | Self::AntigravityPlan => "workspace-write",
        });
    }

    pub(super) fn codex_turn(self, roots: &[String]) -> serde_json::Value {
        use serde_json::json;
        let (policy, reviewer) = self.codex_approval();
        let sandbox = match self {
            Self::CodexReadOnly => json!({ "type": "readOnly", "networkAccess": false }),
            Self::CodexFullAccess => json!({ "type": "dangerFullAccess" }),
            Self::ClaudeManual
            | Self::ClaudeAcceptEdits
            | Self::ClaudeAuto
            | Self::ClaudePlan
            | Self::CodexAsk
            | Self::CodexAuto
            | Self::PiAskCommands
            | Self::PiAskOutside
            | Self::AntigravityDefault
            | Self::AntigravityAcceptEdits
            | Self::AntigravityAuto
            | Self::AntigravityFullAccess
            | Self::AntigravityPlan => json!({
                "type": "workspaceWrite", "writableRoots": roots,
                "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
            }),
        };
        json!({ "approvalPolicy": policy, "approvalsReviewer": reviewer, "sandboxPolicy": sandbox })
    }
}
