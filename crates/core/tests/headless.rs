//! Exercise the real executable and its stdio boundary with fake agents.
#![expect(
    clippy::unwrap_used,
    reason = "integration tests should fail loudly on unexpected state"
)]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use mergetray_core::test_support::write_executable;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Engine {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    events: VecDeque<Value>,
}

impl Engine {
    #[expect(
        clippy::disallowed_methods,
        reason = "Tests control the headless engine directly"
    )]
    fn spawn(dir: &TempDir) -> Child {
        let tools = dir.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        for (name, executable) in [
            ("codex", env!("CARGO_BIN_EXE_fake-codex-app-server")),
            ("claude", env!("CARGO_BIN_EXE_fake-claude")),
            ("pi", env!("CARGO_BIN_EXE_fake-pi")),
        ] {
            let path = tools.join(name);
            if !path.exists() {
                symlink(executable, path).unwrap();
            }
        }
        // Tool discovery asks the login shell for PATH. Never discover real agents.
        let shell = tools.join("shell");
        write_executable(&shell, "#!/bin/sh\nif [ \"$1\" = -ilc ]; then\n  printf '__MERGETRAY_VALUE_START__%s__MERGETRAY_VALUE_END__' \"$PATH\"\nelse\n  exec /bin/sh \"$@\"\nfi\n").unwrap();
        Command::new(env!("CARGO_BIN_EXE_mergetray-headless"))
            .args(["--data-dir", dir.path().to_str().unwrap()])
            .env("PATH", format!("{}:/usr/bin:/bin", tools.display()))
            .env("SHELL", shell)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env("MERGETRAY_FAKE_STATE_DIR", dir.path().join("fake-state"))
            .env("RUST_LOG", "warn")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }

    fn start(dir: &TempDir) -> Self {
        let mut child = Self::spawn(dir);
        let input = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (send, output) = mpsc::channel();
        let _reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if send
                    .send(serde_json::from_str(&line.unwrap()).unwrap())
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut engine = Self {
            child,
            input,
            output,
            events: VecDeque::new(),
        };
        let ready = engine.receive();
        assert_eq!(ready.get("event"), Some(&json!("ready")));
        assert!(ready.get("remoteHost").is_some(), "{ready}");
        engine
    }

    fn receive(&mut self) -> Value {
        self.events
            .pop_front()
            .unwrap_or_else(|| self.output.recv_timeout(Duration::from_secs(15)).unwrap())
    }

    fn request(&mut self, request: &Value) -> Value {
        writeln!(self.input.as_mut().unwrap(), "{request}").unwrap();
        loop {
            let message = self.output.recv_timeout(Duration::from_secs(15)).unwrap();
            if message.get("id") == request.get("id") {
                return message;
            }
            self.events.push_back(message);
        }
    }

    fn stop(&mut self, signal: Option<rustix::process::Signal>) {
        if let Some(signal) = signal {
            rustix::process::kill_process(rustix::process::Pid::from_child(&self.child), signal)
                .unwrap();
        } else {
            drop(self.input.take());
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "{status}");
                break;
            }
            assert!(Instant::now() < deadline, "headless engine did not stop");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _killed = rustix::process::kill_process(
            rustix::process::Pid::from_child(&self.child),
            rustix::process::Signal::KILL,
        );
        let _waited = self.child.wait();
    }
}

fn create(engine: &mut Engine) -> Value {
    let reply = engine.request(&json!({"id":1,"method":"dispatch","action":{
        "type":"create_stream","title":"Headless work","intent":"",
        "repositoryId":null,"parentId":null,"source":null,"localCheckout":false
    }}));
    assert!(reply.get("error").is_none(), "{reply}");
    reply.pointer("/result/stream/id").unwrap().clone()
}

#[test]
fn stdio_queries_actions_output_permissions_and_eof_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::start(&dir);
    writeln!(engine.input.as_mut().unwrap(), "broken JSON").unwrap();
    assert!(engine.receive().get("error").is_some());
    let stream = create(&mut engine);
    let streams = engine.request(&json!({"id":2,"method":"list_streams"}));
    assert_eq!(streams["result"][0]["stream"]["id"], stream);
    let denied = engine.request(&json!({"id":3,"method":"dispatch","action":{
        "type":"admit_workflow_run","workflowId":"00000000-0000-0000-0000-000000000001"
    }}));
    assert!(
        denied["error"]["message"]
            .as_str()
            .unwrap()
            .contains("automation"),
        "{denied}"
    );
    let spoofed = engine.request(&json!({"id":4,"method":"dispatch","actor":{"kind":"automation"},"action":{"type":"check_for_updates"}}));
    assert!(spoofed.get("error").is_some(), "{spoofed}");
    let session = engine.request(&json!({"id":5,"method":"dispatch","action":{
        "type":"start_session","streamId":stream,"provider":"codex",
        "executionPolicy":{"kind":"ordinary"},"prompt":"reply first","files":[],"model":null,"effort":null
    }}));
    let session_id = session["result"]["session"]["id"].clone();
    assert!(session_id.is_string(), "{session}");
    // Wait for the first turn to finish before asking for output while attached.
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        assert!(Instant::now() < deadline, "first turn did not finish");
        let detail =
            engine.request(&json!({"id":7,"method":"session_detail","sessionId":session_id}));
        if detail["result"]["summary"]["session"]["state"] == "idle" {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let attached =
        engine.request(&json!({"id":6,"method":"attach_session","sessionId":session_id}));
    assert!(attached["result"].is_u64(), "{attached}");
    let sent = engine.request(&json!({"id":8,"method":"dispatch","action":{
        "type":"send_follow_up","sessionId":session_id,"text":"reply streamed words","files":[],"model":null,"effort":null
    }}));
    assert!(sent.get("error").is_none(), "{sent}");
    let mut text = String::new();
    loop {
        let message = engine.receive();
        if message["event"] == "session" && message["sessionId"] == session_id {
            if let Some(delta) = message["data"]["delta"].as_str() {
                text.push_str(delta);
            }
            if message["data"]["type"] == "item_completed"
                && message["data"]["record"]["item"]["type"] == "agent_message"
            {
                break;
            }
        }
    }
    assert_eq!(text, "streamed words");
    let log = engine.request(&json!({"id":9,"method":"action_log","limit":20}));
    let records = log["result"].as_array().unwrap();
    assert!(
        records.iter().any(|entry| entry["kind"] == "create_stream"
            && entry["actor"] == "human"
            && entry["status"] == "succeeded"),
        "{log}"
    );
    assert!(
        records
            .iter()
            .any(|entry| entry["kind"] == "admit_workflow_run"
                && entry["actor"] == "human"
                && entry["status"] == "failed"),
        "{log}"
    );
    engine.stop(None);
    let mut restarted = Engine::start(&dir);
    let sessions = restarted
        .request(&json!({"id":10,"method":"stream_sessions","streamId":stream,"limit":10}));
    assert_eq!(sessions["result"][0]["session"]["id"], session_id);
    let detail =
        restarted.request(&json!({"id":11,"method":"session_detail","sessionId":session_id}));
    assert!(detail.to_string().contains("streamed words"), "{detail}");
    restarted.stop(None);
}

#[test]
fn stdio_serves_unified_core_requests_and_rejects_unknown_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::start(&dir);
    let stream = create(&mut engine);

    let detail = engine.request(&json!({"id": 2, "method": "stream_detail", "streamId": stream}));
    assert!(detail.get("error").is_none(), "{detail}");
    assert_eq!(detail["result"]["summary"]["stream"]["id"], stream);

    let settings = engine.request(&json!({"id": 3, "method": "settings"}));
    assert!(settings.get("error").is_none(), "{settings}");
    assert!(settings["result"].is_object(), "{settings}");

    let diagnostics = engine.request(&json!({"id": 4, "method": "diagnostics"}));
    assert!(diagnostics.get("error").is_none(), "{diagnostics}");
    assert!(
        diagnostics["result"]["databasePath"].is_string(),
        "{diagnostics}"
    );

    let env =
        engine.request(&json!({"id": 5, "method": "inspect_environment", "streamId": stream}));
    assert!(env.get("error").is_none(), "{env}");
    assert!(env["result"].is_null(), "{env}");

    let focus = engine.request(&json!({"id": 6, "method": "focus_stream", "streamId": stream}));
    assert!(focus.get("error").is_none(), "{focus}");
    assert!(focus["result"].is_null(), "{focus}");

    let bad_attach = engine.request(&json!({
        "id": 7,
        "method": "attach_session",
        "sessionId": "00000000-0000-0000-0000-000000000001",
        "extra": true
    }));
    assert!(bad_attach.get("error").is_some(), "{bad_attach}");

    writeln!(engine.input.as_mut().unwrap(), r#"{{"method":"settings"}}"#).unwrap();
    let missing_id = engine.receive();
    assert!(missing_id.get("error").is_some(), "{missing_id}");

    engine.stop(None);
}

#[test]
fn signals_stop_active_sessions_and_crash_recovery_releases_ownership() {
    let dir = tempfile::tempdir().unwrap();
    for signal in [
        rustix::process::Signal::TERM,
        rustix::process::Signal::INT,
        rustix::process::Signal::KILL,
    ] {
        let mut engine = Engine::start(&dir);
        let stream = create(&mut engine);
        let session = engine.request(&json!({"id":2,"method":"dispatch","action":{
            "type":"start_session","streamId":stream,"provider":"codex",
            "executionPolicy":{"kind":"ordinary"},"prompt":"hang","files":[],"model":null,"effort":null
        }}));
        let session_id = session["result"]["session"]["id"].clone();
        assert!(session_id.is_string(), "{session}");
        if signal == rustix::process::Signal::KILL {
            rustix::process::kill_process(
                rustix::process::Pid::from_child(&engine.child),
                rustix::process::Signal::KILL,
            )
            .unwrap();
            let _status = engine.child.wait().unwrap();
        } else {
            engine.stop(Some(signal));
        }
        let mut restarted = Engine::start(&dir);
        let detail =
            restarted.request(&json!({"id":3,"method":"session_detail","sessionId":session_id}));
        assert_eq!(
            detail["result"]["summary"]["session"]["state"], "interrupted",
            "{detail}"
        );
        restarted.stop(None);
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "Tests invoke the headless CLI binary directly"
)]
fn run_headless_cli(data_dir: &Path, tools: &Path, shell: &Path, extra_args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mergetray-headless"))
        .args(["--data-dir", data_dir.to_str().unwrap()])
        .args(extra_args)
        .env("PATH", format!("{}:/usr/bin:/bin", tools.display()))
        .env("SHELL", shell)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env("RUST_LOG", "info")
        .output()
        .unwrap()
}

fn run_headless_cli_ok(data_dir: &Path, tools: &Path, shell: &Path, extra_args: &[&str]) -> String {
    let output = run_headless_cli(data_dir, tools, shell, extra_args);
    assert!(
        output.status.success(),
        "args={extra_args:?} stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn setup_fake_stopped_tailscale_env(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let tools = root.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let shell = tools.join("shell");
    write_executable(
        &shell,
        "#!/bin/sh\nif [ \"$1\" = -ilc ]; then\n  printf '__MERGETRAY_VALUE_START__%s__MERGETRAY_VALUE_END__' \"$PATH\"\nelse\n  exec /bin/sh \"$@\"\nfi\n",
    )
    .unwrap();
    let fake_tailscale = tools.join("tailscale");
    write_executable(
        &fake_tailscale,
        "#!/bin/sh\nif [ \"$1\" = status ]; then\n  printf '{\"BackendState\":\"Stopped\",\"TailscaleIPs\":[]}'\n  exit 0\nfi\necho 'Tailscale is stopped.' >&2\nexit 1\n",
    )
    .unwrap();
    (tools, shell)
}

/// Matches `database()` in `mergetray-headless.rs` so tests work under both
/// debug (`cargo test`) and release (`cargo test --release`) profiles.
fn test_database_path(dir: &Path) -> std::path::PathBuf {
    dir.join(if cfg!(debug_assertions) {
        "mergetray-dev.sqlite"
    } else {
        "mergetray.sqlite"
    })
}

/// Ensures a spawned `serve` daemon is always terminated and reaped even if
/// startup or a test assertion fails before `SIGTERM`.
struct DaemonGuard(Option<Child>);

impl DaemonGuard {
    fn child_mut(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }

    fn stop_with_sigterm(mut self) -> Output {
        let child = self.0.take().unwrap();
        rustix::process::kill_process(
            rustix::process::Pid::from_child(&child),
            rustix::process::Signal::TERM,
        )
        .unwrap();
        child.wait_with_output().unwrap()
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _killed = rustix::process::kill_process(
                rustix::process::Pid::from_child(&child),
                rustix::process::Signal::KILL,
            );
            let _waited = child.wait();
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "Tests spawn the headless binary directly in serve mode"
)]
fn spawn_serve_daemon(data_dir: &Path, tools: &Path, shell: &Path) -> DaemonGuard {
    let mut daemon = DaemonGuard(Some(
        Command::new(env!("CARGO_BIN_EXE_mergetray-headless"))
            .args(["--data-dir", data_dir.to_str().unwrap(), "serve"])
            .env("PATH", format!("{}:/usr/bin:/bin", tools.display()))
            .env("SHELL", shell)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .env("RUST_LOG", "info")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    ));

    let admin_sock = test_database_path(data_dir).with_extension("admin.sock");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let exited = daemon.child_mut().try_wait().unwrap();
        if exited.is_some() {
            let mut err = String::new();
            let _read = daemon
                .child_mut()
                .stderr
                .take()
                .unwrap()
                .read_to_string(&mut err);
            assert!(
                exited.is_none(),
                "serve mode exited early ({exited:?}) on /dev/null stdin:\n{err}"
            );
        }
        if admin_sock.exists() && UnixStream::connect(&admin_sock).is_ok() {
            return daemon;
        }
        assert!(Instant::now() < deadline, "admin.sock did not appear");
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
fn remote_enable_rejects_a_symlink_without_touching_its_target() {
    let dir = tempfile::tempdir().unwrap();
    let (tools, shell) = setup_fake_stopped_tailscale_env(dir.path());
    let target = dir.path().join("data");
    std::fs::create_dir(&target).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
    let link = dir.path().join("link");
    symlink(&target, &link).unwrap();

    let output = run_headless_cli(&link, &tools, &shell, &["remote", "enable"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a regular directory"));
    assert_eq!(
        target.metadata().unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert!(target.read_dir().unwrap().next().is_none());
}

#[test]
fn serve_mode_ignores_stdin_eof_manages_remote_cli_and_stops_on_sigterm() {
    let dir = tempfile::tempdir().unwrap();
    let (tools, shell) = setup_fake_stopped_tailscale_env(dir.path());
    // Keep the directory path short enough for macOS's 103-byte Unix socket
    // `sun_path` limit after `/private` canonicalization.
    let data_dir = dir.path().join("d");
    let db_path = test_database_path(&data_dir);
    let cli = |args: &[&str]| run_headless_cli_ok(&data_dir, &tools, &shell, args);

    // 1. Offline status before initialization and offline enable before daemon start.
    let status = cli(&["remote", "status"]);
    assert!(
        status.contains("Engine: stopped (not initialized)"),
        "{status}"
    );
    assert!(
        status.contains("Tailscale: not running (Stopped)"),
        "{status}"
    );
    assert!(!db_path.exists());

    let enabled = cli(&["remote", "enable", "--port", "48111"]);
    assert!(
        enabled.contains("Remote access enabled (port 48111)."),
        "{enabled}"
    );
    assert!(
        enabled.contains("Tailscale: not running (Stopped)"),
        "{enabled}"
    );

    // 2. Start `serve` with stdin connected to /dev/null (as under launchd/systemd).
    let mut daemon = spawn_serve_daemon(&data_dir, &tools, &shell);
    let admin_sock = db_path.with_extension("admin.sock");
    let control_sock = db_path.with_extension("control.sock");
    assert_eq!(
        std::fs::symlink_metadata(&admin_sock)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(daemon.child_mut().try_wait().unwrap().is_none());

    // 3. Control socket remains isolated from remote admin requests.
    let mut ctrl = UnixStream::connect(&control_sock).unwrap();
    ctrl.write_all(br#"{"command":"enable"}"#).unwrap();
    ctrl.shutdown(Shutdown::Write).unwrap();
    let mut ctrl_reply = String::new();
    let _read = ctrl.read_to_string(&mut ctrl_reply).unwrap();
    assert!(ctrl_reply.contains("Missing token"), "{ctrl_reply}");

    // 4. Live CLI commands talk to the running `serve` daemon.
    let status = cli(&["remote", "status"]);
    assert!(status.contains("Engine: running"), "{status}");
    assert!(status.contains("Version: "), "{status}");
    assert!(
        status.contains("Remote access: enabled (port 48111)"),
        "{status}"
    );
    assert!(status.contains("Host listener: error:"), "{status}");
    assert!(
        status.contains("Tailscale: not running (Stopped)"),
        "{status}"
    );

    let pair = cli(&["remote", "pair"]);
    assert!(pair.contains("Pairing code: "), "{pair}");
    assert!(pair.contains("Warning: host listener error:"), "{pair}");
    assert_eq!(
        cli(&["remote", "pair", "--cancel"]).trim(),
        "Pairing code cancelled."
    );
    assert_eq!(cli(&["remote", "devices"]).trim(), "No paired devices.");
    assert_eq!(
        cli(&["remote", "disable"]).trim(),
        "Remote access disabled."
    );

    let status = cli(&["remote", "status"]);
    assert!(
        status.contains("Remote access: disabled (port 48111)"),
        "{status}"
    );
    assert!(status.contains("Host listener: disabled"), "{status}");

    // 5. SIGTERM shuts down cleanly and startup logs surfaced the listener error.
    let output = daemon.stop_with_sigterm();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "serve mode wrote to stdout");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("could not start the remote access listener"),
        "{stderr}"
    );
    assert!(
        !admin_sock.exists(),
        "admin.sock should be cleaned up on exit"
    );
}
