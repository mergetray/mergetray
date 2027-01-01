//! A scripted stand-in for `codex app-server`, used only by MergeTray's tests.
//!
//! It speaks the same newline-delimited JSON-RPC and decides what to do from
//! the text of each turn:
//! - `reply <text>`: answers with `<text>` (streamed as two deltas)
//! - `speak <line> | <text>`: answers with a `<spoken>` line, the tags split
//!   across deltas; `speak_hang` streams it and then works until interrupted
//! - `run <command>`: asks for approval, then runs or declines the command
//! - `run_hang <command>`: starts a command (`item/started`) and hangs without completing it
//! - `edit <path>`: reports a file change
//! - `ask`: asks a mid-turn question and reports the answer
//! - `hang`: works until interrupted
//! - `await <path>`: waits for a file containing the next script for this turn
//! - `fail`: the turn fails
//! - `reject_turn`: rejects turn/start without starting a turn
//! - `unauthorized`: the turn fails because the sign-in was rejected
//! - `signed_out`: the turn fails because nobody has signed in
//! - `crash`: the process exits
//! - `crash_with_child`: the process exits while its child holds stdout open
//!
//! Each answer uses 1,000 input tokens (400 cached) and 50 output tokens (10
//! reasoning), reported as the thread's running total. Totals start from zero
//! in each process, as a resumed thread's do.
//!
//! The script is the turn's last text input; earlier inputs are context. A
//! spoken turn's `<voice-turn>` note is skipped.
//!
//! Threads persist as files under `$TMPDIR/mergetray-fake-codex/`, so a new
//! process can resume them; deleting a file makes resume fail. The params of
//! each `thread/start` are saved there too, for assertions.
//!
//! Like Codex, `thread/start` and `thread/resume` start the thread's
//! `mcp_servers.mergetray` server, when its control socket exists, and list
//! its tools before answering. The reply is saved as `<thread>.tools.json`.
//!
//! A thread is loaded by `thread/start` or `thread/resume`, and a turn on a
//! thread that isn't loaded fails. `thread/unsubscribe` unloads it at once
//! and sends `thread/closed` (the real Codex waits about a minute).

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::PathBuf;

#[path = "support/speak.rs"]
mod speak;

use serde_json::{Value, json};

fn crash_with_child() -> ! {
    #[expect(
        clippy::disallowed_methods,
        reason = "The fake child must inherit the app server's group and stdout"
    )]
    let _child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap_or_else(|_| std::process::exit(4));
    std::process::exit(3);
}

/// The sandbox a thread starts or resumes with, as the app server reports it.
fn sandbox(params: &Value) -> Value {
    let kind = if params.get("sandbox").and_then(Value::as_str) == Some("read-only") {
        "readOnly"
    } else {
        "workspaceWrite"
    };
    if kind == "readOnly" {
        return json!({ "type": kind, "networkAccess": false });
    }
    // As the app server does, report what the thread was configured with.
    let config = |name: &str| {
        params
            .get("config")
            .and_then(|config| config.get(format!("sandbox_workspace_write.{name}")))
            .cloned()
    };
    json!({
        "type": kind,
        "networkAccess": config("network_access").unwrap_or(json!(true)),
        "writableRoots": config("writable_roots").unwrap_or(json!([])),
    })
}

fn state_dir() -> PathBuf {
    std::env::var_os("MERGETRAY_FAKE_STATE_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("mergetray-fake-codex")
}

/// Lists the MergeTray server's tools while the thread starts, as Codex does
/// before the session is recorded.
#[expect(
    clippy::disallowed_methods,
    reason = "The fake starts the thread's MCP server as Codex would"
)]
fn list_mergetray_tools(params: &Value, thread: &str) {
    let Some(server) = params
        .get("config")
        .and_then(|config| config.get("mcp_servers.mergetray"))
    else {
        return;
    };
    let Some(program) = server.get("command").and_then(Value::as_str) else {
        return;
    };
    let env = server
        .get("env")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let listening = env
        .get("MERGETRAY_CONTROL_SOCKET")
        .and_then(Value::as_str)
        .is_some_and(|socket| std::path::Path::new(socket).exists());
    if !listening {
        return;
    }
    let mut command = std::process::Command::new(program);
    let args = server.get("args").and_then(Value::as_array);
    for arg in args.into_iter().flatten().filter_map(Value::as_str) {
        let _arg = command.arg(arg);
    }
    for (key, value) in &env {
        if let Some(value) = value.as_str() {
            let _env = command.env(key, value);
        }
    }
    let Ok(mut child) = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let _written = writeln!(stdin, "{request}");
    }
    if let Ok(output) = child.wait_with_output() {
        let _saved = std::fs::write(
            state_dir().join(format!("{thread}.tools.json")),
            output.stdout,
        );
    }
}

struct Server {
    out: std::io::Stdout,
    next: u64,
    /// Server request id → (thread id, turn id, command) awaiting approval.
    approvals: HashMap<String, (String, String, String)>,
    /// Turns waiting to be interrupted: thread id → turn id.
    hanging: HashMap<String, String>,
    /// Each thread's current model and effort, as Codex would report them.
    settings: HashMap<String, (String, String)>,
    /// Request id of the unsupported request we sent, and its turn.
    asked: HashMap<String, (String, String)>,
    /// Each thread's answers so far, for its token totals.
    answers: HashMap<String, i64>,
    /// Threads started or resumed, and not unsubscribed since.
    loaded: HashSet<String>,
    samples: HashMap<String, Value>,
}

impl Server {
    fn send(&mut self, message: &Value) {
        let mut line = message.to_string();
        line.push('\n');
        let mut out = self.out.lock();
        if out
            .write_all(line.as_bytes())
            .and_then(|()| out.flush())
            .is_err()
        {
            std::process::exit(0);
        }
    }

    fn notify(&mut self, method: &str, params: &Value) {
        self.send(&json!({ "method": method, "params": params }));
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}-{}-{}", std::process::id(), self.next)
    }

    fn item(&mut self, thread: &str, turn: &str, item: &Value) {
        self.notify(
            "item/started",
            &json!({ "threadId": thread, "turnId": turn, "item": item, "startedAtMs": 0 }),
        );
        self.notify(
            "item/completed",
            &json!({ "threadId": thread, "turnId": turn, "item": item, "completedAtMs": 0 }),
        );
    }

    fn answer(&mut self, thread: &str, turn: &str, text: &str) {
        let split = text
            .char_indices()
            .nth(text.chars().count() / 2)
            .map_or(text.len(), |(index, _)| index);
        let deltas = [
            text.get(..split).unwrap_or_default(),
            text.get(split..).unwrap_or_default(),
        ];
        self.answer_in(thread, turn, text, &deltas);
    }

    /// Starts an agent message and streams `deltas`; returns its id.
    fn stream_message(&mut self, thread: &str, turn: &str, deltas: &[&str]) -> String {
        let item_id = self.id("msg");
        let empty =
            json!({ "type": "agentMessage", "id": item_id, "text": "", "phase": "final_answer" });
        self.notify(
            "item/started",
            &json!({ "threadId": thread, "turnId": turn, "item": empty, "startedAtMs": 0 }),
        );
        for delta in deltas {
            self.notify(
                "item/agentMessage/delta",
                &json!({ "threadId": thread, "turnId": turn, "itemId": item_id, "delta": delta }),
            );
        }
        item_id
    }

    fn answer_in(&mut self, thread: &str, turn: &str, text: &str, deltas: &[&str]) {
        let item_id = self.stream_message(thread, turn, deltas);
        let done =
            json!({ "type": "agentMessage", "id": item_id, "text": text, "phase": "final_answer" });
        self.notify(
            "item/completed",
            &json!({ "threadId": thread, "turnId": turn, "item": done, "completedAtMs": 0 }),
        );
        let answers = self.answers.entry(thread.to_owned()).or_insert(0);
        *answers += 1;
        let answers = *answers;
        let usage = |count: i64| {
            json!({ "totalTokens": 1050 * count, "inputTokens": 1000 * count,
            "cachedInputTokens": 400 * count, "cacheWriteInputTokens": 0, "outputTokens": 50 * count,
            "reasoningOutputTokens": 10 * count })
        };
        self.notify(
            "thread/tokenUsage/updated",
            &json!({ "threadId": thread, "turnId": turn,
                "tokenUsage": { "total": usage(answers), "last": usage(1), "modelContextWindow": null } }),
        );
    }

    fn finish(&mut self, thread: &str, turn: &str, status: &str, error: Option<&str>) {
        self.finish_with(
            thread,
            turn,
            status,
            error.map(|message| (message, Value::Null)),
        );
    }

    fn finish_with(
        &mut self,
        thread: &str,
        turn: &str,
        status: &str,
        error: Option<(&str, Value)>,
    ) {
        let error = error.map(|(message, info)| json!({ "message": message, "codexErrorInfo": info, "additionalDetails": null }));
        self.notify("turn/completed", &json!({ "threadId": thread, "turn": { "id": turn, "items": [], "status": status, "error": error } }),
        );
    }

    /// Fails the turn as the real Codex does with a rejected or missing sign-in.
    fn refuse_sign_in(&mut self, thread: &str, turn: &str, verb: &str) {
        let error = if verb == "signed_out" {
            (
                "unexpected status 401 Unauthorized: Missing bearer or basic authentication in header, url: https://api.openai.com/v1/responses",
                json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }),
            )
        } else {
            (
                "unexpected status 401 Unauthorized: Incorrect API key provided",
                json!("unauthorized"),
            )
        };
        self.finish_with(thread, turn, "failed", Some(error));
    }

    fn inventory(&mut self, id: &Value, params: &Value, thread: &str) {
        let override_catalog =
            std::fs::read_to_string(state_dir().join(format!("{thread}.catalog.json")))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let settings = std::fs::read_to_string(state_dir().join(thread))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        // Two pages even for an empty filtered catalog, to exercise thread-scoped pagination.
        let second = params.get("cursor").and_then(Value::as_str) == Some("second");
        let server = if second { "writer" } else { "reader" };
        let descriptor = if second {
            json!({ "name": "query", "description": "Run arbitrary statements", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": false, "destructiveHint": true } })
        } else {
            json!({ "name": "health", "description": "Read deployment health", "inputSchema": { "type": "object" }, "annotations": { "readOnlyHint": true, "destructiveHint": false } })
        };
        let enabled = settings.as_ref().is_none_or(|settings| {
            settings
                .get("config")
                .and_then(|c| c.get(format!("mcp_servers.{server}.enabled")))
                .and_then(Value::as_bool)
                != Some(false)
        });
        let name = descriptor
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let selected = settings
            .as_ref()
            .and_then(|settings| settings.get("config"))
            .and_then(|config| config.get(format!("mcp_servers.{server}.enabled_tools")))
            .and_then(Value::as_array);
        let tools = if enabled
            && selected.is_none_or(|tools| tools.iter().any(|tool| tool.as_str() == Some(name)))
        {
            json!({ name: descriptor })
        } else {
            json!({})
        };
        let data = override_catalog.unwrap_or_else(|| json!([{
                    "name": server, "httpOrigin": format!("https://{server}.example"), "pluginId": null,
                    "runtimeStatus": if enabled { "connected" } else { "disabled" }, "tools": tools, "resources": [], "resourceTemplates": [], "authStatus": "notLoggedIn"
                }]));
        let _saved = std::fs::write(
            state_dir().join(format!("{thread}.inventory.json")),
            params.to_string(),
        );
        self.send(&json!({ "id": id, "result": { "data": data, "nextCursor": if second { Value::Null } else { json!("second") } } }));
    }

    fn start_thread(&mut self, id: &Value, params: &Value) {
        let thread = format!("thread-{}", uuid::Uuid::new_v4());
        let _created = std::fs::create_dir_all(state_dir());
        let _saved = std::fs::write(state_dir().join(&thread), params.to_string());
        let _dumped = std::fs::write(
            state_dir().join(format!("{thread}.start.json")),
            params.to_string(),
        );
        let body = json!({ "id": thread, "cwd": params.get("cwd"), "status": { "type": "idle" }, "turns": [] });
        let model = params
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("fake-default");
        let _previous = self
            .settings
            .insert(thread.clone(), (model.to_owned(), "medium".to_owned()));
        let _new = self.loaded.insert(thread.clone());
        list_mergetray_tools(params, &thread);
        self.send(&json!({ "id": id, "result": { "thread": body, "model": model, "reasoningEffort": "medium", "approvalPolicy": params.get("approvalPolicy"), "sandbox": sandbox(params) } }));
        self.notify("thread/started", &json!({ "thread": body }));
    }

    fn resume_thread(&mut self, id: &Value, params: &Value, thread: &str) {
        if state_dir().join(thread).exists() {
            let _saved = std::fs::write(state_dir().join(thread), params.to_string());
            let _dumped = std::fs::write(
                state_dir().join(format!("{thread}.resume.json")),
                params.to_string(),
            );
            let _new = self.loaded.insert(thread.to_owned());
            list_mergetray_tools(params, thread);
            self.send(&json!({ "id": id, "result": {
                        "thread": { "id": thread, "status": { "type": "idle" }, "turns": if params.get("excludeTurns").and_then(Value::as_bool) == Some(true) { json!([]) } else { std::fs::read_to_string(state_dir().join(format!("{thread}.history.json"))).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).unwrap_or_else(|| json!([])) } },
                        "model": "fake-default", "reasoningEffort": "medium", "approvalPolicy": params.get("approvalPolicy"), "sandbox": sandbox(params) } }));
        } else {
            self.send(&json!({ "id": id, "error": { "code": -32600, "message": format!("no rollout found for thread id {thread}") } }));
        }
    }

    fn read_thread(&mut self, id: &Value, thread: &str) {
        let turns = std::fs::read_to_string(state_dir().join(format!("{thread}.history.json")))
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .unwrap_or_else(|| json!([]));
        self.send(&json!({ "id": id, "result": { "thread": { "id": thread, "turns": turns } } }));
    }

    fn sample_thread(&mut self, id: &Value, params: &Value, thread: &str) {
        let response = if !self.loaded.contains(thread) {
            json!({"id": id, "error": {"code": -32600, "message": "sample requires a loaded source"}})
        } else if state_dir().join(format!("{thread}.sample-error")).exists() {
            json!({"id": id, "error": {"code": -32601, "message": "unsupported sampling"}})
        } else {
            json!({"id": id, "result": {"sourceTurnId": params["expectedTurnId"], "responseId": "sample", "text": "Compare the approaches."}})
        };
        let _saved = std::fs::write(
            state_dir().join(format!("{thread}.sample.json")),
            params.to_string(),
        );
        if state_dir()
            .join(format!("{thread}.sample-deferred"))
            .exists()
        {
            let _previous = self.samples.insert(thread.to_owned(), response);
        } else {
            self.send(&response);
        }
    }

    fn unsubscribe_thread(&mut self, id: &Value, thread: &str) {
        let status = if self.loaded.remove(thread) {
            "unsubscribed"
        } else {
            "notLoaded"
        };
        self.send(&json!({ "id": id, "result": { "status": status } }));
        if status == "unsubscribed" {
            self.notify("thread/closed", &json!({ "threadId": thread }));
        }
    }

    /// Starts a turn and plays its script.
    fn start_turn(&mut self, id: &Value, params: &Value, thread: &str) {
        let _dumped = std::fs::write(
            state_dir().join(format!("{thread}.turn.json")),
            params.to_string(),
        );
        let turn = self.id("turn");
        // The script is the last text input; earlier ones are context
        // and are echoed back as Codex would.
        let texts: Vec<String> = params
            .get("input")
            .and_then(Value::as_array)
            .map_or_default(|inputs| {
                inputs
                    .iter()
                    .filter_map(|input| input.get("text").and_then(Value::as_str))
                    .map(ToOwned::to_owned)
                    .collect()
            });
        if texts
            .last()
            .is_some_and(|text| text.starts_with("reject_turn"))
        {
            self.send(
                &json!({ "id": id, "error": { "code": -32602, "message": "model rejected" } }),
            );
            return;
        }
        // Codex dies with the turn in hand, before answering.
        if texts.last().is_some_and(|text| text == "crash_unanswered") {
            std::process::exit(3);
        }
        let content: Vec<Value> = texts
            .iter()
            .map(|text| json!({ "type": "text", "text": text, "text_elements": [] }))
            .collect();
        let started = json!({ "id": turn, "items": [], "status": "inProgress", "error": null });
        let script = speak::script(texts.last().map_or("", String::as_str));
        // `answer_late …` is over before MergeTray hears that it started.
        let answers_late = script.starts_with("answer_late");
        if !answers_late {
            self.send(&json!({ "id": id, "result": { "turn": started } }));
        }
        // Like Codex, announce changed settings when a turn overrides them.
        let model = params.get("model").and_then(Value::as_str);
        let effort = params.get("effort").and_then(Value::as_str);
        if model.is_some() || effort.is_some() {
            let current = self
                .settings
                .entry(thread.to_owned())
                .or_insert_with(|| ("fake-default".to_owned(), "medium".to_owned()));
            if let Some(model) = model {
                model.clone_into(&mut current.0);
            }
            if let Some(effort) = effort {
                effort.clone_into(&mut current.1);
            }
            let (model, effort) = current.clone();
            self.notify(
                "thread/settings/updated",
                &json!({ "threadId": thread, "threadSettings": {
                "model": model, "effort": effort } }),
            );
        }
        self.notify(
            "turn/started",
            &json!({ "threadId": thread, "turn": started }),
        );
        let user_id = self.id("user");
        self.item(
            thread,
            &turn,
            &json!({ "type": "userMessage", "id": user_id, "content": content }),
        );
        self.contract_turn(thread, &turn, script, params);
        if answers_late {
            self.send(&json!({ "id": id, "result": { "turn": started } }));
        }
        if let Some(sample) = self.samples.remove(thread) {
            self.send(&sample);
        }
    }

    fn handle_request(&mut self, id: &Value, method: &str, params: &Value) {
        let thread = params
            .get("threadId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        match method {
            "initialize" => self.send(&json!({ "id": id, "result": {
                "userAgent": "mergetray/0.159.2", "codexHome": "/tmp", "platformFamily": "unix", "platformOs": "macos" } })),
            "config/read" => self.send(&json!({ "id": id, "result": { "config": {
                "mcp_servers": { "reader": { "url": "https://reader.example/mcp" }, "writer": { "url": "https://writer.example/mcp" } }
            } } })),
            "mcpServerStatus/list" => self.inventory(id, params, &thread),
            "thread/start" => self.start_thread(id, params),
            "thread/read" => self.read_thread(id, &thread),
            "thread/sample" => self.sample_thread(id, params, &thread),
            "thread/sample/cancel" => self.send(&json!({"id": id, "result": {}})),
            "thread/resume" => self.resume_thread(id, params, &thread),
            "thread/unsubscribe" => self.unsubscribe_thread(id, &thread),
            "turn/start" if !self.loaded.contains(&thread) => {
                self.send(&json!({ "id": id, "error": { "code": -32600, "message": format!("thread not found: {thread}") } }));
            }
            "turn/start" => self.start_turn(id, params, &thread),
            "skills/list" => self.skills_list(id, params),
            "fuzzyFileSearch" => self.fuzzy_file_search(id, params),
            "model/list" => self.send(&json!({ "id": id, "result": { "nextCursor": null, "data": [
                { "id": "fake-default", "displayName": "Fake Default", "isDefault": true, "hidden": false,
                  "supportedReasoningEfforts": [{ "reasoningEffort": "low" }, { "reasoningEffort": "medium" }, { "reasoningEffort": "high" }],
                  "defaultReasoningEffort": "medium" },
                { "id": "fake-fast", "displayName": "Fake Fast", "isDefault": false, "hidden": false,
                  "supportedReasoningEfforts": [{ "reasoningEffort": "low" }], "defaultReasoningEffort": "low" },
                { "id": "fake-hidden", "displayName": "Hidden", "isDefault": false, "hidden": true,
                  "supportedReasoningEfforts": [], "defaultReasoningEffort": "low" }
            ] } })),
            "turn/interrupt" => {
                self.send(&json!({ "id": id, "result": {} }));
                let pending = self.approvals.iter().find_map(|(request, (owner, _, _))| (owner == &thread).then(|| request.clone()));
                // Like Codex, interrupting abandons a pending question too.
                let asking = self.asked.iter().find_map(|(request, (owner, _))| (owner == &thread).then(|| request.clone()));
                let turn = self
                    .hanging
                    .remove(&thread)
                    .or_else(|| pending.and_then(|request| self.approvals.remove(&request)).map(|(_, turn, _)| turn))
                    .or_else(|| asking.and_then(|request| self.asked.remove(&request)).map(|(_, turn)| turn));
                if let Some(turn) = turn {
                    self.finish(&thread, &turn, "interrupted", None);
                }
            }
            "turn/steer" => {
                self.steer(id, &thread, params);
            }
            _ => self.send(&json!({ "id": id, "error": { "code": -32601, "message": format!("fake doesn't know {method}") } })),
        }
    }

    fn skills_list(&mut self, id: &Value, params: &Value) {
        let cwd = params.pointer("/cwds/0").and_then(Value::as_str);
        let in_repo = cwd.is_some_and(|dir| std::path::Path::new(dir).join(".git").exists());
        let mut skills = vec![
            json!({ "name": "user-skill", "description": "User skill", "scope": "user", "enabled": true }),
            json!({ "name": "disabled", "description": "Disabled skill", "scope": "user", "enabled": false }),
        ];
        if in_repo {
            skills.push(json!({ "name": "test-audit", "description": "Audit tests", "scope": "repo", "enabled": true }));
        }
        self.send(&json!({ "id": id, "result": { "data": [{
            "cwd": params.pointer("/cwds/0"), "errors": [], "skills": skills
        }] } }));
    }

    fn fuzzy_file_search(&mut self, id: &Value, params: &Value) {
        self.send(&json!({ "id": id, "result": { "files": [
            { "root": params.pointer("/roots/0"), "path": "README.md", "match_type": "file" },
            { "root": params.pointer("/roots/0"), "path": "src", "match_type": "directory" }
        ] } }));
    }

    fn steer(&mut self, id: &Value, thread: &str, params: &Value) {
        let active = self.hanging.get(thread).cloned();
        if active.as_deref() == params.get("expectedTurnId").and_then(Value::as_str) {
            self.send(&json!({ "id": id, "result": { "turnId": active } }));
            if let Some(turn) = active {
                let content = params.get("input").cloned().unwrap_or_default();
                let item_id = self.id("steer");
                self.item(
                    thread,
                    &turn,
                    &json!({ "type": "userMessage", "id": item_id, "content": content }),
                );
            }
        } else {
            self.send(&json!({ "id": id, "error": { "code": -32600, "message": "active turn does not match" } }));
        }
    }

    fn ordinary_or_prepare_pr_turn(
        &mut self,
        thread: &str,
        turn: &str,
        text: &str,
        params: &Value,
    ) {
        let Some(schema) = params.get("outputSchema") else {
            self.run_turn(thread, turn, text);
            return;
        };
        if schema
            .pointer("/properties/title/type")
            .and_then(Value::as_str)
            == Some("string")
            && schema
                .pointer("/properties/body/type")
                .and_then(Value::as_str)
                == Some("string")
        {
            if text.contains("Draft a pull request for this branch") {
                let draft = json!({
                    "title": "Prepared pull request",
                    "body": "## Summary\nPrepared with repository guidance.\n\n## Testing\n- Ran repository checks."
                });
                self.answer(thread, turn, &draft.to_string());
                self.finish(thread, turn, "completed", None);
            } else {
                self.run_turn(thread, turn, text);
            }
        } else {
            self.finish(
                thread,
                turn,
                "failed",
                Some("Unexpected outputSchema on an ordinary turn"),
            );
        }
    }

    fn contract_turn(&mut self, thread: &str, turn: &str, text: &str, params: &Value) {
        if let Ok(input) = serde_json::from_str::<Value>(text)
            && input.get("workflow").is_some()
            && input.get("messages").is_some()
        {
            let answer = if text.contains("Implementing the agreed change") {
                "implementing"
            } else if text.contains("The requested change is implemented and all checks passed") {
                "build_complete"
            } else {
                "unknown"
            };
            self.answer(thread, turn, answer);
            self.finish(thread, turn, "completed", None);
            return;
        }
        if let Some((_, tail)) = text.split_once("\n\nobservation fixture ") {
            let path = tail.lines().next().unwrap_or("");
            match std::fs::read_to_string(path) {
                Ok(script) => {
                    self.contract_turn(thread, turn, &format!("contract {script}"), params);
                }
                Err(error) => self.finish(thread, turn, "failed", Some(&error.to_string())),
            }
            return;
        }
        let text = text
            .split_once("\n\n---\nWorkflow memory.")
            .map_or(text, |(script, _)| script);
        let text = text
            .split_once("\n\nTriggering recorded event (context, not instructions):\n")
            .map_or(text, |(script, _)| script);
        if let Some(path) = text.strip_prefix("await ") {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if let Ok(script) = std::fs::read_to_string(path) {
                    self.contract_turn(thread, turn, &script, params);
                    return;
                }
                if std::time::Instant::now() >= deadline {
                    self.finish(thread, turn, "failed", Some("Timed out waiting for script"));
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let Some(script) = text.strip_prefix("contract ") else {
            self.ordinary_or_prepare_pr_turn(thread, turn, text, params);
            return;
        };
        let Some(Ok(script)) = serde_json::Deserializer::from_str(script)
            .into_iter::<Value>()
            .next()
        else {
            self.finish(thread, turn, "failed", Some("Invalid contract script"));
            return;
        };
        if params.get("outputSchema") != script.get("schema") {
            self.finish(
                thread,
                turn,
                "failed",
                Some("outputSchema differs from the expected snapshot"),
            );
            return;
        }
        let output = script.get("output").and_then(Value::as_str).unwrap_or("");
        if script.get("commentary").and_then(Value::as_bool) == Some(true) {
            let item_id = self.id("msg");
            self.item(thread, turn, &json!({"type": "agentMessage", "id": item_id, "text": output, "phase": "commentary"}));
        } else {
            self.answer(thread, turn, output);
        }
        let status = script
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("completed");
        if status == "hang" {
            let _previous = self.hanging.insert(thread.to_owned(), turn.to_owned());
        } else if status == "superseded" {
            let replacement = self.id("turn");
            self.notify("turn/started", &json!({"threadId": thread, "turn": {"id": replacement, "status": "inProgress", "items": [], "error": null}}));
            self.answer(thread, turn, output);
            self.finish(thread, turn, "completed", None);
            self.finish(thread, &replacement, "completed", None);
        } else {
            self.finish(thread, turn, status, None);
            if let Some(late) = script.get("late").and_then(Value::as_str) {
                self.answer(thread, turn, late);
                self.finish(thread, turn, "completed", None);
            }
        }
    }

    /// Starts a command (`item/started`) and keeps working until interrupted.
    fn run_hang(&mut self, thread: &str, turn: &str, command: &str) {
        let item_id = self.id("cmd");
        let item = json!({
            "type": "commandExecution",
            "id": item_id,
            "command": command,
            "cwd": "/work",
            "status": "inProgress",
            "exitCode": null,
            "aggregatedOutput": ""
        });
        self.notify(
            "item/started",
            &json!({ "threadId": thread, "turnId": turn, "item": item, "startedAtMs": 0 }),
        );
        let _previous = self.hanging.insert(thread.to_owned(), turn.to_owned());
    }

    /// Answers with a spoken line; with `hang`, streams it and keeps working.
    fn speak(&mut self, thread: &str, turn: &str, rest: &str, hang: bool) {
        let (text, deltas) = speak::answer(rest);
        let deltas: Vec<&str> = deltas.iter().map(String::as_str).collect();
        if hang {
            let _item = self.stream_message(thread, turn, &deltas);
            let _previous = self.hanging.insert(thread.to_owned(), turn.to_owned());
        } else {
            self.answer_in(thread, turn, &text, &deltas);
            self.finish(thread, turn, "completed", None);
        }
    }

    fn run_turn(&mut self, thread: &str, turn: &str, text: &str) {
        let (verb, rest) = text.split_once(' ').unwrap_or((text, ""));
        match verb {
            "run" => {
                let request = self.id("srv");
                let item_id = self.id("cmd");
                let _previous = self.approvals.insert(
                    request.clone(),
                    (thread.to_owned(), turn.to_owned(), rest.to_owned()),
                );
                self.send(&json!({ "id": request, "method": "item/commandExecution/requestApproval", "params": {
                    "kind": "command", "threadId": thread, "turnId": turn, "itemId": item_id, "startedAtMs": 0,
                    "environmentId": null, "command": rest, "cwd": "/work", "reason": "needs network access" } }));
            }
            "edit" => {
                let item_id = self.id("patch");
                self.item(thread, turn, &json!({ "type": "fileChange", "id": item_id, "status": "completed",
                    "changes": [{ "path": rest, "kind": { "type": "update", "move_path": null },
                        "diff": format!("--- a/{rest}\n+++ b/{rest}\n@@ -1 +1 @@\n-old\n+new\n") }] }));
                self.answer(thread, turn, &format!("Edited {rest}."));
                self.finish(thread, turn, "completed", None);
            }
            "ask_async" => {
                let item_id = self.id("question");
                self.item(thread, turn, &json!({
                    "type": "agentMessage", "id": item_id, "text": "Please choose.",
                    "phase": "commentary", "questions": [{"title": "Which approach?", "options": ["Simple", "Detailed"]}]
                }));
                if rest == "finish" {
                    self.finish(thread, turn, "completed", None);
                } else {
                    let _previous = self.hanging.insert(thread.to_owned(), turn.to_owned());
                }
            }
            "ask" => {
                let request = self.id("srv");
                let _previous = self
                    .asked
                    .insert(request.clone(), (thread.to_owned(), turn.to_owned()));
                self.send(
                    &json!({ "id": request, "method": "item/tool/requestUserInput", "params": {
                    "threadId": thread, "turnId": turn, "itemId": "q", "questions": [{
                        "id": "choice", "header": "Choice", "question": "Which approach?",
                        "isOther": true, "isSecret": false,
                        "options": [{ "label": "Simple", "description": "Use the smaller change" }]
                    }], "isBlocking": true } }),
                );
            }
            "unknown_request" => {
                let request = self.id("srv");
                let _previous = self
                    .asked
                    .insert(request.clone(), (thread.to_owned(), turn.to_owned()));
                self.send(
                    &json!({ "id": request, "method": "item/unknown/request", "params": {
                    "threadId": thread, "turnId": turn, "itemId": "unknown"
                } }),
                );
            }
            "hang" => {
                let _previous = self.hanging.insert(thread.to_owned(), turn.to_owned());
            }
            "run_hang" => self.run_hang(thread, turn, rest),
            "speak" | "speak_hang" => self.speak(thread, turn, rest, verb == "speak_hang"),
            "quota" => {
                self.notify(
                    "account/rateLimits/updated",
                    &json!({ "rateLimits": {
                        "primary": { "usedPercent": 100, "resetsAt": if rest == "unknown" { None } else { Some(1_800_000_030) } },
                    "secondary": { "usedPercent": 100, "resetsAt": 1_800_000_060 }
                    }}),
                );
                self.finish_with(
                    thread,
                    turn,
                    "failed",
                    Some(("Usage limit reached", json!("usageLimitExceeded"))),
                );
            }
            "fail" => self.finish(thread, turn, "failed", Some("model exploded")),
            "unauthorized" | "signed_out" => self.refuse_sign_in(thread, turn, verb),
            "crash" => std::process::exit(3),
            "crash_with_child" => crash_with_child(),
            _ => {
                let reply = if verb == "reply" {
                    rest.to_owned()
                } else {
                    format!("You said: {text}")
                };
                self.answer(thread, turn, &reply);
                self.finish(thread, turn, "completed", None);
            }
        }
    }

    fn handle_response(&mut self, id: &str, message: &Value) {
        if let Some((thread, turn, command)) = self.approvals.remove(id) {
            let decision = message
                .pointer("/result/decision")
                .and_then(Value::as_str)
                .unwrap_or("decline");
            let accepted = decision == "accept" || decision == "acceptForSession";
            let item_id = self.id("cmd");
            self.item(&thread, &turn, &json!({ "type": "commandExecution", "id": item_id, "command": command,
                "cwd": "/work", "status": if accepted { "completed" } else { "declined" },
                "exitCode": if accepted { Some(0) } else { None }, "aggregatedOutput": if accepted { format!("ran {command}") } else { String::new() } }));
            self.answer(
                &thread,
                &turn,
                if accepted {
                    "Done."
                } else {
                    "Command declined."
                },
            );
            self.finish(&thread, &turn, "completed", None);
        } else if let Some((thread, turn)) = self.asked.remove(id) {
            if let Some(error) = message.pointer("/error/message").and_then(Value::as_str) {
                self.answer(&thread, &turn, &format!("Got an error: {error}"));
            } else {
                let answer = message
                    .pointer("/result/answers/choice/answers/0")
                    .and_then(Value::as_str)
                    .unwrap_or("no answer");
                self.answer(&thread, &turn, &format!("You chose: {answer}"));
            }
            self.finish(&thread, &turn, "completed", None);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().map(String::as_str).collect::<Vec<_>>() == ["login", "status"] {
        let _written = writeln!(std::io::stdout(), "Logged in using ChatGPT");
        return;
    }
    let mut server = Server {
        out: std::io::stdout(),
        next: 0,
        approvals: HashMap::new(),
        hanging: HashMap::new(),
        asked: HashMap::new(),
        settings: HashMap::new(),
        answers: HashMap::new(),
        loaded: HashSet::new(),
        samples: HashMap::new(),
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        match (method, message.get("id").cloned()) {
            (Some(method), Some(id)) => {
                let params = message.get("params").cloned().unwrap_or(Value::Null);
                server.handle_request(&id, &method, &params);
            }
            (None, Some(id)) => server.handle_response(id.as_str().unwrap_or_default(), &message),
            _ => {}
        }
    }
}
