//! Claude Code inside MergeTray: one supervised `claude -p` process per
//! session, speaking stream-json. It starts when the session first needs it,
//! stays up between turns while active, and a later turn resumes the
//! conversation (`--resume`) in a new process after idle reaping, exit, or
//! app restart.
//!
//! Permission prompts go to MergeTray over stdio and wait for a person in
//! the session's approval controls.

pub(crate) mod process;
pub(crate) mod stream;

use std::path::Path;

use serde_json::{Value, json};

use self::process::ClaudeProcess;
use crate::error::CoreError;
use crate::sessions::{ApprovalDecision, ExecutionPolicy, Session};

/// Headless Claude does not ask whether to trust the working directory.
pub(crate) fn project_config_flags(trusted: bool) -> &'static [&'static str] {
    if trusted {
        &[]
    } else {
        &["--setting-sources", "user", "--strict-mcp-config"]
    }
}

fn permission_mode(session: &Session) -> &'static str {
    use crate::sessions::ApprovalLevel;
    if session.execution_policy == ExecutionPolicy::WorktreeOnly {
        return "default";
    }
    let Some(level) = session.approval_level else {
        return "auto";
    };
    match level {
        ApprovalLevel::ClaudeManual => "manual",
        ApprovalLevel::ClaudeAcceptEdits => "acceptEdits",
        ApprovalLevel::ClaudePlan => "plan",
        ApprovalLevel::ClaudeAuto
        | ApprovalLevel::CodexReadOnly
        | ApprovalLevel::CodexAsk
        | ApprovalLevel::CodexAuto
        | ApprovalLevel::CodexFullAccess
        | ApprovalLevel::PiAskCommands
        | ApprovalLevel::PiAskOutside
        | ApprovalLevel::AntigravityDefault
        | ApprovalLevel::AntigravityAcceptEdits
        | ApprovalLevel::AntigravityAuto
        | ApprovalLevel::AntigravityFullAccess
        | ApprovalLevel::AntigravityPlan => "auto",
    }
}

/// How a process continues the session's conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Launch {
    /// A new conversation with MergeTray's id and the brief.
    Start,
    /// The same conversation again. Claude keeps the brief it started with.
    Resume,
}

/// Arguments for `claude` in stream-json mode.
pub(crate) fn arguments(
    session: &Session,
    launch: Launch,
    brief: Option<&Path>,
    mcp: Option<&Path>,
    trusted: bool,
) -> Vec<String> {
    let automatic = session.execution_policy == ExecutionPolicy::WorktreeOnly;
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode",
        permission_mode(session),
        // Not `--permission-prompts host`: it's the default where the flag
        // exists, and older Claude Code exits on the unknown option.
        "--permission-prompt-tool",
        "stdio",
    ]
    .into_iter()
    .chain(project_config_flags(trusted || automatic).iter().copied())
    .map(str::to_owned)
    .collect();
    if automatic {
        args.extend(
            [
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--settings",
                r#"{"disableAllHooks":true,"autoMemoryEnabled":false,"permissions":{"ask":["Read","Glob","Grep","Edit","Write"]}}"#,
                "--disable-slash-commands",
                "--tools",
                "Read,Glob,Grep,Edit,Write",
            ]
            .map(str::to_owned),
        );
    } else {
        args.push("--prompt-suggestions".to_owned());
    }
    match launch {
        Launch::Start => {
            if let Some(schema) = session
                .task
                .as_ref()
                .and_then(crate::prompts::AgentTask::result_schema)
            {
                args.push("--json-schema".to_owned());
                args.push(schema.to_string());
            }
            args.push("--session-id".to_owned());
            args.push(session.provider_thread_id.clone());
        }
        Launch::Resume => {
            args.push("--resume".to_owned());
            args.push(session.provider_thread_id.clone());
        }
    }
    if let Some(brief) = brief {
        args.push("--append-system-prompt-file".to_owned());
        args.push(brief.display().to_string());
    }
    // Chosen at start, then what Claude reported, so a resume keeps the model.
    if let Some(model) = &session.model {
        args.push("--model".to_owned());
        args.push(model.clone());
    }
    if let Some(effort) = &session.reasoning_effort {
        args.push("--effort".to_owned());
        args.push(effort.clone());
    }
    if let Some(mcp) = mcp {
        args.push("--mcp-config".to_owned());
        args.push(mcp.display().to_string());
    }
    args
}

/// Claude's SDK control protocol uses the original input when allowing a tool.
pub(crate) fn permission_response(
    request: &Value,
    decision: ApprovalDecision,
) -> Result<Value, CoreError> {
    if decision == ApprovalDecision::Decline {
        return Ok(json!({ "behavior": "deny", "message": "The person declined this request." }));
    }
    if decision == ApprovalDecision::AcceptForSession {
        return Err(CoreError::invalid(
            "Claude Code supports approval for one request at a time.",
        ));
    }
    let input = request
        .get("input")
        .ok_or_else(|| CoreError::invalid("Claude Code omitted the tool input."))?;
    Ok(json!({ "behavior": "allow", "updatedInput": input }))
}

/// `AskUserQuestion`'s questions in the shape of the question form. Claude Code
/// keys answers by question text, so the text is the id, and two questions
/// with the same text can't both be answered; it always accepts a typed answer
/// besides the options.
pub(crate) fn questions(request: &Value) -> Result<Value, CoreError> {
    let questions = request
        .pointer("/input/questions")
        .and_then(Value::as_array)
        .filter(|questions| !questions.is_empty())
        .ok_or_else(|| CoreError::invalid("Claude Code asked a question without questions."))?;
    let mut seen = std::collections::HashSet::new();
    questions
        .iter()
        .map(|question| {
            let text = question
                .get("question")
                .and_then(Value::as_str)
                .ok_or_else(|| CoreError::invalid("Claude Code asked a question without text."))?;
            if !seen.insert(text) {
                return Err(CoreError::invalid(format!(
                    "Claude Code asked the same question twice: \"{text}\". Ask each question once."
                )));
            }
            Ok(json!({
                "id": text,
                "header": question.get("header").and_then(Value::as_str).unwrap_or_default(),
                "question": text,
                "isOther": true,
                "isSecret": false,
                "multiSelect": question.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
                "options": question.get("options").and_then(Value::as_array).map(|options| {
                    options
                        .iter()
                        .map(|option| json!({
                            "label": option.get("label").and_then(Value::as_str).unwrap_or_default(),
                            "description": option.get("description").and_then(Value::as_str).unwrap_or_default(),
                        }))
                        .collect::<Vec<_>>()
                }),
            }))
        })
        .collect::<Result<Vec<_>, CoreError>>()
        .map(Value::from)
}

/// Answers `AskUserQuestion`: allow it with the answers added to its input.
/// Answers are strings, so several choices are joined with ", "; the
/// `ask-user-question-multi-select` recording shows the model reads them.
pub(crate) fn question_response(
    request: &Value,
    answers: &std::collections::BTreeMap<String, Vec<String>>,
) -> Result<Value, CoreError> {
    let mut input = request
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| CoreError::invalid("Claude Code omitted the tool input."))?;
    let answers = answers
        .iter()
        .map(|(question, answer)| (question.clone(), Value::from(answer.join(", "))))
        .collect::<serde_json::Map<_, _>>();
    let _previous = input.insert("answers".to_owned(), Value::Object(answers));
    Ok(json!({ "behavior": "allow", "updatedInput": input }))
}

/// The running process of each headless Claude Code session.
pub(crate) type ClaudeProcesses = crate::sessions::processes::Processes<ClaudeProcess>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::SessionId;
    use crate::sessions::{SessionProvider, SessionState};
    use crate::time::Timestamp;

    #[test]
    fn worktree_only_uses_strict_mcp_config_even_when_trusted() {
        let session = Session {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            id: SessionId::generate(),
            stream_id: crate::ids::StreamId::generate(),
            environment_id: crate::ids::EnvironmentId::generate(),
            provider: SessionProvider::ClaudeCode,
            provider_thread_id: "c0ffee".to_owned(),
            title: "Review".to_owned(),
            brief: "The brief".to_owned(),
            state: SessionState::Starting,
            state_detail: None,
            current_turn_id: None,
            model: None,
            reasoning_effort: None,
            reviewed_turn_id: None,
            ended_at: None,
            task: None,
            created_at: Timestamp::from_millis(0),
            updated_at: Timestamp::from_millis(0),
        };
        let trusted = arguments(
            &session,
            Launch::Start,
            Some(Path::new("/brief")),
            Some(Path::new("/mcp.json")),
            true,
        );
        assert_eq!(
            trusted
                .iter()
                .filter(|arg| arg.as_str() == "--strict-mcp-config")
                .count(),
            1
        );
        assert!(!trusted.contains(&"--prompt-suggestions".to_owned()));
        let settings_idx = trusted
            .iter()
            .position(|arg| arg == "--settings")
            .expect("WorktreeOnly should pass --settings");
        let settings: Value =
            serde_json::from_str(&trusted[settings_idx + 1]).expect("valid settings JSON");
        assert_eq!(
            settings.pointer("/permissions/ask"),
            Some(&json!(["Read", "Glob", "Grep", "Edit", "Write"]))
        );
        let untrusted = arguments(
            &session,
            Launch::Start,
            Some(Path::new("/brief")),
            Some(Path::new("/mcp.json")),
            false,
        );
        assert_eq!(
            untrusted
                .iter()
                .filter(|arg| arg.as_str() == "--strict-mcp-config")
                .count(),
            1
        );
    }
}
