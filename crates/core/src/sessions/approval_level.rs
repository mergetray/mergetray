use super::{ApprovalLevel, ExecutionPolicy, SessionProvider};
use crate::error::CoreError;

pub(crate) fn validate(
    choice: Option<ApprovalLevel>,
    provider: SessionProvider,
    policy: &ExecutionPolicy,
) -> Result<(), CoreError> {
    let Some(level) = choice else { return Ok(()) };
    let expected = match level {
        ApprovalLevel::ClaudeManual
        | ApprovalLevel::ClaudeAcceptEdits
        | ApprovalLevel::ClaudeAuto
        | ApprovalLevel::ClaudePlan => SessionProvider::ClaudeCode,
        ApprovalLevel::CodexReadOnly
        | ApprovalLevel::CodexAsk
        | ApprovalLevel::CodexAuto
        | ApprovalLevel::CodexFullAccess => SessionProvider::Codex,
        ApprovalLevel::PiAskCommands | ApprovalLevel::PiAskOutside => SessionProvider::Pi,
        ApprovalLevel::AntigravityDefault
        | ApprovalLevel::AntigravityAcceptEdits
        | ApprovalLevel::AntigravityAuto
        | ApprovalLevel::AntigravityFullAccess
        | ApprovalLevel::AntigravityPlan => SessionProvider::Antigravity,
    };
    let policy_ok = match policy {
        ExecutionPolicy::Ordinary => true,
        ExecutionPolicy::WorktreeOnly => {
            provider == SessionProvider::Antigravity
                && matches!(
                    level,
                    ApprovalLevel::AntigravityAuto | ApprovalLevel::AntigravityFullAccess
                )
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

pub(super) const fn codex_workspace(level: ApprovalLevel) -> bool {
    matches!(level, ApprovalLevel::CodexAsk | ApprovalLevel::CodexAuto)
}

const fn codex_approval(level: ApprovalLevel) -> (&'static str, &'static str) {
    match level {
        ApprovalLevel::CodexAsk => ("on-request", "user"),
        ApprovalLevel::CodexAuto => ("on-request", "auto_review"),
        ApprovalLevel::ClaudeManual
        | ApprovalLevel::ClaudeAcceptEdits
        | ApprovalLevel::ClaudeAuto
        | ApprovalLevel::ClaudePlan
        | ApprovalLevel::CodexReadOnly
        | ApprovalLevel::CodexFullAccess
        | ApprovalLevel::PiAskCommands
        | ApprovalLevel::PiAskOutside
        | ApprovalLevel::AntigravityDefault
        | ApprovalLevel::AntigravityAcceptEdits
        | ApprovalLevel::AntigravityAuto
        | ApprovalLevel::AntigravityFullAccess
        | ApprovalLevel::AntigravityPlan => ("never", "user"),
    }
}

pub(super) fn apply_codex_thread(level: ApprovalLevel, settings: &mut serde_json::Value) {
    use serde_json::json;
    let (policy, reviewer) = codex_approval(level);
    settings["approvalPolicy"] = json!(policy);
    settings["approvalsReviewer"] = json!(reviewer);
    settings["sandbox"] = json!(match level {
        ApprovalLevel::CodexReadOnly => "read-only",
        ApprovalLevel::CodexFullAccess => "danger-full-access",
        ApprovalLevel::ClaudeManual
        | ApprovalLevel::ClaudeAcceptEdits
        | ApprovalLevel::ClaudeAuto
        | ApprovalLevel::ClaudePlan
        | ApprovalLevel::CodexAsk
        | ApprovalLevel::CodexAuto
        | ApprovalLevel::PiAskCommands
        | ApprovalLevel::PiAskOutside
        | ApprovalLevel::AntigravityDefault
        | ApprovalLevel::AntigravityAcceptEdits
        | ApprovalLevel::AntigravityAuto
        | ApprovalLevel::AntigravityFullAccess
        | ApprovalLevel::AntigravityPlan => "workspace-write",
    });
}

pub(super) fn codex_turn(level: ApprovalLevel, roots: &[String]) -> serde_json::Value {
    use serde_json::json;
    let (policy, reviewer) = codex_approval(level);
    let sandbox = match level {
        ApprovalLevel::CodexReadOnly => json!({ "type": "readOnly", "networkAccess": false }),
        ApprovalLevel::CodexFullAccess => json!({ "type": "dangerFullAccess" }),
        ApprovalLevel::ClaudeManual
        | ApprovalLevel::ClaudeAcceptEdits
        | ApprovalLevel::ClaudeAuto
        | ApprovalLevel::ClaudePlan
        | ApprovalLevel::CodexAsk
        | ApprovalLevel::CodexAuto
        | ApprovalLevel::PiAskCommands
        | ApprovalLevel::PiAskOutside
        | ApprovalLevel::AntigravityDefault
        | ApprovalLevel::AntigravityAcceptEdits
        | ApprovalLevel::AntigravityAuto
        | ApprovalLevel::AntigravityFullAccess
        | ApprovalLevel::AntigravityPlan => json!({
            "type": "workspaceWrite", "writableRoots": roots,
            "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
        }),
    };
    json!({ "approvalPolicy": policy, "approvalsReviewer": reviewer, "sandboxPolicy": sandbox })
}
