//! Scripted Claude Code in print mode for MergeTray's tests.
//! Prompts arrive as stream-json on stdin; responses use the same format.

use std::io::Write;

use serde_json::json;

#[path = "support/speak.rs"]
mod speak;
#[path = "support/workflow_classifier.rs"]
mod workflow_classifier;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().map(String::as_str).collect::<Vec<_>>() == ["auth", "status"] {
        let _written = writeln!(
            std::io::stdout(),
            "{{\"loggedIn\":true,\"authMethod\":\"claude.ai\"}}"
        );
        return;
    }
    let mut session_id = String::new();
    let mut resume = false;
    let mut model = String::new();
    let mut stream_input = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--session-id" => session_id = rest.next().cloned().unwrap_or_default(),
            "--resume" => {
                resume = true;
                session_id = rest.next().cloned().unwrap_or_default();
            }
            "--model" => model = rest.next().cloned().unwrap_or_default(),
            "--input-format" => {
                stream_input = rest.next().is_some_and(|format| format == "stream-json");
            }
            _ => {}
        }
    }
    let resolved = match model.as_str() {
        "" => "claude-opus-9-1[1m]".to_owned(),
        alias if !alias.starts_with("claude-") => format!("claude-{alias}-9-1"),
        full => full.to_owned(),
    };
    if stream_input {
        let cwd = std::env::current_dir().map_or_default(|dir| dir.display().to_string());
        stream::run(&args, &session_id, resume, &resolved, &cwd);
    } else if args
        .windows(2)
        .any(|pair| pair == ["--output-format", "text"])
    {
        workflow_classifier::run(
            &args,
            &[
                &["--print"],
                &["--safe-mode"],
                &["--no-session-persistence"],
                &["--tools", ""],
                &["--strict-mcp-config"],
                &["--mcp-config", r#"{"mcpServers":{}}"#],
                &["--settings", r#"{"disableAllHooks":true}"#],
                &["--model", "claude-haiku-fixture"],
                &["--effort", "low"],
            ],
        );
    } else {
        let _written = writeln!(
            std::io::stdout().lock(),
            "{}",
            json!({ "type": "system", "subtype": "init", "model": resolved })
        );
    }
}

/// Headless mode: stream-json in and out, scripted by each prompt's text:
/// - `reply <text>`: streams `<text>` in pieces, then finishes with it
/// - `structured <json>`: checks the launch schema, scripts native output or its absence
/// - `subagents`: reports whether background tasks are disabled for this process
/// - `think <text>`: thinks `<text>` (a visible thinking block), then answers
/// - `run <command>`: runs a Bash command (described as `Run <command>`), then finishes
/// - `edit <path>`: writes the file (the Edit tool), then finishes
/// - `create <path>`: creates the file (the Write tool), then finishes
/// - `plan`: writes a to-do list (`TodoWrite`)
/// - `search <query>`: searches the web
/// - `ask <command>`: requests permission before running a Bash command
/// - `ask-tool <name>`: requests permission for another tool
/// - `question`: asks two questions with `AskUserQuestion` (one multi-select)
/// - `question-empty`/`question-duplicate`: `AskUserQuestion` with no questions,
///   or two with the same text; reports a refusal as an error tool result
/// - `cancel`: cancels a pending permission request
/// - `deny <command>`: a command blocked by the user's deny rules
/// - `fail`: the turn fails with an API error
/// - `steer`: waits for a mid-tool user message and finishes the same turn
/// - `monitor <gate>`: finishes turn 1 with an active background Monitor, then wakes up with an
///   autonomous turn once `<gate>` appears
/// - `monitor-ask <gate>`: finishes turn 1 with an active background Monitor, then wakes up with an
///   autonomous turn requesting approval for `touch autonomous.txt` once `<gate>` appears
/// - `hang`: starts a command and never finishes
/// - `tools-hang <path>`: reads `<path>`, looks up tools nine times (`ToolSearch`),
///   then hangs, as a Build turn opens
/// - `command-hang <description>`: starts a `Bash` command with `<description>` and never finishes
/// - `crash`: exits with an error on stderr in the middle of the turn
///
/// A resume of a conversation it has no history for fails like Claude Code
/// (`No conversation found…` on stderr, exit 1). Every result reports usage
/// for this process, restoring totals only on clean exit: each turn adds 1,000 input
/// tokens (600 from the cache) and 40 output tokens.
mod stream {
    use std::io::{BufRead, Write};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use serde_json::{Value, json};

    fn auto_memory_report(args: &[String]) -> String {
        let settings_flags: Vec<Value> = args
            .windows(2)
            .filter_map(|pair| {
                (pair.first().map(String::as_str) == Some("--settings"))
                    .then(|| pair.get(1).and_then(|raw| serde_json::from_str(raw).ok()))
                    .flatten()
            })
            .collect();
        let env_disabled = std::env::var("CLAUDE_CODE_DISABLE_AUTO_MEMORY").as_deref() == Ok("1");
        let settings_disabled = settings_flags
            .iter()
            .any(|s| s.get("autoMemoryEnabled") == Some(&json!(false)));
        json!({
            "settingsCount": settings_flags.len(),
            "settingsDisabled": settings_disabled,
            "envDisabled": env_disabled,
        })
        .to_string()
    }

    #[derive(Clone)]
    struct Headless {
        session_id: String,
        model: String,
        cwd: String,
        turns: Arc<AtomicU64>,
        usage_turns: Arc<AtomicU64>,
    }

    fn emit(message: &Value) {
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{message}")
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

    fn history_dir() -> std::path::PathBuf {
        std::env::var_os("MERGETRAY_FAKE_STATE_DIR")
            .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
            .join("mergetray-fake-claude")
    }

    pub(super) fn run(args: &[String], session_id: &str, resume: bool, model: &str, cwd: &str) {
        let dir = history_dir();
        let _created = std::fs::create_dir_all(&dir);
        if let Ok(mut launches) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{session_id}.launches.jsonl")))
        {
            let _written = writeln!(launches, "{}", json!(args));
        }
        let history = dir.join(format!("{session_id}.history"));
        if resume && !history.exists() {
            fail_process(
                &format!("No conversation found with session ID: {session_id}"),
                1,
            );
        }
        let turns = std::fs::read_to_string(&history)
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0);
        let _written = std::fs::write(&history, turns.to_string());
        let mut headless = Headless {
            session_id: session_id.to_owned(),
            model: model.to_owned(),
            cwd: cwd.to_owned(),
            turns: Arc::new(AtomicU64::new(turns)),
            usage_turns: Arc::new(AtomicU64::new(
                std::fs::read_to_string(dir.join(format!("{session_id}.usage")))
                    .ok()
                    .and_then(|text| text.parse().ok())
                    .unwrap_or(0),
            )),
        };
        let stdin = std::io::stdin();
        let mut lines = stdin.lock().lines().map_while(Result::ok);
        while let Some(line) = lines.next() {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.pointer("/request/subtype").and_then(Value::as_str) == Some("initialize") {
                emit(&json!({ "type": "control_response", "response": {
                    "subtype": "success", "request_id": message.get("request_id"),
                    "response": {
                        "commands": [{ "name": "review", "description": "Review changes" }],
                        "models": [
                            { "value": "default", "resolvedModel": "claude-opus-9-1[1m]", "displayName": "Default (recommended)" },
                            { "value": "fable", "resolvedModel": "claude-fable-9-1", "displayName": "Fable 9.1" },
                            { "value": "opus", "resolvedModel": "claude-opus-9-1", "displayName": "Opus 9.1" },
                            { "value": "sonnet", "resolvedModel": "claude-sonnet-9-1", "displayName": "Sonnet 9.1" },
                            { "value": "haiku", "resolvedModel": "claude-haiku-9-1", "displayName": "Haiku 9.1" },
                        ]
                    }
                } }));
                continue;
            }
            if message.pointer("/request/subtype").and_then(Value::as_str) == Some("get_usage") {
                emit(&json!({ "type": "control_response", "response": {
                    "subtype": "success", "request_id": message.get("request_id"),
                    "response": { "session": { "model_usage": headless.model_usage() } } } }));
                continue;
            }
            let text = message
                .pointer("/message/content/0/text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            headless.turn(&text, &mut lines, args);
        }
        let _written = std::fs::write(
            dir.join(format!("{session_id}.usage")),
            headless.usage_turns.load(Ordering::SeqCst).to_string(),
        );
    }

    impl Headless {
        fn next_turn(&self) {
            let _ = self.turns.fetch_add(1, Ordering::SeqCst);
            let _ = self.usage_turns.fetch_add(1, Ordering::SeqCst);
        }

        fn base(&self, mut message: Value) -> Value {
            if let Value::Object(map) = &mut message {
                let _session = map.insert("session_id".to_owned(), json!(self.session_id));
                let _parent = map
                    .entry("parent_tool_use_id".to_owned())
                    .or_insert(Value::Null);
            }
            message
        }

        fn id(&self, kind: &str, n: u32) -> String {
            format!(
                "{kind}-{}-{}-{n}",
                std::process::id(),
                self.turns.load(Ordering::SeqCst)
            )
        }

        fn assistant(&self, message_id: &str, block: &Value) {
            emit(&self.base(json!({ "type": "assistant",
                "message": { "id": message_id, "model": self.model, "role": "assistant",
                    "content": [block] } })));
        }

        /// A message whose text streams in pieces before it's complete.
        fn say(&self, text: &str, n: u32) {
            self.say_in(text, text.split_inclusive(' '), n);
        }

        /// A message streamed as `pieces`, which join to `text`.
        fn say_in<'p>(&self, text: &str, pieces: impl Iterator<Item = &'p str>, n: u32) {
            let message_id = self.id("msg", n);
            emit(&self.base(json!({ "type": "stream_event",
                "event": { "type": "message_start", "message": { "id": message_id } } })));
            for piece in pieces {
                emit(&self.base(json!({ "type": "stream_event", "event": {
                    "type": "content_block_delta", "index": 0,
                    "delta": { "type": "text_delta", "text": piece } } })));
            }
            self.assistant(&message_id, &json!({ "type": "text", "text": text }));
        }

        /// A message opening with a spoken line, the tags split across deltas.
        fn speak(&self, rest: &str) {
            let (text, deltas) = super::speak::answer(rest);
            self.say_in(&text, deltas.iter().map(String::as_str), 1);
        }

        fn tool(&self, name: &str, input: &Value, n: u32) -> String {
            let tool_id = self.id("toolu", n);
            self.assistant(
                &self.id("msg", n),
                &json!({ "type": "tool_use", "id": tool_id, "name": name, "input": input }),
            );
            tool_id
        }

        fn tool_result(
            &self,
            tool_id: &str,
            content: &(impl serde::Serialize + ?Sized),
            error: bool,
            details: &Value,
        ) {
            emit(&self.base(json!({ "type": "user",
                "message": { "role": "user", "content": [{ "type": "tool_result",
                    "tool_use_id": tool_id, "content": content, "is_error": error }] },
                "tool_use_result": details })));
        }

        fn result(&self, error: Option<&str>, denials: &Value) {
            self.finish(json!({ "type": "result",
                "subtype": "success", "is_error": error.is_some(),
                "result": error.unwrap_or("done"), "permission_denials": denials,
                "modelUsage": self.model_usage() }));
        }

        fn finish(&self, message: Value) {
            let _written = std::fs::write(
                history_dir().join(format!("{}.history", self.session_id)),
                self.turns.load(Ordering::SeqCst).to_string(),
            );
            emit(&self.base(message));
        }

        fn structured_turn(&self, script: &str, args: &[String]) {
            let script: Value = serde_json::from_str(script)
                .unwrap_or_else(|_| fail_process("invalid structured script", 4));
            let schema = args
                .windows(2)
                .find(|pair| pair.first().is_some_and(|arg| arg == "--json-schema"))
                .and_then(|pair| pair.get(1))
                .and_then(|schema| serde_json::from_str::<Value>(schema).ok());
            if schema.as_ref() != script.get("schema") {
                fail_process("missing or incorrect output schema", 4);
            }
            // Neither transcript JSON nor StructuredOutput tool input is the task result.
            self.say(r#"{"ok":true}"#, 1);
            let _tool = self.tool("StructuredOutput", &json!({"ok": true}), 2);
            if script.get("status").and_then(Value::as_str) == Some("hang") {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(60));
                }
            }
            let failed = script.get("status").and_then(Value::as_str) == Some("failed");
            let mut result = json!({"type": "result", "subtype": "success", "is_error": failed,
                "result": r#"{"ok":true}"#, "modelUsage": self.model_usage()});
            if let (Some(output), Some(fields)) = (script.get("output"), result.as_object_mut()) {
                let _previous = fields.insert("structured_output".to_owned(), output.clone());
            }
            self.finish(result);
            // A duplicate result must not replace an already settled result.
            self.finish(
                json!({"type": "result", "subtype": "success", "is_error": false,
                "structured_output": {"ok": false}, "modelUsage": self.model_usage()}),
            );
        }

        fn model_usage(&self) -> Value {
            let model = self.model.split('[').next().unwrap_or_default();
            let usage_turns = self.usage_turns.load(Ordering::SeqCst);
            json!({ model: {
                "inputTokens": 100 * usage_turns, "cacheCreationInputTokens": 300 * usage_turns,
                "cacheReadInputTokens": 600 * usage_turns, "outputTokens": 40 * usage_turns,
                "thinkingTokens": 0 } })
        }

        /// Like Claude Code, a tool left out of `--tools` doesn't exist: the
        /// call fails and the turn ends.
        fn offered(&self, args: &[String], name: &str, tool: &str) -> bool {
            let offered = args
                .iter()
                .position(|arg| arg == "--tools")
                .and_then(|at| args.get(at + 1))
                .is_none_or(|tools| {
                    name.starts_with("mcp__") || tools.split(',').any(|tool| tool == name)
                });
            if !offered {
                self.tool_result(
                    tool,
                    &format!("No such tool available: {name}"),
                    true,
                    &Value::Null,
                );
                self.say("I couldn't run it", 2);
                self.result(None, &json!([]));
            }
            offered
        }

        fn permission_turn(
            &self,
            verb: &str,
            rest: &str,
            lines: &mut impl Iterator<Item = String>,
            args: &[String],
        ) {
            if verb.starts_with("question") {
                return self.question_turn(verb, lines);
            }
            let (name, input) = match verb {
                "cover-review" => (
                    "mcp__mergetray__report_review_coverage",
                    json!({"paths":["review.ts"],"complete":true}),
                ),
                "ask-tool" => (rest, json!({"url":"https://example.com"})),
                _ => ("Bash", json!({"command":rest})),
            };
            let tool = self.tool(name, &input, 1);
            if !self.offered(args, name, &tool) {
                return;
            }
            let request_id = self.id("permission", 1);
            let can_prompt = args
                .windows(2)
                .any(|pair| pair == ["--permission-prompt-tool", "stdio"])
                && !args
                    .windows(2)
                    .any(|pair| pair == ["--permission-prompts", "none"]);
            let mut denials = json!([]);
            let mut response = json!({ "behavior": "deny" });
            if can_prompt {
                emit(
                    &json!({ "type": "control_request", "request_id": request_id,
                            "request": { "subtype": "can_use_tool", "tool_name": name,
                                "input": input, "tool_use_id": tool,
                                "decision_reason": "This tool requires permission." } }),
                );
                if verb == "cancel" {
                    emit(&json!({ "type": "control_cancel_request", "request_id": request_id }));
                    self.result(None, &denials);
                    return;
                }
                let Some(line) = lines.next() else {
                    return;
                };
                let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                if message.get("type").and_then(Value::as_str) != Some("control_response")
                    || message
                        .pointer("/response/request_id")
                        .and_then(Value::as_str)
                        != Some(request_id.as_str())
                {
                    fail_process("invalid permission response", 4);
                }
                response = message
                    .pointer("/response/response")
                    .cloned()
                    .unwrap_or(Value::Null);
                let _written = std::fs::write(
                    history_dir().join(format!("{}.permission.json", self.session_id)),
                    response.to_string(),
                );
            }
            let allowed = response.get("behavior").and_then(Value::as_str) == Some("allow");
            let command = Self::updated_command(&response, name, rest, &input, allowed);
            let output = if allowed && name == "Bash" {
                #[expect(
                    clippy::disallowed_methods,
                    reason = "Simulate a Claude tool in the fake agent process group"
                )]
                let output = std::process::Command::new("/bin/sh")
                    .args(["-c", &command])
                    .output()
                    .unwrap_or_else(|error| fail_process(&error.to_string(), 4));
                String::from_utf8_lossy(&output.stdout).into_owned()
            } else if allowed {
                "ok".to_owned()
            } else {
                "Permission to use this tool has been denied.".to_owned()
            };
            self.tool_result(
                &tool,
                &output,
                !allowed,
                &json!({ "stdout": output, "stderr": "" }),
            );
            if !allowed {
                denials = json!([{ "tool_name": name, "tool_use_id": tool, "tool_input": input }]);
            }
            self.say(
                if allowed {
                    "Ran it"
                } else {
                    "I couldn't run it"
                },
                2,
            );
            if allowed && verb == "cover-review" {
                let gate = rest.lines().next().unwrap_or_default();
                while !std::path::Path::new(gate).exists() {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            self.result(None, &denials);
        }

        /// The command Claude Code runs: what the answer's `updatedInput`
        /// says. Only a command, its timeout, and running in the background
        /// may be rewritten (MergeTray's sandbox wraps it, in the foreground);
        /// anything else fails the fake.
        fn updated_command(
            response: &Value,
            name: &str,
            rest: &str,
            input: &Value,
            allowed: bool,
        ) -> String {
            let updated = response.get("updatedInput").cloned().unwrap_or_default();
            let command = updated
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or(rest)
                .to_owned();
            let mut unchanged = updated;
            if let (Some(unchanged), true) = (unchanged.as_object_mut(), name == "Bash") {
                let _command = unchanged.insert("command".to_owned(), json!(rest));
                let _background = unchanged.remove("run_in_background");
                let _timeout = match input.get("timeout") {
                    Some(timeout) => unchanged.insert("timeout".to_owned(), timeout.clone()),
                    None => unchanged.remove("timeout"),
                };
            }
            if allowed && unchanged != *input {
                fail_process("permission response changed tool input", 4);
            }
            command
        }

        /// `question`: `AskUserQuestion`, answered through `can_use_tool` like
        /// recorded Claude Code: allow, with `answers` added to the input.
        fn question_turn(&self, verb: &str, lines: &mut impl Iterator<Item = String>) {
            let color = json!({ "question": "Which color do you prefer?", "header": "Color",
                "multiSelect": false,
                "options": [{ "label": "Red", "description": "The color red" },
                            { "label": "Blue", "description": "The color blue" }] });
            let input = match verb {
                "question-empty" => json!({ "questions": [] }),
                "question-duplicate" => json!({ "questions": [color, color] }),
                _ => json!({ "questions": [color,
                    { "question": "Which toppings?", "header": "Toppings", "multiSelect": true,
                      "options": [{ "label": "Cheese", "description": "Melted" },
                                  { "label": "Olives", "description": "Black olives" }] }
                ] }),
            };
            let tool = self.tool("AskUserQuestion", &input, 1);
            let request_id = self.id("permission", 1);
            emit(
                &json!({ "type": "control_request", "request_id": request_id,
                "request": { "subtype": "can_use_tool", "tool_name": "AskUserQuestion",
                    "display_name": "AskUserQuestion", "input": input, "tool_use_id": tool,
                    "requires_user_interaction": true } }),
            );
            let Some(line) = lines.next() else {
                return;
            };
            let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if message
                .pointer("/response/request_id")
                .and_then(Value::as_str)
                != Some(request_id.as_str())
            {
                fail_process("invalid question response", 4);
            }
            let response = message
                .pointer("/response/response")
                .cloned()
                .unwrap_or(Value::Null);
            let _written = std::fs::write(
                history_dir().join(format!("{}.permission.json", self.session_id)),
                response.to_string(),
            );
            if message.pointer("/response/subtype").and_then(Value::as_str) == Some("error") {
                let error = message
                    .pointer("/response/error")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let _written = std::fs::write(
                    history_dir().join(format!("{}.permission.json", self.session_id)),
                    message
                        .get("response")
                        .cloned()
                        .unwrap_or(Value::Null)
                        .to_string(),
                );
                self.tool_result(&tool, error, true, &json!({}));
                self.say("I couldn't ask", 2);
                self.result(None, &json!([]));
                return;
            }
            if response.pointer("/updatedInput/questions") != input.get("questions") {
                fail_process("question response changed the questions", 4);
            }
            let answers = response
                .pointer("/updatedInput/answers")
                .and_then(Value::as_object)
                .map_or_else(
                    || fail_process("question response has no answers", 4),
                    |answers| {
                        answers
                            .iter()
                            .map(|(question, answer)| {
                                format!(
                                    "\"{question}\"=\"{}\"",
                                    answer.as_str().unwrap_or_default()
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    },
                );
            let output = format!("Your questions have been answered: {answers}.");
            self.tool_result(&tool, &output, false, &json!({}));
            self.say(&format!("You answered {answers}"), 2);
            self.result(None, &json!([]));
        }

        /// `edit`/`create <path>`: write the file through the Edit or Write tool.
        fn edit_turn(&mut self, verb: &str, rest: &str) {
            let path = format!("{}/{rest}", self.cwd);
            let created = verb == "create";
            let _written = std::fs::write(&path, "written by fake claude\n");
            let tool = self.tool(
            if created { "Write" } else { "Edit" },
            &if created {
                json!({ "file_path": path, "content": "written by fake claude\n" })
            } else {
                json!({ "file_path": path, "old_string": "", "new_string": "written by fake claude\n" })
            },
            1,
        );
            self.tool_result(
                &tool,
                "ok",
                false,
                &json!({ "type": if created { "create" } else { "update" }, "filePath": path,
                "structuredPatch": [{ "oldStart": 1, "oldLines": 0, "newStart": 1, "newLines": 1,
                    "lines": ["+written by fake claude"] }] }),
            );
            self.say(&format!("Edited {rest}"), 2);
        }

        fn quota_rejected(&self, denials: &Value) {
            emit(&json!({ "type": "rate_limit_event", "rate_limit_info": {
                "status": "rejected", "resetsAt": 1_800_000_060
            }}));
            self.result(Some("Usage limit reached"), denials);
        }

        fn hang_turn(&self) -> ! {
            let _tool = self.tool("Bash", &json!({ "command": "sleep forever" }), 1);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }

        fn tools_hang_turn(&self, path: &str) -> ! {
            let read = self.tool("Read", &json!({ "file_path": path }), 1);
            self.tool_result(&read, "fn main() {}", false, &json!({}));
            for n in 2..11 {
                let search = self.tool("ToolSearch", &json!({ "query": "select:Read" }), n);
                self.tool_result(&search, "Read", false, &json!({}));
            }
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }

        fn command_hang_turn(&self, description: &str) -> ! {
            let _tool = self.tool(
                "Bash",
                &json!({ "command": "cargo test -p mergetray-core", "description": description }),
                1,
            );
            loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }

        /// Waits for the gate file, then runs its command if it's `run <command>`.
        fn wait_turn(&self, rest: &str) {
            let gate = rest.lines().next().unwrap_or_default();
            while !std::path::Path::new(gate).exists() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let script = std::fs::read_to_string(gate).unwrap_or_default();
            match script.strip_prefix("run ") {
                Some(command) => self.run_turn(command),
                None => self.say("ok", 1),
            }
            self.result(None, &json!([]));
        }

        fn suggest_turn(&self, rest: &str, args: &[String], denials: &Value) {
            self.say("Done", 1);
            self.result(None, denials);
            if args.iter().any(|arg| arg == "--prompt-suggestions") {
                emit(&json!({
                    "type": "prompt_suggestion",
                    "suggestion": rest,
                    "uuid": self.id("suggestion", 1),
                    "session_id": self.session_id,
                }));
            }
        }

        /// Runs `command` through Bash, described the way Claude Code describes it.
        fn run_turn(&self, command: &str) {
            let tool = self.tool(
                "Bash",
                &json!({ "command": command, "description": format!("Run {command}") }),
                1,
            );
            let output = format!("ran {command}");
            self.tool_result(
                &tool,
                &output,
                false,
                &json!({ "stdout": output, "stderr": "" }),
            );
            self.say(&format!("Ran {command}"), 2);
        }

        fn screenshot_turn(&self) {
            let tool = self.tool("mcp__browser__screenshot", &json!({}), 1);
            self.tool_result(&tool, &json!([
                {"type":"text", "text":"Captured"},
                {"type":"image", "source":{"type":"base64","media_type":"image/png","data":"c2hvdA=="}},
                {"type":"image", "source":{"type":"url","url":"https://example.com/shot.png"}}
            ]), false, &json!({}));
            self.say("Done", 2);
        }

        fn start_monitor(&self) -> String {
            let tool = self.tool(
                "Monitor",
                &json!({ "command": "watch deploy", "description": "Watch deploy" }),
                1,
            );
            emit(&self.base(json!({
                "type": "system",
                "subtype": "background_tasks_changed",
                "tasks": [{ "task_id": "bg1", "task_type": "local_bash", "description": "Watch deploy" }]
            })));
            emit(&self.base(json!({
                "type": "system",
                "subtype": "task_started",
                "task_id": "bg1",
                "tool_use_id": tool,
                "description": "Watch deploy",
                "is_backgrounded": true,
                "task_type": "local_bash"
            })));
            self.tool_result(&tool, "Monitor started (task bg1)", false, &json!({}));
            self.say("Watching the deploy", 2);
            self.result(None, &json!([]));
            tool
        }

        fn emit_monitor_wakeup(&self, tool: &str) {
            emit(&self.base(json!({
                "type": "system",
                "subtype": "task_notification",
                "task_id": "bg1",
                "tool_use_id": tool,
                "status": "completed",
                "summary": "Monitor \"Watch deploy\" stream ended",
                "duration_ms": 2000
            })));
            emit(&self.base(json!({
                "type": "system",
                "subtype": "background_tasks_changed",
                "tasks": []
            })));
            self.next_turn();
            emit(&self.base(json!({
                "type": "system",
                "subtype": "init",
                "model": self.model,
                "cwd": self.cwd,
                "permissionMode": "acceptEdits",
                "mcp_servers": [{ "name": "mergetray", "status": "connected" }]
            })));
        }

        fn monitor_turn(&self, rest: &str) {
            let gate = rest.lines().next().unwrap_or_default().to_owned();
            let tool = self.start_monitor();
            let worker = self.clone();
            let _thread = std::thread::spawn(move || {
                while !std::path::Path::new(&gate).exists() {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                worker.emit_monitor_wakeup(&tool);
                worker.say("Checking the deploy directly.", 1);
                let bash = worker.tool(
                    "Bash",
                    &json!({ "command": "echo deployed", "description": "Check deploy" }),
                    2,
                );
                worker.tool_result(
                    &bash,
                    "deployed",
                    false,
                    &json!({ "stdout": "deployed", "stderr": "" }),
                );
                worker.say("Both deploys succeeded.", 3);
                worker.result(None, &json!([]));
            });
        }

        fn monitor_ask_turn(
            &self,
            rest: &str,
            lines: &mut impl Iterator<Item = String>,
            args: &[String],
        ) {
            let gate = rest.lines().next().unwrap_or_default();
            let tool = self.start_monitor();
            while !std::path::Path::new(gate).exists() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            self.emit_monitor_wakeup(&tool);
            self.permission_turn("ask", "touch autonomous.txt", lines, args);
        }

        fn turn(&mut self, text: &str, lines: &mut impl Iterator<Item = String>, args: &[String]) {
            let text = super::speak::script(text);
            self.next_turn();
            emit(&self.base(json!({ "type": "system", "subtype": "init",
                "model": self.model, "cwd": self.cwd, "permissionMode": "acceptEdits",
                "mcp_servers": [{ "name": "mergetray", "status": if text == "mcp-failed" { "failed" } else { "connected" } }] })));
            let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
            let mut denials = json!([]);
            match verb {
                "reply" => self.say(rest, 1),
                "speak" => self.speak(rest),
                "suggest" => return self.suggest_turn(rest, args, &denials),
                "structured" => return self.structured_turn(rest, args),
                "subagents" => self.say(
                    if std::env::var("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS").as_deref() == Ok("1") {
                        "Subagents finish before the turn ends"
                    } else {
                        "Subagents may outlive the turn"
                    },
                    1,
                ),
                "auto-memory" => self.say(&auto_memory_report(args), 1),
                "think" => {
                    self.assistant(
                        &self.id("msg", 1),
                        &json!({ "type": "thinking", "thinking": rest }),
                    );
                    self.say("Thought it through", 2);
                }
                "screenshot" => self.screenshot_turn(),
                "run" => self.run_turn(rest),
                "edit" | "create" => self.edit_turn(verb, rest),
                "plan" => {
                    let tool = self.tool(
                        "TodoWrite",
                        &json!({ "todos": [{ "content": "Look", "status": "completed" },
                            { "content": "Fix", "status": "in_progress" }] }),
                        1,
                    );
                    self.tool_result(&tool, "Todos updated", false, &json!({}));
                    self.say("Planned", 2);
                }
                "search" => {
                    let tool = self.tool("WebSearch", &json!({ "query": rest }), 1);
                    self.tool_result(&tool, "results", false, &json!({}));
                    self.say("Searched", 2);
                }
                "ask" | "ask-tool" | "cover-review" | "cancel" | "question" | "question-empty"
                | "question-duplicate" => {
                    self.permission_turn(verb, rest, lines, args);
                    return;
                }
                "deny" => {
                    let input = json!({ "command": rest });
                    let tool = self.tool("Bash", &input, 1);
                    self.tool_result(
                        &tool,
                        "Permission to use Bash has been denied.",
                        true,
                        &Value::Null,
                    );
                    denials =
                        json!([{ "tool_name": "Bash", "tool_use_id": tool, "tool_input": input }]);
                    self.say("I couldn't run it", 2);
                }
                "quota" => {
                    self.quota_rejected(&denials);
                    return;
                }
                "fail" => return self.result(Some("API Error: 529 overloaded"), &denials),
                "steer" => {
                    // Recorded Claude traffic folds a mid-tool user message into one result.
                    let tool = self.tool("Bash", &json!({ "command": "sleep 5" }), 1);
                    let Some(line) = lines.next() else { return };
                    let message: Value = serde_json::from_str(&line)
                        .unwrap_or_else(|_| fail_process("invalid steering message", 4));
                    let text = message
                        .pointer("/message/content/0/text")
                        .and_then(Value::as_str)
                        .unwrap_or_else(|| fail_process("missing steering text", 4));
                    self.tool_result(&tool, "finished", false, &json!({}));
                    self.say(text, 2);
                }
                "monitor" => return self.monitor_turn(rest),
                "monitor-ask" => return self.monitor_ask_turn(rest, lines, args),
                "wait" => self.wait_turn(rest),
                "hang" => self.hang_turn(),
                "tools-hang" => self.tools_hang_turn(rest),
                "command-hang" => self.command_hang_turn(rest),
                "crash" => {
                    let _tool = self.tool("Bash", &json!({ "command": "make" }), 1);
                    fail_process("fake claude crashed", 3);
                }
                _ => self.say("ok", 1),
            }
            self.result(None, &denials);
        }
    }
}
