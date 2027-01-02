//! Claude Code inside MergeTray: one supervised `claude -p` process per
//! session, speaking stream-json. It starts when the session first needs it,
//! stays up between turns while active, and a later turn resumes the
//! conversation (`--resume`) in a new process after idle reaping, exit, or
//! app restart.
//!
//! Permission prompts go to MergeTray over stdio and wait for a person in
//! the session's approval controls.

pub mod process;
pub mod stream;

use std::path::Path;

use mergetray_types::sessions::{ApprovalDecision, ApprovalLevel, ExecutionPolicy};
use serde_json::{Value, json};

use self::process::ClaudeProcess;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ClaudeProtocolError(pub String);

impl ClaudeProtocolError {
    fn invalid(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Session fields needed to construct a `claude` CLI invocation.
#[derive(Debug, Clone, Copy)]
pub struct LaunchOptions<'a> {
    pub provider_thread_id: &'a str,
    pub model: Option<&'a str>,
    pub reasoning_effort: Option<&'a str>,
    pub approval_level: Option<ApprovalLevel>,
    pub execution_policy: &'a ExecutionPolicy,
    pub result_schema: Option<&'a Value>,
    /// An automatic session's commands run in MergeTray's sandbox, so it gets `Bash`.
    pub sandboxed_commands: bool,
    /// Disables Claude Code's provider-native auto-memory (used for Dingus/Oracle
    /// sessions so MergeTray remains the single source of truth across providers).
    pub disable_auto_memory: bool,
    /// Optional extra settings merged into the single `--settings` JSON payload for
    /// non-automatic sessions (for example, `AgentPath`'s `SessionStart` hook).
    pub extra_settings: Option<&'a Value>,
}

/// Headless Claude does not ask whether to trust the working directory.
pub fn project_config_flags(trusted: bool) -> &'static [&'static str] {
    if trusted {
        &[]
    } else {
        &["--setting-sources", "user", "--strict-mcp-config"]
    }
}

fn permission_mode(options: &LaunchOptions<'_>) -> &'static str {
    if *options.execution_policy == ExecutionPolicy::WorktreeOnly {
        return "default";
    }
    let Some(level) = options.approval_level else {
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
pub enum Launch {
    /// A new conversation with MergeTray's id and the brief.
    Start,
    /// The same conversation again. Claude keeps the brief it started with.
    Resume,
}

/// Arguments for `claude` in stream-json mode.
pub fn arguments(
    options: &LaunchOptions<'_>,
    launch: Launch,
    brief: Option<&Path>,
    mcp: Option<&Path>,
    trusted: bool,
) -> Vec<String> {
    let automatic = *options.execution_policy == ExecutionPolicy::WorktreeOnly;
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode",
        permission_mode(options),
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
        // Each of these tools asks MergeTray first: file tools are checked
        // against the worktree, and commands run in its sandbox.
        let mut tools = vec!["Read", "Glob", "Grep", "Edit", "Write"];
        if options.sandboxed_commands {
            tools.push("Bash");
        }
        let settings = json!({
            "disableAllHooks": true,
            "autoMemoryEnabled": false,
            "permissions": { "ask": tools },
        });
        args.extend(
            [
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--settings",
                &settings.to_string(),
                "--disable-slash-commands",
                "--tools",
                &tools.join(","),
            ]
            .map(str::to_owned),
        );
    } else {
        args.push("--prompt-suggestions".to_owned());
        let mut settings = options
            .extra_settings
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if options.disable_auto_memory {
            let _previous = settings.insert("autoMemoryEnabled".to_owned(), Value::Bool(false));
        }
        if !settings.is_empty() {
            args.push("--settings".to_owned());
            args.push(Value::Object(settings).to_string());
        }
    }
    match launch {
        Launch::Start => {
            if let Some(schema) = options.result_schema {
                args.push("--json-schema".to_owned());
                args.push(schema.to_string());
            }
            args.push("--session-id".to_owned());
            args.push(options.provider_thread_id.to_owned());
        }
        Launch::Resume => {
            args.push("--resume".to_owned());
            args.push(options.provider_thread_id.to_owned());
        }
    }
    if let Some(brief) = brief {
        args.push("--append-system-prompt-file".to_owned());
        args.push(brief.display().to_string());
    }
    // Chosen at start, then what Claude reported, so a resume keeps the model.
    if let Some(model) = options.model {
        args.push("--model".to_owned());
        args.push(model.to_owned());
    }
    if let Some(effort) = options.reasoning_effort {
        args.push("--effort".to_owned());
        args.push(effort.to_owned());
    }
    if let Some(mcp) = mcp {
        args.push("--mcp-config".to_owned());
        args.push(mcp.display().to_string());
    }
    args
}

/// Claude's SDK control protocol uses the original input when allowing a tool.
pub fn permission_response(
    request: &Value,
    decision: ApprovalDecision,
) -> Result<Value, ClaudeProtocolError> {
    if decision == ApprovalDecision::Decline {
        return Ok(json!({ "behavior": "deny", "message": "The person declined this request." }));
    }
    if decision == ApprovalDecision::AcceptForSession {
        return Err(ClaudeProtocolError::invalid(
            "Claude Code supports approval for one request at a time.",
        ));
    }
    let input = request
        .get("input")
        .ok_or_else(|| ClaudeProtocolError::invalid("Claude Code omitted the tool input."))?;
    Ok(json!({ "behavior": "allow", "updatedInput": input }))
}

/// `AskUserQuestion`'s questions in the shape of the question form. Claude Code
/// keys answers by question text, so the text is the id, and two questions
/// with the same text can't both be answered; it always accepts a typed answer
/// besides the options.
pub fn questions(request: &Value) -> Result<Value, ClaudeProtocolError> {
    let questions = request
        .pointer("/input/questions")
        .and_then(Value::as_array)
        .filter(|questions| !questions.is_empty())
        .ok_or_else(|| {
            ClaudeProtocolError::invalid("Claude Code asked a question without questions.")
        })?;
    let mut seen = std::collections::HashSet::new();
    questions
        .iter()
        .map(|question| {
            let text = question
                .get("question")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ClaudeProtocolError::invalid("Claude Code asked a question without text.")
                })?;
            if !seen.insert(text) {
                return Err(ClaudeProtocolError::invalid(format!(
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
        .collect::<Result<Vec<_>, ClaudeProtocolError>>()
        .map(Value::from)
}

/// Answers `AskUserQuestion`: allow it with the answers added to its input.
/// Answers are strings, so several choices are joined with ", "; the
/// `ask-user-question-multi-select` recording shows the model reads them.
pub fn question_response(
    request: &Value,
    answers: &std::collections::BTreeMap<String, Vec<String>>,
) -> Result<Value, ClaudeProtocolError> {
    let mut input = request
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| ClaudeProtocolError::invalid("Claude Code omitted the tool input."))?;
    let answers = answers
        .iter()
        .map(|(question, answer)| (question.clone(), Value::from(answer.join(", "))))
        .collect::<serde_json::Map<_, _>>();
    let _previous = input.insert("answers".to_owned(), Value::Object(answers));
    Ok(json!({ "behavior": "allow", "updatedInput": input }))
}

/// The running process of each headless Claude Code session.
pub type ClaudeProcesses = crate::processes::Processes<ClaudeProcess>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_only_uses_strict_mcp_config_even_when_trusted() {
        let options = LaunchOptions {
            provider_thread_id: "c0ffee",
            model: None,
            reasoning_effort: None,
            approval_level: None,
            execution_policy: &ExecutionPolicy::WorktreeOnly,
            result_schema: None,
            sandboxed_commands: false,
            disable_auto_memory: false,
            extra_settings: None,
        };
        let trusted = arguments(
            &options,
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
            &options,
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

    fn tools_and_asks(args: &[String]) -> (String, Value) {
        let flag = |name: &str| {
            let at = args.iter().position(|arg| arg == name).unwrap();
            args[at + 1].clone()
        };
        let settings: Value = serde_json::from_str(&flag("--settings")).unwrap();
        (flag("--tools"), settings["permissions"]["ask"].clone())
    }

    #[test]
    fn worktree_only_offers_bash_only_when_mergetray_sandboxes_it() {
        let mut options = LaunchOptions {
            provider_thread_id: "c0ffee",
            model: None,
            reasoning_effort: None,
            approval_level: None,
            execution_policy: &ExecutionPolicy::WorktreeOnly,
            result_schema: None,
            sandboxed_commands: true,
            disable_auto_memory: false,
            extra_settings: None,
        };
        let sandboxed = arguments(&options, Launch::Start, None, None, false);
        // Every command still comes to MergeTray, which runs it in the sandbox.
        assert_eq!(
            tools_and_asks(&sandboxed),
            (
                "Read,Glob,Grep,Edit,Write,Bash".to_owned(),
                json!(["Read", "Glob", "Grep", "Edit", "Write", "Bash"])
            )
        );
        options.sandboxed_commands = false;
        let unsandboxed = arguments(&options, Launch::Resume, None, None, false);
        assert_eq!(
            tools_and_asks(&unsandboxed),
            (
                "Read,Glob,Grep,Edit,Write".to_owned(),
                json!(["Read", "Glob", "Grep", "Edit", "Write"])
            )
        );
    }

    #[test]
    fn ordinary_session_can_disable_auto_memory_and_merge_settings() {
        let mut options = LaunchOptions {
            provider_thread_id: "c0ffee",
            model: None,
            reasoning_effort: None,
            approval_level: None,
            execution_policy: &ExecutionPolicy::Ordinary,
            result_schema: None,
            sandboxed_commands: false,
            disable_auto_memory: false,
            extra_settings: None,
        };
        let regular = arguments(&options, Launch::Start, None, None, false);
        assert!(!regular.contains(&"--settings".to_owned()));

        let hooks = json!({ "hooks": { "SessionStart": [{ "hooks": [] }] } });
        options.disable_auto_memory = true;
        options.extra_settings = Some(&hooks);
        for launch in [Launch::Start, Launch::Resume] {
            let oracle = arguments(&options, launch, None, None, false);
            assert_eq!(
                oracle
                    .iter()
                    .filter(|arg| arg.as_str() == "--settings")
                    .count(),
                1
            );
            let idx = oracle.iter().position(|arg| arg == "--settings").unwrap();
            let settings: Value = serde_json::from_str(&oracle[idx + 1]).unwrap();
            assert_eq!(settings.get("autoMemoryEnabled"), Some(&json!(false)));
            assert_eq!(settings.get("hooks"), hooks.get("hooks"));
        }

        options.extra_settings = None;
        let oracle_no_hooks = arguments(&options, Launch::Start, None, None, false);
        let idx = oracle_no_hooks
            .iter()
            .position(|arg| arg == "--settings")
            .unwrap();
        let settings: Value = serde_json::from_str(&oracle_no_hooks[idx + 1]).unwrap();
        assert_eq!(settings, json!({ "autoMemoryEnabled": false }));
    }
}
