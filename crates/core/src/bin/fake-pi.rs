//! Scripted Pi (`pi --mode rpc`) for MergeTray's tests. Commands arrive as
//! JSONL on stdin; responses, session events, and extension UI requests go
//! out as JSONL on stdout, in the shapes the real Pi uses.
//!
//! It also stands in for MergeTray's Pi extension (`src/pi/extension.ts`):
//! `edit`/`write` outside the working folder ask MergeTray first through a
//! `confirm` extension UI request, and a declined call ends without running
//! (no `durationMs`), as Pi reports a call an extension blocked.
//!
//! Prompts are scripted by their text:
//! - `question select` / `question input`: waits for an answer, then echoes it
//! - `reply <text>`: streams `<text>` in pieces, then finishes with it
//! - `speak <line> | <text>`: answers with a `<spoken>` line, the tags split
//!   across deltas (a spoken turn's `<voice-turn>` note is skipped)
//! - `think <text>`: thinks `<text>`, then answers
//! - `run <command>`: runs the command with `/bin/sh` (no question)
//! - `edit <path>`: edits the file in the working folder (no question)
//! - `create <path>`: writes a new file in the working folder (no question)
//! - `outside <path>`: asks, then writes the absolute path if allowed
//! - `deny <command>`: a command another extension blocks without asking
//! - `fail`: the provider fails the turn
//! - `signed_out`: refuses the prompt because no provider is signed in
//! - `expired`: refuses the prompt because the provider's sign-in expired
//! - `retry`: the provider fails once, Pi retries, and the turn succeeds
//! - `steer`: waits for a `steer` command and answers with its message
//! - `hang`: starts reading a file and never finishes
//! - `crash`: exits with an error on stderr in the middle of the turn
//!
//! Sessions are kept by id under `$TMPDIR/mergetray-fake-pi`: `<id>.history`
//! holds the conversation's message count, and `<id>.launches.jsonl` one line
//! per process (its arguments and the MCP server the extension was given).
//! Like Pi, `--session-id` for an unknown id starts an empty session with a
//! warning on stderr. Every assistant message reports 100 input tokens, 300
//! written to and 600 read from the cache, and 40 output tokens.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const DECLINED: &str = "MergeTray: the person declined this request.";
const APPROVAL: &str = "mergetray:approval";

fn emit(record: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{record}")
        .and_then(|()| out.flush())
        .is_err()
    {
        std::process::exit(0);
    }
}

fn fail_process(message: &str, code: i32) -> ! {
    let _written = writeln!(std::io::stderr(), "{message}");
    std::process::exit(code);
}

fn state_dir() -> PathBuf {
    std::env::var_os("MERGETRAY_FAKE_STATE_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("mergetray-fake-pi")
}

fn value_after(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index.saturating_add(1)))
        .cloned()
}

#[path = "support/speak.rs"]
mod speak;
#[path = "support/workflow_classifier.rs"]
mod workflow_classifier;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--print") {
        workflow_classifier::run(
            &args,
            &[
                &["--no-session"],
                &["--no-tools"],
                &["--no-mcp"],
                &["--no-extensions"],
                &["--no-skills"],
                &["--no-prompt-templates"],
                &["--no-context-files"],
                &["--no-approve"],
                &["--model", "fixture/small"],
                &["--thinking", "minimal"],
            ],
        );
        return;
    }
    if value_after(&args, "--mode").as_deref() != Some("rpc") {
        fail_process("fake pi only speaks --mode rpc", 2);
    }
    let session_id = value_after(&args, "--session-id");
    let (provider, model) = value_after(&args, "--model")
        .and_then(|model| {
            model
                .split_once('/')
                .map(|(provider, id)| (provider.to_owned(), id.to_owned()))
        })
        .unwrap_or_else(|| ("fake".to_owned(), "pi-model-1".to_owned()));
    let thinking = value_after(&args, "--thinking").unwrap_or_else(|| "medium".to_owned());
    let cwd = std::env::current_dir().map_or_default(|dir| dir.display().to_string());
    let dir = state_dir();
    let _created = std::fs::create_dir_all(&dir);
    let mut messages = 0_u64;
    if let Some(id) = &session_id {
        if let Ok(mut launches) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{id}.launches.jsonl")))
        {
            let mcp = std::env::var_os("MERGETRAY_PI_MCP_FILE").map(|path| -> Value {
                serde_json::from_slice(&std::fs::read(path).unwrap_or_default())
                    .unwrap_or(Value::Null)
            });
            let inline_mcp = std::env::var_os("MERGETRAY_PI_MCP").is_some();
            let agent_dir = std::env::var("PI_CODING_AGENT_DIR").ok();
            // The extension's sandboxed-command prefix, as MergeTray passed it.
            let sandbox = std::env::var("MERGETRAY_PI_SANDBOX")
                .ok()
                .and_then(|prefix| serde_json::from_str::<Value>(&prefix).ok());
            let _written = writeln!(
                launches,
                "{}",
                json!({ "args": args, "mcp": mcp, "inlineMcp": inline_mcp, "agentDir": agent_dir,
                    "sandbox": sandbox })
            );
        }
        let history = dir.join(format!("{id}.history"));
        match std::fs::read_to_string(&history) {
            Ok(text) => messages = text.trim().parse().unwrap_or(0),
            Err(_) => {
                let _written = writeln!(
                    std::io::stderr(),
                    "Warning: No project session found with id '{id}'; creating a new session with that id."
                );
            }
        }
    }
    let mut pi = Pi {
        session_id,
        provider,
        model,
        thinking,
        cwd,
        messages,
        sequence: 0,
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let Ok(command) = serde_json::from_str::<Value>(&line) else {
            emit(
                &json!({ "type": "response", "command": "parse", "success": false,
                "error": "Failed to parse command" }),
            );
            continue;
        };
        pi.command(&command, &mut lines);
    }
}

struct Pi {
    session_id: Option<String>,
    provider: String,
    model: String,
    thinking: String,
    cwd: String,
    /// Messages in the conversation so far, as Pi's session file would hold.
    messages: u64,
    /// Numbers tool calls, so each has its own id.
    sequence: u64,
}

fn response(command: &Value, name: &str, data: &Value) {
    let mut record = json!({ "type": "response", "command": name, "success": true });
    if let Value::Object(map) = &mut record {
        if let Some(id) = command.get("id") {
            let _id = map.insert("id".to_owned(), id.clone());
        }
        if !data.is_null() {
            let _data = map.insert("data".to_owned(), data.clone());
        }
    }
    emit(&record);
}

fn usage() -> Value {
    json!({ "input": 100, "output": 40, "cacheRead": 600, "cacheWrite": 300,
        "totalTokens": 1040, "cost": { "input": 0, "output": 0, "cacheRead": 0,
        "cacheWrite": 0, "total": 0 } })
}

fn zero_usage() -> Value {
    json!({ "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0,
        "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "total": 0 } })
}

fn update(event: &Value) {
    emit(
        &json!({ "type": "message_update", "usage": zero_usage(), "assistantMessageEvent": event }),
    );
}

impl Pi {
    fn command(&mut self, command: &Value, lines: &mut impl Iterator<Item = String>) {
        match command
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "get_state" => response(
                command,
                "get_state",
                &json!({
                    "model": self.model_object(),
                    "thinkingLevel": self.thinking,
                    "isStreaming": false,
                    "isCompacting": false,
                    "sessionId": self.session_id.clone().unwrap_or_else(|| "in-memory".to_owned()),
                    "messageCount": self.messages,
                    "pendingMessageCount": 0,
                }),
            ),
            "get_available_models" => response(
                command,
                "get_available_models",
                &json!({ "models": [
                    { "id": "pi-model-1", "name": "Pi Model 1", "provider": "fake",
                      "reasoning": true, "thinkingLevelMap": { "xhigh": "xhigh", "minimal": null } },
                    { "id": "plain", "name": "Plain", "provider": "other", "reasoning": false },
                ] }),
            ),
            "get_commands" => response(
                command,
                "get_commands",
                &json!({ "commands": [
                    { "name": "review", "description": "Review changes", "source": "prompt" },
                    { "name": "skill:audit", "description": "Audit tests", "source": "skill" },
                ] }),
            ),
            "prompt" => {
                let text = command
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let refusal = match text.as_str() {
                    "signed_out" => Some(
                        "No API key found for the selected model.\n\nUse /login to log into a provider via OAuth or API key. See:\n  /pi/docs/providers.md",
                    ),
                    "expired" => Some(
                        "Authentication failed for \"fake\". Credentials may have expired or network is unavailable. Run '/login fake' to re-authenticate.",
                    ),
                    _ => None,
                };
                if let Some(error) = refusal {
                    emit(&json!({ "id": command.get("id"), "type": "response",
                        "command": "prompt", "success": false, "error": error }));
                    return;
                }
                response(command, "prompt", &json!({ "disposition": "started" }));
                self.turn(&text, lines);
            }
            "steer" => emit(
                &json!({ "type": "response", "command": "steer", "success": false,
                "error": "Pi is not running a turn." }),
            ),
            other => emit(&json!({ "id": command.get("id"), "type": "response",
                "command": other, "success": false, "error": format!("Unknown command: {other}") })),
        }
    }

    fn model_object(&self) -> Value {
        json!({ "id": self.model, "name": self.model, "provider": self.provider,
            "reasoning": true })
    }

    fn save(&mut self, added: u64) {
        self.messages = self.messages.saturating_add(added);
        if let Some(id) = &self.session_id {
            let _written = std::fs::write(
                state_dir().join(format!("{id}.history")),
                self.messages.to_string(),
            );
        }
    }

    fn user(&mut self, text: &str) {
        let message = json!({ "role": "user", "content": [{ "type": "text", "text": text }],
            "timestamp": 1 });
        emit(&json!({ "type": "message_start", "message": message }));
        emit(&json!({ "type": "message_end", "message": message }));
        self.save(1);
    }

    fn assistant_start(&self) {
        emit(
            &json!({ "type": "message_start", "message": { "role": "assistant", "content": [],
            "provider": self.provider, "model": self.model, "usage": zero_usage(),
            "stopReason": "pending" } }),
        );
    }

    fn assistant_end(&mut self, content: &Value, stop: &str, error: Option<&str>) -> Value {
        let mut message = json!({ "role": "assistant", "content": content,
            "provider": self.provider, "model": self.model, "usage": usage(),
            "stopReason": stop, "thinkingLevel": self.thinking });
        if let (Value::Object(map), Some(error)) = (&mut message, error) {
            let _error = map.insert("errorMessage".to_owned(), json!(error));
        }
        emit(&json!({ "type": "message_end", "message": message }));
        self.save(1);
        message
    }

    /// An assistant message whose text streams in pieces.
    fn say(&mut self, text: &str) {
        self.say_in(text, text.split_inclusive(' '));
    }

    /// An assistant message streamed as `pieces`, which join to `text`.
    fn say_in<'p>(&mut self, text: &str, pieces: impl Iterator<Item = &'p str>) {
        self.assistant_start();
        update(&json!({ "type": "text_start", "contentIndex": 0 }));
        for piece in pieces {
            update(&json!({ "type": "text_delta", "contentIndex": 0, "delta": piece }));
        }
        update(&json!({ "type": "text_end", "contentIndex": 0, "content": text }));
        let message = self.assistant_end(&json!([{ "type": "text", "text": text }]), "stop", None);
        emit(&json!({ "type": "turn_end", "message": message, "toolResults": [] }));
    }

    /// An assistant message that calls one tool; returns the call's id.
    fn call(&mut self, name: &str, arguments: &Value) -> String {
        self.sequence = self.sequence.saturating_add(1);
        let id = format!(
            "call_{}_{}|fc_{}",
            std::process::id(),
            self.sequence,
            self.messages
        );
        self.assistant_start();
        update(&json!({ "type": "toolcall_start", "contentIndex": 0, "id": id, "toolName": name }));
        update(&json!({ "type": "toolcall_delta", "contentIndex": 0, "delta": "{" }));
        let call = json!({ "type": "toolCall", "id": id, "name": name, "arguments": arguments });
        update(&json!({ "type": "toolcall_end", "contentIndex": 0, "toolCall": call }));
        let _message = self.assistant_end(&json!([call]), "toolUse", None);
        emit(
            &json!({ "type": "tool_execution_start", "toolCallId": id, "toolName": name,
            "args": arguments }),
        );
        id
    }

    /// The tool's result, as Pi reports it. A call that never ran has no duration.
    fn result(&mut self, id: &str, name: &str, text: &str, error: bool, ran: bool, extra: &Value) {
        let mut result = json!({ "content": [{ "type": "text", "text": text }], "details": {} });
        if let (Value::Object(map), Value::Object(extra)) = (&mut result, extra) {
            map.extend(extra.clone());
        }
        let mut end = json!({ "type": "tool_execution_end", "toolCallId": id, "toolName": name,
            "result": result, "isError": error });
        if let (Value::Object(map), true) = (&mut end, ran) {
            let _duration = map.insert("durationMs".to_owned(), json!(3));
        }
        emit(&end);
        let message = json!({ "role": "toolResult", "toolCallId": id, "toolName": name,
            "content": [{ "type": "text", "text": text }], "isError": error });
        emit(&json!({ "type": "message_start", "message": message }));
        emit(&json!({ "type": "message_end", "message": message }));
        emit(&json!({ "type": "turn_end", "message": {}, "toolResults": [message] }));
        emit(&json!({ "type": "turn_start" }));
        self.save(1);
    }

    /// Asks MergeTray, as the extension does; true if the person allowed it.
    fn ask(id: &str, name: &str, input: &Value, lines: &mut impl Iterator<Item = String>) -> bool {
        let request_id = format!("ui-{id}");
        emit(
            &json!({ "type": "extension_ui_request", "id": request_id, "method": "confirm",
            "title": APPROVAL,
            "message": json!({ "toolCallId": id, "toolName": name, "input": input }).to_string() }),
        );
        Self::ui_answer(&request_id, lines)
            .get("confirmed")
            .and_then(Value::as_bool)
            == Some(true)
    }

    fn ui_answer(request_id: &str, lines: &mut impl Iterator<Item = String>) -> Value {
        let Some(line) = lines.next() else {
            std::process::exit(0);
        };
        let answer: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if answer.get("type").and_then(Value::as_str) != Some("extension_ui_response")
            || answer.get("id").and_then(Value::as_str) != Some(request_id)
        {
            fail_process(
                &format!("expected the answer to {request_id}, got {line}"),
                4,
            );
        }
        answer
    }

    fn question(&mut self, method: &str, lines: &mut impl Iterator<Item = String>) {
        let options = (method == "select").then_some(["Blue", "Green"]);
        emit(&json!({
            "type": "extension_ui_request", "id": "ui-question", "method": method,
            "title": "Which color?", "options": options,
        }));
        let answer = Self::ui_answer("ui-question", lines);
        self.say(
            answer
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("No answer"),
        );
    }

    fn run(&mut self, command: &str) {
        let input = json!({ "command": command });
        let id = self.call("bash", &input);
        #[expect(
            clippy::disallowed_methods,
            reason = "Simulate a Pi tool in the fake agent process group"
        )]
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", command])
            .output()
            .unwrap_or_else(|error| fail_process(&error.to_string(), 4));
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let shown = if stdout.is_empty() {
            format!("ran {command}")
        } else {
            stdout.clone()
        };
        let code = output.status.code().unwrap_or(-1);
        self.result(
            &id,
            "bash",
            &shown,
            code != 0,
            true,
            &json!({ "structuredContent": { "output": shown, "truncated": false,
                "exit_code": code, "wall_time_seconds": 0 } }),
        );
        self.say(&format!("Ran {command}"));
    }

    fn write_file(&mut self, verb: &str, rest: &str, lines: &mut impl Iterator<Item = String>) {
        let outside = verb == "outside";
        let path = if outside {
            rest.to_owned()
        } else {
            format!("{}/{rest}", self.cwd)
        };
        let content = "written by fake pi\n";
        let (name, input) = if verb == "edit" {
            (
                "edit",
                json!({ "path": rest, "edits": [{ "oldText": "", "newText": content }] }),
            )
        } else {
            ("write", json!({ "path": path, "content": content }))
        };
        let id = self.call(name, &input);
        if outside && !Self::ask(&id, name, &input, lines) {
            self.result(&id, name, DECLINED, true, false, &Value::Null);
            self.say("I couldn't write it");
            return;
        }
        if let Some(parent) = Path::new(&path).parent() {
            let _created = std::fs::create_dir_all(parent);
        }
        let _written = std::fs::write(&path, content);
        let details = if verb == "edit" {
            json!({ "details": { "diff": "+1 written by fake pi",
                "patch": format!("--- a/{rest}\n+++ b/{rest}\n@@ -0,0 +1,1 @@\n+written by fake pi\n") } })
        } else {
            Value::Null
        };
        self.result(&id, name, &format!("Wrote {path}"), false, true, &details);
        self.say(&format!(
            "{} {rest}",
            if verb == "edit" { "Edited" } else { "Wrote" }
        ));
    }

    /// Waits for the gate file, then runs its command if it's `run <command>`.
    fn wait_turn(&mut self, rest: &str) {
        let gate = rest.lines().next().unwrap_or_default();
        while !Path::new(gate).exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let script = std::fs::read_to_string(gate).unwrap_or_default();
        match script.strip_prefix("run ") {
            Some(command) => self.run(command),
            None => self.say("ok"),
        }
    }

    fn steer_turn(&mut self, lines: &mut impl Iterator<Item = String>) {
        let id = self.call("read", &json!({ "path": "slow.txt" }));
        let Some(line) = lines.next() else {
            std::process::exit(0);
        };
        let command: Value = serde_json::from_str(&line)
            .unwrap_or_else(|_| fail_process("invalid steering command", 4));
        if command.get("type").and_then(Value::as_str) != Some("steer") {
            fail_process(&format!("expected steer, got {line}"), 4);
        }
        let message = command
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_else(|| fail_process("missing steering text", 4))
            .to_owned();
        response(&command, "steer", &json!({ "disposition": "queued" }));
        self.result(&id, "read", "slow contents", false, true, &Value::Null);
        self.user(&message);
        self.say(&message);
    }

    fn settle(aborted: bool) {
        emit(&json!({ "type": "agent_end", "messages": [], "willRetry": false }));
        emit(&json!({ "type": "agent_settled", "aborted": aborted }));
    }

    fn turn(&mut self, text: &str, lines: &mut impl Iterator<Item = String>) {
        emit(&json!({ "type": "agent_start" }));
        emit(&json!({ "type": "turn_start" }));
        self.user(text);
        let scripted = speak::script(text)
            .split_once("\n\nReturn only a single JSON object matching this JSON Schema")
            .map_or(speak::script(text), |(prefix, _)| prefix);
        if scripted.contains("Draft a pull request for this branch") {
            let draft = json!({
                "title": "Prepared pull request",
                "body": "## Summary\nPrepared with repository guidance.\n\n## Testing\n- Ran repository checks."
            });
            self.say(&draft.to_string());
            Self::settle(false);
            return;
        }
        let (verb, rest) = scripted.split_once(' ').unwrap_or((scripted, ""));
        match verb {
            "reply" => self.say(rest),
            "speak" => {
                let (text, deltas) = speak::answer(rest);
                self.say_in(&text, deltas.iter().map(String::as_str));
            }
            "question" => self.question(rest, lines),
            "think" => {
                self.assistant_start();
                update(&json!({ "type": "thinking_start", "contentIndex": 0 }));
                update(&json!({ "type": "thinking_delta", "contentIndex": 0, "delta": rest }));
                update(&json!({ "type": "thinking_end", "contentIndex": 0, "content": rest }));
                update(&json!({ "type": "text_start", "contentIndex": 1 }));
                update(
                    &json!({ "type": "text_delta", "contentIndex": 1, "delta": "Thought it through" }),
                );
                let message = self.assistant_end(
                    &json!([{ "type": "thinking", "thinking": rest },
                        { "type": "text", "text": "Thought it through" }]),
                    "stop",
                    None,
                );
                emit(&json!({ "type": "turn_end", "message": message, "toolResults": [] }));
            }
            "run" => self.run(rest),
            "edit" | "create" | "outside" => self.write_file(verb, rest, lines),
            "deny" => {
                let id = self.call("bash", &json!({ "command": rest }));
                self.result(
                    &id,
                    "bash",
                    "Blocked by a permission gate",
                    true,
                    false,
                    &Value::Null,
                );
                self.say("I couldn't run it");
            }
            "fail" => {
                self.assistant_start();
                let message =
                    self.assistant_end(&json!([]), "error", Some("Provider error: 529 overloaded"));
                emit(&json!({ "type": "turn_end", "message": message, "toolResults": [] }));
            }
            "retry" => {
                self.assistant_start();
                let _failed =
                    self.assistant_end(&json!([]), "error", Some("Provider error: 529 overloaded"));
                emit(
                    &json!({ "type": "auto_retry_start", "attempt": 1, "maxAttempts": 3,
                    "delayMs": 1, "errorMessage": "529 overloaded" }),
                );
                emit(&json!({ "type": "auto_retry_end", "success": true, "attempt": 1 }));
                self.say("Recovered");
            }
            "steer" => self.steer_turn(lines),
            "wait" => self.wait_turn(rest),
            "hang" => {
                let _id = self.call("read", &json!({ "path": "forever.txt" }));
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
            }
            "crash" => {
                let _id = self.call("bash", &json!({ "command": "make" }));
                fail_process("fake pi crashed", 3);
            }
            _ => self.say("ok"),
        }
        Self::settle(false);
    }
}
