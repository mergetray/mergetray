//! A stand-in for `agy acp`, scripted by the last line of each prompt:
//! `ask` (a command that needs permission, offering `allow_once` and `allow_always`),
//! `ask-once` (only `allow_once`), `ask-mcp <name>` (an MCP tool permission request
//! with `kind: "other"`, offering `allow_once` and `reject_once`), `echo` (replies with the whole
//! prompt), `whoami` (replies with its settings, flags, and MCP server), `config` (changes its own
//! settings), `pid`, `fail`, `crash`, `hang`, `again` (only after a resume), `reply <text>`,
//! and `speak <line> | <text>` (a `<spoken>` line, the tags split across chunks).
//! It offers ACP modes `default`, `accept-edits`, and `auto`, but not `plan`, and
//! refuses `session/new` as signed out on branches containing `needs-sign-in`. On branches
//! containing `no-auto-mode` it plays an older version without `auto`.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

#[path = "support/speak.rs"]
mod speak;

struct Settings {
    model: String,
    effort: String,
    mode: String,
}

impl Settings {
    fn options(&self) -> Value {
        json!([
            {"id":"model","category":"model","type":"select","currentValue":self.model,"options":[
                {"value":"fake-gemini","name":"Fake Gemini"},
                {"value":"fake-gemini-pro","name":"Fake Gemini Pro"}]},
            {"id":"thought_level","category":"thought_level","type":"select","currentValue":self.effort,"options":[
                {"value":"low","name":"Low"},{"value":"high","name":"High"}]}
        ])
    }

    fn modes(&self) -> Value {
        let mut modes = vec![
            json!({"id":"default","name":"Default"}),
            json!({"id":"accept-edits","name":"Accept edits"}),
        ];
        if !std::env::var("MERGETRAY_BRANCH").is_ok_and(|branch| branch.contains("no-auto-mode")) {
            modes.push(json!({"id":"auto","name":"Auto"}));
        }
        json!({"currentModeId":self.mode,"availableModes":modes})
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().map(String::as_str).collect::<Vec<_>>() == ["login", "--status"] {
        writeln!(io::stdout(), "Signed in as fake@example.com")?;
        return Ok(());
    }
    let skip_permissions = args
        .iter()
        .any(|arg| arg == "--dangerously-skip-permissions");
    let mut output = io::stdout().lock();
    let mut send = |value: Value| writeln!(output, "{value}");
    let mut prompt_id = Value::Null;
    let mut fake = Fake {
        active: uuid::Uuid::new_v4().to_string(),
        resumed: false,
        skip_permissions,
        mcp: String::new(),
        settings: Settings {
            model: "fake-gemini".to_owned(),
            effort: "low".to_owned(),
            mode: "default".to_owned(),
        },
        pending_tool_call_id: String::new(),
    };
    for line in io::stdin().lock().lines() {
        let message: Value = serde_json::from_str(&line?)?;
        let params = message.get("params").unwrap_or(&Value::Null);
        let text = |pointer: &str| params.pointer(pointer).and_then(Value::as_str);
        let id = message.get("id").unwrap_or(&Value::Null).clone();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let result = match method {
            "initialize" => {
                if std::env::var("MERGETRAY_BRANCH")
                    .is_ok_and(|branch| branch.contains("spurious-startup-id"))
                {
                    send(json!({"jsonrpc":"2.0","id":9999,"result":{"protocolVersion":99}}))?;
                }
                json!({"protocolVersion":1,"agentCapabilities":{"sessionCapabilities":{"resume":{},"close":{}}}})
            }
            "session/new"
                if std::env::var("MERGETRAY_BRANCH")
                    .is_ok_and(|branch| branch.contains("needs-sign-in")) =>
            {
                send(json!({"jsonrpc":"2.0","id":id,
                    "error":{"code":-32000,"message":"Authentication required"}}))?;
                continue;
            }
            "session/new" | "session/resume" => {
                if method == "session/resume" {
                    fake.resumed = true;
                    text("/sessionId")
                        .ok_or("missing resume ID")?
                        .clone_into(&mut fake.active);
                }
                text("/mcpServers/0/name")
                    .unwrap_or("none")
                    .clone_into(&mut fake.mcp);
                json!({"sessionId":fake.active,"configOptions":fake.settings.options(),"modes":fake.settings.modes()})
            }
            "session/set_config_option" => {
                let value = text("/value").ok_or("missing value")?.to_owned();
                match text("/configId") {
                    Some("model") => fake.settings.model = value,
                    Some("thought_level") => fake.settings.effort = value,
                    other => return Err(format!("unexpected config option {other:?}").into()),
                }
                json!({"configOptions":fake.settings.options()})
            }
            "session/set_mode" => match text("/modeId") {
                // MergeTray leaves the mode alone unless a person chose one.
                Some(mode @ ("accept-edits" | "auto")) => {
                    mode.clone_into(&mut fake.settings.mode);
                    json!({})
                }
                other => return Err(format!("unexpected mode {other:?}").into()),
            },
            "session/close" => json!({}),
            "session/prompt" => {
                prompt_id = id;
                let prompt = text("/prompt/0/text").unwrap_or_default();
                run_script(&mut send, &mut fake, &prompt_id, prompt)?;
                continue;
            }
            "session/cancel" => {
                send(json!({"jsonrpc":"2.0","id":prompt_id,"result":{"stopReason":"cancelled"}}))?;
                continue;
            }
            "" => {
                answer_permission(&mut send, &fake, &prompt_id, &message)?;
                continue;
            }
            _ => return Err(format!("unexpected message: {message}").into()),
        };
        send(json!({"jsonrpc":"2.0","id":id,"result":result}))?;
    }
    Ok(())
}

struct Fake {
    active: String,
    resumed: bool,
    skip_permissions: bool,
    mcp: String,
    settings: Settings,
    pending_tool_call_id: String,
}

/// Plays the prompt's last line as a script, or a `structured <json>` line
/// when schema instructions are appended to the prompt.
fn run_script(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    fake: &mut Fake,
    id: &Value,
    prompt: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(rest) = prompt
        .lines()
        .find_map(|line| line.strip_prefix("structured "))
    {
        return run_structured(send, &fake.active, id, prompt, rest);
    }
    match speak::script(prompt).lines().last().unwrap_or_default() {
        "ask" | "ask-once" => {
            if fake.skip_permissions {
                update(
                    send,
                    &fake.active,
                    &json!({"sessionUpdate":"tool_call","toolCallId":"cmd",
                    "title":"Run command","kind":"execute","status":"completed"}),
                )?;
                reply(send, &fake.active, id, "Approved")?;
                return Ok(());
            }
            "cmd".clone_into(&mut fake.pending_tool_call_id);
            let tool = json!({"toolCallId":"cmd","title":"Run command","kind":"execute",
                "status":"pending","rawInput":{"CommandLine":"ls -la"}});
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"tool_call","toolCallId":"cmd",
                "title":"Run command","kind":"execute","status":"pending"}),
            )?;
            let options = if prompt.lines().last() == Some("ask") {
                json!([
                    {"optionId":"yes","kind":"allow_once","name":"Allow"},
                    {"optionId":"always","kind":"allow_always","name":"Allow for session"},
                    {"optionId":"no","kind":"reject_once","name":"Deny"}
                ])
            } else {
                json!([
                    {"optionId":"yes","kind":"allow_once","name":"Allow"},
                    {"optionId":"no","kind":"reject_once","name":"Deny"}
                ])
            };
            send(json!({
                "jsonrpc":"2.0","id":"permission","method":"session/request_permission",
                "params":{"sessionId":fake.active,"toolCall":tool,"options":options}
            }))?;
        }
        line if line.starts_with("ask-cmd ") => {
            ask_command(send, fake, line.trim_start_matches("ask-cmd ").trim())?;
        }
        line if line.starts_with("ask-mcp ") => {
            ask_mcp(send, fake, line.trim_start_matches("ask-mcp ").trim())?;
        }
        "echo" => reply(send, &fake.active, id, prompt)?,
        "pid" => reply(send, &fake.active, id, &std::process::id().to_string())?,
        "whoami" => {
            let Settings {
                model,
                effort,
                mode,
            } = &fake.settings;
            let text = format!(
                "resumed={} model={model} effort={effort} mode={mode} skip_permissions={} mcp={}",
                fake.resumed, fake.skip_permissions, fake.mcp
            );
            reply(send, &fake.active, id, &text)?;
        }
        "config" => {
            "fake-gemini".clone_into(&mut fake.settings.model);
            "low".clone_into(&mut fake.settings.effort);
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"config_option_update","configOptions":fake.settings.options()}),
            )?;
            reply(send, &fake.active, id, "Configured")?;
        }
        "fail" => send(json!({"jsonrpc":"2.0","id":id,
            "error":{"code":-32603,"message":"Model overloaded"}}))?,
        "crash" => {
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"tool_call","toolCallId":"build",
                "title":"make","kind":"execute","status":"in_progress"}),
            )?;
            let _written = writeln!(io::stderr(), "fake agy crashed");
            std::process::exit(1);
        }
        "spurious-id" => {
            send(json!({"jsonrpc":"2.0","id":9999,"result":{"stopReason":"end_turn"}}))?;
            reply(send, &fake.active, id, "Matched")?;
        }
        "hang" => {}
        line if line.starts_with("reply ") || line.starts_with("speak ") => {
            scripted_reply(send, &fake.active, id, line)?;
        }
        // The last line of the message a fired event watch sends.
        _ if prompt.contains("This watch is used up.") => reply(send, &fake.active, id, "Woken")?,
        "again" if fake.resumed => reply(send, &fake.active, id, "Resumed")?,
        _ => return Err(format!("unexpected prompt {prompt:?}").into()),
    }
    Ok(())
}

/// Sends a command execution permission request matching `agy acp`'s shape.
fn ask_command(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    fake: &mut Fake,
    command: &str,
) -> io::Result<()> {
    "cmd".clone_into(&mut fake.pending_tool_call_id);
    let tool = json!({
        "sessionUpdate":"tool_call",
        "toolCallId":"cmd",
        "name":"run_command",
        "title":command,
        "kind":"execute",
        "status":"pending",
        "rawInput":{"CommandLine":command}
    });
    update(send, &fake.active, &tool)?;
    send(json!({
        "jsonrpc":"2.0","id":"permission","method":"session/request_permission",
        "params":{
            "sessionId":fake.active,
            "toolCall":tool,
            "options":[
                {"optionId":"allow","kind":"allow_once","name":"Allow"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}
            ]
        }
    }))
}

/// Sends an MCP tool call permission request matching `agy acp`'s shape.
fn ask_mcp(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    fake: &mut Fake,
    name: &str,
) -> io::Result<()> {
    "mcp".clone_into(&mut fake.pending_tool_call_id);
    let title = format!("Run {name}");
    let tool = json!({
        "sessionUpdate":"tool_call",
        "toolCallId":"mcp",
        "name":name,
        "args":{},
        "status":"pending",
        "kind":"other",
        "title":title,
        "rawInput":{}
    });
    update(send, &fake.active, &tool)?;
    send(json!({
        "jsonrpc":"2.0","id":"permission","method":"session/request_permission",
        "params":{
            "sessionId":fake.active,
            "toolCall":tool,
            "options":[
                {"optionId":"allow","kind":"allow_once","name":"Allow"},
                {"optionId":"deny","kind":"reject_once","name":"Deny"}
            ]
        }
    }))
}

/// Finishes the `ask` turn once MergeTray answers the permission request.
fn answer_permission(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    fake: &Fake,
    prompt_id: &Value,
    message: &Value,
) -> Result<(), Box<dyn std::error::Error>> {
    let tool_call_id = if fake.pending_tool_call_id.is_empty() {
        "cmd"
    } else {
        &fake.pending_tool_call_id
    };
    match message
        .pointer("/result/outcome/optionId")
        .and_then(Value::as_str)
    {
        Some("yes" | "allow") => {
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"tool_call_update",
                "toolCallId":tool_call_id,"status":"completed"}),
            )?;
            reply(send, &fake.active, prompt_id, "Approved")?;
        }
        Some("always") => {
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"tool_call_update",
                "toolCallId":tool_call_id,"status":"completed"}),
            )?;
            reply(send, &fake.active, prompt_id, "Approved always")?;
        }
        Some("no" | "deny") => {
            update(
                send,
                &fake.active,
                &json!({"sessionUpdate":"tool_call_update",
                "toolCallId":tool_call_id,"status":"failed"}),
            )?;
            reply(send, &fake.active, prompt_id, "Declined")?;
        }
        _ => return Err(format!("unexpected message: {message}").into()),
    }
    Ok(())
}

fn update(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    session: &str,
    update: &Value,
) -> io::Result<()> {
    send(
        json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":update}}),
    )
}

fn reply(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    session: &str,
    id: &Value,
    text: &str,
) -> io::Result<()> {
    reply_in(send, session, id, &[text])
}

/// `reply <text>` or `speak <line> | <text>`.
fn scripted_reply(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    session: &str,
    id: &Value,
    line: &str,
) -> io::Result<()> {
    if let Some(rest) = line.strip_prefix("speak ") {
        let (_text, chunks) = speak::answer(rest);
        let chunks: Vec<&str> = chunks.iter().map(String::as_str).collect();
        return reply_in(send, session, id, &chunks);
    }
    reply(send, session, id, line.trim_start_matches("reply "))
}

/// Replies in `chunks`, then ends the turn.
fn reply_in(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    session: &str,
    id: &Value,
    chunks: &[&str],
) -> io::Result<()> {
    for text in chunks {
        update(
            send,
            session,
            &json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}),
        )?;
    }
    send(json!({
        "jsonrpc":"2.0",
        "id":id,
        "result":{
            "stopReason":"end_turn",
            "usage":{
                "inputTokens":200,
                "outputTokens":40,
                "cachedReadTokens":600,
                "cachedWriteTokens":200,
                "thoughtTokens":15,
                "totalTokens":1040
            }
        }
    }))
}

fn run_structured(
    send: &mut impl FnMut(Value) -> io::Result<()>,
    session: &str,
    id: &Value,
    prompt: &str,
    rest: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let script: Value = serde_json::from_str(rest)?;
    if let Some(expect) = script.get("expect").and_then(Value::as_str)
        && !prompt.contains(expect)
    {
        return Err(format!("prompt missing {expect:?}: {prompt:?}").into());
    }
    match script
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("completed")
    {
        "failed" => send(json!({"jsonrpc":"2.0","id":id,
            "error":{"code":-32603,"message":"Model overloaded"}}))?,
        "completed" => {
            let stop_reason = script
                .get("stop_reason")
                .and_then(Value::as_str)
                .unwrap_or("end_turn");
            if let Some(messages) = script.get("messages").and_then(Value::as_array) {
                for message in messages {
                    let text = message
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let mut payload = json!({
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": text},
                    });
                    if let Some(message_id) = message.get("messageId").and_then(Value::as_str)
                        && let Some(object) = payload.as_object_mut()
                    {
                        let _previous = object.insert("messageId".to_owned(), json!(message_id));
                    }
                    update(send, session, &payload)?;
                }
            } else if let Some(output) = script.get("output").and_then(Value::as_str) {
                update(
                    send,
                    session,
                    &json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":output}}),
                )?;
            }
            send(json!({"jsonrpc":"2.0","id":id,"result":{"stopReason":stop_reason}}))?;
        }
        other => return Err(format!("unexpected structured status {other:?}").into()),
    }
    Ok(())
}
