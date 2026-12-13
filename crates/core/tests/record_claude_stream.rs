//! Records what the real Claude Code sends in headless stream-json mode, for
//! the fixtures in `tests/fixtures/claude-stream/`. Each test drives `claude
//! -p --input-format stream-json --output-format stream-json` in a throwaway
//! git repository with the cheapest model, logs both directions as NDJSON,
//! scrubs paths and account details, and rewrites its scenario's
//! `transcript.ndjson`. They use the signed-in Claude account, so they only run
//! on request (one scenario: add its name after `--ignored`):
//! `cargo test -p mergetray-core --test record_claude_stream -- --ignored`

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "Test and fixture matches select the variants relevant to each scenario."
)]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a recorder should fail loudly on unexpected traffic; indexing a serde_json Value yields Null, never a panic"
)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

const MODEL: &str = "haiku";
const TIMEOUT: Duration = Duration::from_secs(120);
/// Catalogs that list the recording account's own skills, plugins, and agents
/// keep this many entries: enough to show their shape.
const CATALOG_SAMPLE: usize = 3;
const BUILTIN_AGENTS: &[&str] = &[
    "Explore",
    "Plan",
    "general-purpose",
    "statusline-setup",
    "claude-code-guide",
];
const CATALOGS: &[&str] = &[
    "commands",
    "agents",
    "slash_commands",
    "skills",
    "plugins",
    "terminal_slash_commands",
];

/// One line of a transcript, in the order the recorder saw it.
#[derive(Debug, Clone)]
enum Entry {
    Host(Value),
    Claude(Value),
    Stderr(String),
    Note(Value),
}

#[derive(Debug, Default)]
struct Log {
    entries: Vec<Entry>,
    /// How many `Claude` entries the driver has looked at.
    seen: usize,
}

impl Log {
    fn claude(&self) -> impl Iterator<Item = &Value> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Claude(message) => Some(message),
            _ => None,
        })
    }
}

/// A throwaway git repository for one scenario.
#[derive(Debug)]
struct Repo {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Repo {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir(&path).unwrap();
        for (name, contents) in files {
            let file = path.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, contents).unwrap();
        }
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["add", "-A"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", "initial"]);
        Self { _dir: dir, path }
    }
}

fn git(dir: &Path, args: &[&str]) {
    #[expect(
        clippy::disallowed_methods,
        reason = "Build git fixtures independently of the application wrapper"
    )]
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// One `claude` process. A scenario may run several (resume) into one log.
struct Claude {
    child: Child,
    stdin: Option<ChildStdin>,
    log: Arc<Mutex<Log>>,
    readers: Vec<JoinHandle<()>>,
    next_request: u32,
}

impl Claude {
    #[expect(
        clippy::disallowed_methods,
        reason = "The fixture recorder captures raw Claude stdio"
    )]
    fn start(repo: &Repo, log: &Arc<Mutex<Log>>, model: &str, extra: &[&str]) -> Self {
        let mut argv: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--model",
            model,
            // Only the throwaway repository's settings: no user hooks, rules,
            // or MCP servers in the recording.
            "--setting-sources",
            "project",
            "--strict-mcp-config",
        ]
        .iter()
        .map(|arg| (*arg).to_owned())
        .collect();
        argv.extend(extra.iter().map(|arg| (*arg).to_owned()));
        log.lock()
            .unwrap()
            .entries
            .push(Entry::Note(json!({ "event": "start", "argv": argv })));

        let mut command = Command::new("claude");
        let _command = command
            .args(&argv)
            .current_dir(&repo.path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Record a host's view, not a Claude Code session's child.
        for (key, _value) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if name == "CLAUDECODE" || name.starts_with("CLAUDE_CODE_") {
                let _command = command.env_remove(&key);
            }
        }
        let mut child = command.spawn().expect("claude on PATH");
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let out_log = Arc::clone(log);
        let err_log = Arc::clone(log);
        let readers = vec![
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let line = line.unwrap();
                    let entry = serde_json::from_str(&line)
                        .map_or_else(|_| Entry::Stderr(line), Entry::Claude);
                    out_log.lock().unwrap().entries.push(entry);
                }
            }),
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    let line = line.unwrap();
                    err_log.lock().unwrap().entries.push(Entry::Stderr(line));
                }
            }),
        ];
        Self {
            stdin: child.stdin.take(),
            child,
            log: Arc::clone(log),
            readers,
            next_request: 0,
        }
    }

    fn send(&mut self, message: &Value) {
        let mut log = self.log.lock().unwrap();
        log.entries.push(Entry::Host(message.clone()));
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn user(&mut self, text: &str) {
        self.send(&json!({
            "type": "user",
            "message": { "role": "user", "content": text },
            "parent_tool_use_id": null,
            "session_id": "",
        }));
    }

    /// Sends a control request and returns its id.
    fn control(&mut self, request: &Value) -> String {
        self.next_request += 1;
        let id = format!("host-{}", self.next_request);
        self.send(&json!({
            "type": "control_request",
            "request_id": id,
            "request": request,
        }));
        id
    }

    fn initialize(&mut self) {
        let id = self.control(&json!({ "subtype": "initialize" }));
        let _response = self.until(&format!("the response to {id}"), |message| {
            message["type"] == "control_response" && message["response"]["request_id"] == id
        });
    }

    /// Answers a `can_use_tool` request.
    fn answer(&mut self, request: &Value, response: &Value) {
        self.send(&json!({
            "type": "control_response",
            "response": {
                "subtype": "success",
                "request_id": request["request_id"],
                "response": response,
            },
        }));
    }

    /// Waits for the next message from Claude Code (after those already seen)
    /// that matches.
    fn until(&self, what: &str, matches: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            {
                let mut log = self.log.lock().unwrap();
                let seen = log.seen;
                let found = log
                    .claude()
                    .enumerate()
                    .skip(seen)
                    .find(|(_index, message)| matches(message))
                    .map(|(index, message)| (index, message.clone()));
                if let Some((index, message)) = found {
                    log.seen = index + 1;
                    return message;
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn can_use_tool(&self, tool: &str) -> Value {
        self.until(&format!("a can_use_tool for {tool}"), |message| {
            message["type"] == "control_request"
                && message["request"]["subtype"] == "can_use_tool"
                && message["request"]["tool_name"] == tool
        })
    }

    fn result(&self) -> Value {
        self.until("a result", |message| message["type"] == "result")
    }

    /// Closes stdin, as a host does when it's done, and waits for the exit.
    fn finish(mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + TIMEOUT;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "claude did not exit");
            std::thread::sleep(Duration::from_millis(50));
        };
        for reader in self.readers.drain(..) {
            reader.join().unwrap();
        }
        self.log.lock().unwrap().entries.push(Entry::Note(
            json!({ "event": "exit", "code": status.code() }),
        ));
    }
}

/// Runs a scenario and writes its scrubbed transcript.
fn record(scenario: &str, files: &[(&str, &str)], drive: impl FnOnce(&Repo, &Arc<Mutex<Log>>)) {
    let repo = Repo::new(files);
    let log = Arc::new(Mutex::new(Log::default()));
    // A failed run is written under `target/` instead, to see what went wrong.
    let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| drive(&repo, &log)));
    let mut scrubber = Scrubber::new(&repo.path);
    let raw_entries = log
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entries
        .clone();
    let entries = coalesce_sensitive_deltas(&raw_entries, &mut scrubber);
    let mut out = String::new();
    for entry in entries {
        let line = match entry {
            Entry::Host(message) => json!({ "from": "host", "message": message }),
            Entry::Claude(message) => json!({ "from": "claude", "message": message }),
            Entry::Stderr(line) => json!({ "from": "stderr", "line": line }),
            Entry::Note(note) => json!({ "from": "recorder", "note": note }),
        };
        out.push_str(&scrubber.scrub(line).to_string());
        out.push('\n');
    }
    scrubber.assert_clean(&out);
    let dir = if outcome.is_ok() {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-stream")
    } else {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("claude-stream-failed")
    }
    .join(scenario);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("transcript.ndjson"), out).unwrap();
    // Claude Code keeps each session under a folder named for the repository.
    let sessions = Path::new(&std::env::var("HOME").unwrap())
        .join(".claude/projects")
        .join(repo.path.to_string_lossy().replace(['/', '.'], "-"));
    if sessions.is_dir() {
        std::fs::remove_dir_all(sessions).unwrap();
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

fn session_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Replaces machine paths, account details, and provider identifiers with placeholders.
struct Scrubber {
    replacements: Vec<(String, String)>,
    forbidden: Vec<String>,
    uuids: HashMap<String, String>,
    prefixed_ids: HashMap<&'static str, HashMap<String, String>>,
}

impl Scrubber {
    fn new(repo: &Path) -> Self {
        let repo = repo.to_string_lossy().into_owned();
        let home = std::env::var("HOME").unwrap();
        let user = std::env::var("USER").unwrap_or_default();
        let mut replacements = Vec::new();
        // The repository under every spelling Claude Code uses: canonical
        // (`/private/var/...` on macOS), the `/var` symlink, and the project
        // folder name Claude Code derives from it.
        let mut spellings = vec![repo.clone()];
        if let Some(rest) = repo.strip_prefix("/private") {
            spellings.push(rest.to_owned());
        }
        for spelling in spellings {
            replacements.push((
                spelling.replace(['/', '.'], "-"),
                "{{REPO_SLUG}}".to_owned(),
            ));
            replacements.push((spelling, "{{REPO}}".to_owned()));
        }
        replacements.push((home.replace(['/', '.'], "-"), "{{HOME_SLUG}}".to_owned()));
        replacements.push((home.clone(), "{{HOME}}".to_owned()));
        let mut forbidden = vec![home, "var/folders/".to_owned()];
        if !user.is_empty() {
            forbidden.push(format!("/{user}/"));
        }
        Self {
            replacements,
            forbidden,
            uuids: HashMap::new(),
            prefixed_ids: HashMap::new(),
        }
    }

    fn scrub(&mut self, value: Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.scrub_text(&text)),
            Value::Array(items) => {
                Value::Array(items.into_iter().map(|item| self.scrub(item)).collect())
            }
            Value::Object(fields) => Value::Object(
                fields
                    .into_iter()
                    .map(|(key, field)| {
                        let field = self.scrub_field(&key, field);
                        let key = self.scrub_text(&key);
                        (key, field)
                    })
                    .collect::<Map<_, _>>(),
            ),
            other => other,
        }
    }

    fn scrub_field(&mut self, key: &str, value: Value) -> Value {
        match (key, value) {
            ("account", Value::Object(account)) => {
                for field in ["email", "organization"] {
                    if let Some(raw) = account.get(field).and_then(Value::as_str)
                        && !raw.is_empty()
                    {
                        self.forbidden.push(raw.to_owned());
                    }
                }
                json!({
                    "email": "user@example.com",
                    "organization": "Example Organization",
                    "subscriptionType": "<scrubbed>",
                    "apiProvider": "firstParty",
                })
            }
            ("signature", Value::String(_)) => json!("<signature>"),
            ("pid", Value::Number(_)) => json!(12345),
            ("messaging_socket_path", Value::String(_)) => json!("<socket>"),
            ("resetsAt", Value::Number(_)) => json!(1_800_000_000),
            ("utilization", Value::Number(_)) => json!(0.0),
            (catalog, Value::Array(items)) if CATALOGS.contains(&catalog) => Value::Array(
                items
                    .into_iter()
                    .filter(|item| keep_catalog_item(catalog, item))
                    .take(CATALOG_SAMPLE)
                    .map(|item| self.scrub(item))
                    .collect(),
            ),
            (_key, value) => self.scrub(value),
        }
    }

    fn scrub_text(&mut self, text: &str) -> String {
        let scrubbed = self
            .replacements
            .iter()
            .fold(text.to_owned(), |text, (from, to)| text.replace(from, to));
        let scrubbed = scrub_claude_uid_paths(&scrubbed);
        let scrubbed = self.scrub_uuids(&scrubbed);
        self.scrub_anthropic_ids(&scrubbed)
    }

    fn scrub_uuids(&mut self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut index = 0;
        while let Some(tail) = text.get(index..) {
            if let Some(raw) = text.get(index..index + 36)
                && !index
                    .checked_sub(1)
                    .and_then(|prev| bytes.get(prev))
                    .is_some_and(u8::is_ascii_alphanumeric)
                && !bytes.get(index + 36).is_some_and(u8::is_ascii_alphanumeric)
                && is_uuid_slice(raw.as_bytes())
            {
                let next = self.uuids.len() + 1;
                let replacement = self
                    .uuids
                    .entry(raw.to_owned())
                    .or_insert_with(|| format!("00000000-0000-4000-8000-{next:012}"));
                out.push_str(replacement);
                index += 36;
            } else if let Some(ch) = tail.chars().next() {
                out.push(ch);
                index += ch.len_utf8();
            } else {
                break;
            }
        }
        out
    }

    fn scrub_anthropic_ids(&mut self, text: &str) -> String {
        let mut out = text.to_owned();
        for prefix in ["msg", "req", "toolu"] {
            let marker = format!("{prefix}_01");
            let mut rest = out.as_str();
            let mut rewritten = String::with_capacity(out.len());
            while let Some((before, after)) = rest.split_once(&marker) {
                let id_len = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
                let boundary_before = !before
                    .bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
                if boundary_before
                    && id_len >= 10
                    && let Some((suffix, remaining)) = after.split_at_checked(id_len)
                {
                    rewritten.push_str(before);
                    let raw = format!("{marker}{suffix}");
                    let table = self.prefixed_ids.entry(prefix).or_default();
                    let next = table.len() + 1;
                    let replacement = table
                        .entry(raw)
                        .or_insert_with(|| format!("{prefix}_{next:024}"));
                    rewritten.push_str(replacement);
                    rest = remaining;
                } else {
                    rewritten.push_str(before);
                    rewritten.push_str(&marker);
                    rest = after;
                }
            }
            rewritten.push_str(rest);
            out = rewritten;
        }
        out
    }

    fn assert_clean(&self, out: &str) {
        for needle in &self.forbidden {
            assert!(!out.contains(needle.as_str()), "unscrubbed {needle:?}");
        }
        for prefix in ["msg_01", "req_01", "toolu_01"] {
            assert!(!out.contains(prefix), "unscrubbed Anthropic id {prefix:?}");
        }
        assert!(!has_claude_uid_path(out), "unscrubbed claude UID path");
        let email = find_non_example_email(out);
        assert!(email.is_none(), "unscrubbed email: {email:?}");
    }
}

fn is_uuid_slice(slice: &[u8]) -> bool {
    slice.len() == 36
        && slice[8] == b'-'
        && slice[13] == b'-'
        && slice[18] == b'-'
        && slice[23] == b'-'
        && slice.iter().enumerate().all(|(i, b)| {
            matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_digit() || matches!(b, b'a'..=b'f')
        })
}

fn keep_catalog_item(catalog: &str, item: &Value) -> bool {
    match catalog {
        "agents" => item
            .as_str()
            .or_else(|| item.get("name").and_then(Value::as_str))
            .is_some_and(|name| BUILTIN_AGENTS.contains(&name)),
        "commands" | "skills" | "slash_commands" => false,
        "plugins" => item
            .get("path")
            .and_then(Value::as_str)
            .is_none_or(|path| path == "builtin"),
        _ => true,
    }
}

fn scrub_claude_uid_paths(text: &str) -> String {
    let mut out = text.to_owned();
    for prefix in ["/private/tmp/claude-", "/tmp/claude-"] {
        let mut rest = out.as_str();
        let mut rewritten = String::with_capacity(out.len());
        while let Some((before, after)) = rest.split_once(prefix) {
            rewritten.push_str(before);
            let tail = after.trim_start_matches(|ch: char| ch.is_ascii_digit());
            if tail.len() < after.len() {
                rewritten.push_str("/tmp/claude-{{UID}}");
                rest = tail;
            } else {
                rewritten.push_str(prefix);
                rest = after;
            }
        }
        rewritten.push_str(rest);
        out = rewritten;
    }
    out
}

fn has_claude_uid_path(text: &str) -> bool {
    let mut rest = text;
    while let Some((_before, after)) = rest.split_once("/tmp/claude-") {
        if after.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
            return true;
        }
        rest = after;
    }
    false
}

fn find_non_example_email(text: &str) -> Option<String> {
    let is_local =
        |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-');
    let is_domain = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-');
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('@') {
        let local: String = before
            .chars()
            .rev()
            .take_while(|&ch| is_local(ch))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let domain: String = after.chars().take_while(|&ch| is_domain(ch)).collect();
        if !local.is_empty() && domain.contains('.') && !domain.eq_ignore_ascii_case("example.com")
        {
            return Some(format!("{local}@{domain}"));
        }
        rest = after;
    }
    None
}

fn input_json_delta_key(entry: &Entry) -> Option<(String, Option<String>, u64)> {
    let Entry::Claude(message) = entry else {
        return None;
    };
    if message["type"] != "stream_event" {
        return None;
    }
    let event = &message["event"];
    if event["type"] != "content_block_delta" || event["delta"]["type"] != "input_json_delta" {
        return None;
    }
    let _partial = event["delta"]["partial_json"].as_str()?;
    Some((
        message["session_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        message["parent_tool_use_id"].as_str().map(str::to_owned),
        event["index"].as_u64()?,
    ))
}

/// Coalesces contiguous `input_json_delta` chunks when their combined JSON
/// contains a path or UID that would otherwise split across chunk boundaries.
fn coalesce_sensitive_deltas(entries: &[Entry], scrubber: &mut Scrubber) -> Vec<Entry> {
    let mut out = Vec::with_capacity(entries.len());
    let mut index = 0;
    while index < entries.len() {
        if let Some(key) = input_json_delta_key(&entries[index]) {
            let mut end = index + 1;
            while end < entries.len() && input_json_delta_key(&entries[end]).as_ref() == Some(&key)
            {
                end += 1;
            }
            let joined = entries[index..end]
                .iter()
                .filter_map(|entry| match entry {
                    Entry::Claude(message) => message["event"]["delta"]["partial_json"].as_str(),
                    _ => None,
                })
                .collect::<String>();
            let cleaned = scrubber.scrub_text(&joined);
            if cleaned == joined {
                out.extend_from_slice(&entries[index..end]);
            } else {
                let first_empty = matches!(
                    &entries[index],
                    Entry::Claude(message)
                        if message["event"]["delta"]["partial_json"].as_str() == Some("")
                );
                let template_index = if first_empty && index + 1 < end {
                    out.push(entries[index].clone());
                    index + 1
                } else {
                    index
                };
                let mut template = entries[template_index].clone();
                if let Entry::Claude(ref mut message) = template {
                    message["event"]["delta"]["partial_json"] = Value::String(cleaned);
                }
                out.push(template);
            }
            index = end;
        } else {
            out.push(entries[index].clone());
            index += 1;
        }
    }
    out
}

fn start(repo: &Repo, log: &Arc<Mutex<Log>>) -> Claude {
    let id = session_id();
    start_with(
        repo,
        log,
        MODEL,
        &["--permission-prompt-tool", "stdio", "--session-id", &id],
    )
}

fn start_with(repo: &Repo, log: &Arc<Mutex<Log>>, model: &str, extra: &[&str]) -> Claude {
    let mut claude = Claude::start(repo, log, model, extra);
    claude.initialize();
    claude
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn plain_reply() {
    record("plain-reply", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user("Reply with exactly: ok");
        let _result = claude.result();
        claude.finish();
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn subagent_activity() {
    record(
        "subagent-activity",
        &[("notes.txt", "hello\n")],
        |repo, log| {
            let mut claude = start_with(
                repo,
                log,
                MODEL,
                &["--allowedTools", "Agent,Task,Read,Bash"],
            );
            claude.user("Use one foreground Agent subagent (haiku) to read notes.txt with Read, then run sleep 5 with Bash, then report its contents. Do not do the work yourself. Reply done after it finishes.");
            let _result = claude.result();
            claude.finish();
            assert!(
                log.lock()
                    .unwrap()
                    .claude()
                    .any(|message| message["type"] == "assistant"
                        && message["parent_tool_use_id"].is_string())
            );
        },
    );
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn bash_command() {
    record("bash-command", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user("Use the Bash tool to run exactly `echo hello`, then reply with its output.");
        let _result = claude.result();
        claude.finish();
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn file_edit() {
    record("file-edit", &[("notes.txt", "hello\n")], |repo, log| {
        let mut claude = start(repo, log);
        claude.user("In notes.txt, change the word hello to goodbye. Use the Edit tool.");
        let request = claude.can_use_tool("Edit");
        claude.answer(
            &request,
            &json!({ "behavior": "allow", "updatedInput": request["request"]["input"] }),
        );
        let _result = claude.result();
        claude.finish();
        assert_eq!(
            std::fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
            "goodbye\n"
        );
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn approval_allowed() {
    record("approval-allowed", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user("Use the Bash tool to run exactly `touch probe.txt`. Then reply done.");
        let request = claude.can_use_tool("Bash");
        claude.answer(
            &request,
            &json!({ "behavior": "allow", "updatedInput": request["request"]["input"] }),
        );
        let _result = claude.result();
        claude.finish();
        assert!(repo.path.join("probe.txt").exists());
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn approval_denied() {
    record("approval-denied", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user(
            "Use the Bash tool to run exactly `touch probe.txt`. If it is refused, \
             don't retry; reply refused.",
        );
        let request = claude.can_use_tool("Bash");
        claude.answer(
            &request,
            &json!({ "behavior": "deny", "message": "The user declined this command." }),
        );
        let _result = claude.result();
        claude.finish();
        assert!(!repo.path.join("probe.txt").exists());
    });
}

/// Without `--permission-prompt-tool stdio`: no
/// `can_use_tool` reaches the host and the command is denied.
#[test]
#[ignore = "records real Claude Code traffic"]
fn approval_without_prompt_tool() {
    record("approval-without-prompt-tool", &[], |repo, log| {
        let id = session_id();
        let mut claude = start_with(repo, log, MODEL, &["--session-id", &id]);
        claude.user(
            "Use the Bash tool to run exactly `touch probe.txt`. If it is refused, \
             don't retry; reply refused.",
        );
        let _result = claude.result();
        claude.finish();
        assert!(!repo.path.join("probe.txt").exists());
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn ask_user_question() {
    record("ask-user-question", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user(
            "Use the AskUserQuestion tool to ask me one question: which color I prefer, \
             with the options red and blue. Then reply with just my answer.",
        );
        let request = claude.can_use_tool("AskUserQuestion");
        let input = request["request"]["input"].clone();
        let mut answers = Map::new();
        for question in input["questions"].as_array().unwrap() {
            let label = question["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|option| option["label"].as_str().unwrap())
                .find(|label| label.to_lowercase().contains("blue"))
                .unwrap();
            let _previous = answers.insert(
                question["question"].as_str().unwrap().to_owned(),
                json!(label),
            );
        }
        let mut updated = input.as_object().unwrap().clone();
        let _previous = updated.insert("answers".to_owned(), Value::Object(answers));
        claude.answer(
            &request,
            &json!({ "behavior": "allow", "updatedInput": updated }),
        );
        let result = claude.result();
        claude.finish();
        assert!(
            result["result"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("blue"),
            "{result}"
        );
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn ask_user_question_multi_select() {
    record("ask-user-question-multi-select", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user(
            "Use the AskUserQuestion tool to ask me one multi-select question: which \
             toppings I want, with the options cheese, olives and onions. Then reply with \
             just the toppings I chose, in a comma-separated list.",
        );
        let request = claude.can_use_tool("AskUserQuestion");
        let input = request["request"]["input"].clone();
        let mut answers = Map::new();
        for question in input["questions"].as_array().unwrap() {
            assert_eq!(question["multiSelect"], true, "{question}");
            let labels = question["options"]
                .as_array()
                .unwrap()
                .iter()
                .map(|option| option["label"].as_str().unwrap())
                .filter(|label| {
                    let label = label.to_lowercase();
                    label.contains("cheese") || label.contains("olive")
                })
                .collect::<Vec<_>>();
            assert_eq!(labels.len(), 2, "{question}");
            // How MergeTray sends several choices.
            let _previous = answers.insert(
                question["question"].as_str().unwrap().to_owned(),
                json!(labels.join(", ")),
            );
        }
        let mut updated = input.as_object().unwrap().clone();
        let _previous = updated.insert("answers".to_owned(), Value::Object(answers));
        claude.answer(
            &request,
            &json!({ "behavior": "allow", "updatedInput": updated }),
        );
        let result = claude.result();
        claude.finish();
        let reply = result["result"].as_str().unwrap().to_lowercase();
        assert!(
            reply.contains("cheese") && reply.contains("olive") && !reply.contains("onion"),
            "{result}"
        );
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn interrupt_mid_tool() {
    record("interrupt-mid-tool", &[], |repo, log| {
        let mut claude = start(repo, log);
        // Claude Code refuses a bare `sleep 30` ("use Monitor"), so chain it.
        claude.user("Use the Bash tool to run exactly `sleep 20; echo finished`. Then reply done.");
        let started = Instant::now();
        let _running = claude.until("the command to start", |message| {
            message["type"] == "system" && message["subtype"] == "task_started"
        });
        std::thread::sleep(Duration::from_secs(1));
        let id = claude.control(&json!({ "subtype": "interrupt" }));
        let _response = claude.until("the interrupt's response", |message| {
            message["type"] == "control_response" && message["response"]["request_id"] == id
        });
        let _result = claude.result();
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "not interrupted"
        );
        claude.finish();
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn steering() {
    record("steering", &[], |repo, log| {
        let mut claude = start(repo, log);
        claude.user("Use the Bash tool to run exactly `sleep 5`. Then reply done.");
        let _tool = claude.until("the Bash tool call", |message| {
            message["type"] == "assistant" && message["message"]["content"][0]["type"] == "tool_use"
        });
        claude.user("Also, in the same reply, tell me what 2 + 2 is.");
        // One result per user message, or one for both: wait for every result
        // until Claude Code goes quiet.
        let _first = claude.result();
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let pending = {
                let log = claude.log.lock().unwrap();
                log.claude()
                    .skip(log.seen)
                    .any(|message| message["type"] == "result")
            };
            if pending {
                let _next = claude.result();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        claude.finish();
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn turn_fails() {
    record("turn-fails", &[], |repo, log| {
        // An unknown model at launch fails the turn at the API. `set_model`
        // refuses one outright, so this records that refusal too.
        let id = session_id();
        let mut claude = start_with(
            repo,
            log,
            "claude-no-such-model",
            &["--permission-prompt-tool", "stdio", "--session-id", &id],
        );
        let id =
            claude.control(&json!({ "subtype": "set_model", "model": "claude-no-such-model" }));
        let _response = claude.until("the set_model response", |message| {
            message["type"] == "control_response" && message["response"]["request_id"] == id
        });
        claude.user("Reply with exactly: ok");
        let result = claude.result();
        claude.finish();
        assert_eq!(result["is_error"], true, "{result}");
    });
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn control_settings() {
    record(
        "control-settings",
        &[("notes.txt", "hello\n")],
        |repo, log| {
            let mut claude = start(repo, log);
            let model = claude.control(&json!({ "subtype": "set_model", "model": MODEL }));
            let mode = claude.control(&json!({
                "subtype": "set_permission_mode",
                "mode": "acceptEdits",
            }));
            // Claude Code may answer them out of order.
            for _ in 0..2 {
                let _response = claude.until("a control response", |message| {
                    message["type"] == "control_response"
                        && [&model, &mode]
                            .iter()
                            .any(|id| message["response"]["request_id"] == id.as_str())
                });
            }
            claude.user("In notes.txt, change the word hello to goodbye. Use the Edit tool.");
            let _result = claude.result();
            claude.finish();
            assert_eq!(
                std::fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "goodbye\n"
            );
        },
    );
}

#[test]
#[ignore = "records real Claude Code traffic"]
fn resume() {
    record("resume", &[], |repo, log| {
        let id = session_id();
        let mut first = start_with(
            repo,
            log,
            MODEL,
            &["--permission-prompt-tool", "stdio", "--session-id", &id],
        );
        // Not "remember": that has Claude Code write to its auto-memory.
        first.user("The code word is pineapple. Reply with exactly: ok");
        let _result = first.result();
        first.finish();

        let mut second = start_with(
            repo,
            log,
            MODEL,
            &["--permission-prompt-tool", "stdio", "--resume", &id],
        );
        second.user("What is the code word? Reply with just the word.");
        let result = second.result();
        second.finish();
        assert!(
            result["result"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("pineapple"),
            "{result}"
        );
    });
}
