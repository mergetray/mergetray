//! Codex App Server: one supervised `codex app-server` process shared by all
//! sessions, started on first use and restarted on demand after it exits.

pub(crate) mod items;
pub(crate) mod rpc;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use mergetray_tools::env;
use mergetray_tools::process::ToolError;
use serde_json::{Value, json};

use self::rpc::{IncomingHandler, RpcConnection, RpcError};

pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub(crate) enum CodexError {
    #[error(transparent)]
    Rpc(#[from] RpcError),
    #[error(transparent)]
    Tool(#[from] ToolError),
    #[error("internal state lock was poisoned by an earlier failure")]
    LockPoisoned,
}

enum ServerState {
    Idle,
    Starting(Arc<StartAttempt>),
    Ready(Arc<RpcConnection>),
}

struct StartAttempt {
    /// Set once the child spawns so `shutdown()` can kill it during `initialize()`.
    connection: Mutex<Option<Arc<RpcConnection>>>,
    cancelled: AtomicBool,
    outcome: Mutex<Option<Result<Arc<RpcConnection>, RpcError>>>,
    done: Condvar,
}

impl StartAttempt {
    fn new() -> Self {
        Self {
            connection: Mutex::new(None),
            cancelled: AtomicBool::new(false),
            outcome: Mutex::new(None),
            done: Condvar::new(),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Ok(mut slot) = self.connection.lock()
            && let Some(connection) = slot.take()
        {
            connection.kill();
        }
    }

    fn attach(&self, connection: &Arc<RpcConnection>) -> bool {
        if self.cancelled.load(Ordering::SeqCst) {
            return false;
        }
        let Ok(mut slot) = self.connection.lock() else {
            return false;
        };
        if self.cancelled.load(Ordering::SeqCst) {
            return false;
        }
        *slot = Some(Arc::clone(connection));
        true
    }

    fn finish(&self, result: Result<Arc<RpcConnection>, RpcError>) {
        if let Ok(mut outcome) = self.outcome.lock() {
            *outcome = Some(result);
            self.done.notify_all();
        }
    }

    fn wait(&self) -> Result<Arc<RpcConnection>, CodexError> {
        let mut outcome = self
            .outcome
            .lock()
            .map_err(|_poisoned| CodexError::LockPoisoned)?;
        while outcome.is_none() {
            outcome = self
                .done
                .wait(outcome)
                .map_err(|_poisoned| CodexError::LockPoisoned)?;
        }
        match outcome.as_ref() {
            Some(Ok(connection)) => Ok(Arc::clone(connection)),
            Some(Err(error)) => Err(error.clone().into()),
            None => Err(CodexError::LockPoisoned),
        }
    }
}

struct AttemptGuard<'a> {
    server: &'a CodexServer,
    attempt: Arc<StartAttempt>,
    completed: bool,
}

impl AttemptGuard<'_> {
    fn succeed(&mut self, connection: Arc<RpcConnection>) {
        self.completed = true;
        self.attempt.finish(Ok(connection));
    }

    fn fail(&mut self, error: RpcError) {
        self.completed = true;
        if let Ok(mut current) = self.server.current.lock()
            && matches!(&*current, ServerState::Starting(active) if Arc::ptr_eq(active, &self.attempt))
        {
            *current = ServerState::Idle;
        }
        self.attempt.finish(Err(error));
    }
}

impl Drop for AttemptGuard<'_> {
    fn drop(&mut self) {
        if !self.completed {
            self.fail(RpcError::Closed("Codex startup aborted".to_owned()));
        }
    }
}

pub(crate) struct CodexServer {
    exe: Option<PathBuf>,
    path_env: String,
    handler: IncomingHandler,
    current: Mutex<ServerState>,
    generations: AtomicU64,
}

impl std::fmt::Debug for CodexServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodexServer")
            .field("exe", &self.exe)
            .finish_non_exhaustive()
    }
}

impl CodexServer {
    pub(crate) fn new(exe: Option<PathBuf>, path_env: String, handler: IncomingHandler) -> Self {
        Self {
            exe,
            path_env,
            handler,
            current: Mutex::new(ServerState::Idle),
            generations: AtomicU64::new(0),
        }
    }

    /// The running connection, starting Codex if needed. Never holds
    /// `self.current` across `wait_for_close()`, process spawn, or the
    /// 30-second RPC `initialize` handshake so `running()` and `shutdown()`
    /// remain non-blocking.
    pub(crate) fn connection(&self) -> Result<Arc<RpcConnection>, CodexError> {
        let (attempt, previous) = {
            let mut current = self
                .current
                .lock()
                .map_err(|_poisoned| CodexError::LockPoisoned)?;
            match &*current {
                ServerState::Ready(connection) if connection.is_alive() => {
                    return Ok(Arc::clone(connection));
                }
                ServerState::Starting(attempt) => {
                    let attempt = Arc::clone(attempt);
                    drop(current);
                    return attempt.wait();
                }
                ServerState::Ready(dead) => {
                    let dead = Arc::clone(dead);
                    let attempt = Arc::new(StartAttempt::new());
                    *current = ServerState::Starting(Arc::clone(&attempt));
                    (attempt, Some(dead))
                }
                ServerState::Idle => {
                    let attempt = Arc::new(StartAttempt::new());
                    *current = ServerState::Starting(Arc::clone(&attempt));
                    (attempt, None)
                }
            }
        };

        let mut guard = AttemptGuard {
            server: self,
            attempt: Arc::clone(&attempt),
            completed: false,
        };
        match self.start_connection(&attempt, previous.as_deref()) {
            Ok((generation, connection)) => {
                let committed = {
                    let mut current = self
                        .current
                        .lock()
                        .map_err(|_poisoned| CodexError::LockPoisoned)?;
                    if !attempt.cancelled.load(Ordering::SeqCst)
                        && matches!(&*current, ServerState::Starting(active) if Arc::ptr_eq(active, &attempt))
                    {
                        *current = ServerState::Ready(Arc::clone(&connection));
                        true
                    } else {
                        false
                    }
                };
                if !committed {
                    connection.kill();
                    let error = RpcError::Closed("Codex server is shutting down".to_owned());
                    guard.fail(error.clone());
                    return Err(error.into());
                }
                guard.succeed(Arc::clone(&connection));
                tracing::info!(generation, "Codex App Server started");
                Ok(connection)
            }
            Err((error, waiter_error)) => {
                guard.fail(waiter_error);
                Err(error)
            }
        }
    }

    fn start_connection(
        &self,
        attempt: &StartAttempt,
        previous: Option<&RpcConnection>,
    ) -> Result<(u64, Arc<RpcConnection>), (CodexError, RpcError)> {
        if let Some(dead) = previous {
            // Closing settles active sessions before a replacement starts.
            if let Err(error) = dead.wait_for_close() {
                return Err((error.clone().into(), error));
            }
        }
        if attempt.cancelled.load(Ordering::SeqCst) {
            let error = RpcError::Closed("Codex server is shutting down".to_owned());
            return Err((error.clone().into(), error));
        }
        let exe = env::locate(self.exe.as_deref(), "codex", &self.path_env).map_err(|error| {
            let waiter = RpcError::Io(error.to_string());
            (CodexError::from(error), waiter)
        })?;
        let generation = self.generations.fetch_add(1, Ordering::SeqCst) + 1;
        let connection =
            RpcConnection::spawn(&exe, &self.path_env, generation, Arc::clone(&self.handler))
                .map_err(|error| (error.clone().into(), error))?;
        if !attempt.attach(&connection) {
            connection.kill();
            let error = RpcError::Closed("Codex server is shutting down".to_owned());
            return Err((error.clone().into(), error));
        }
        if let Err(error) = connection.initialize(env!("CARGO_PKG_VERSION")) {
            connection.kill();
            return Err((error.clone().into(), error));
        }
        Ok((generation, connection))
    }

    /// The running connection, without starting one.
    pub(crate) fn running(&self) -> Option<Arc<RpcConnection>> {
        self.current
            .lock()
            .ok()
            .and_then(|current| match &*current {
                ServerState::Ready(connection) if connection.is_alive() => {
                    Some(Arc::clone(connection))
                }
                ServerState::Idle | ServerState::Starting(_) | ServerState::Ready(_) => None,
            })
    }

    pub(crate) fn shutdown(&self) {
        let state = self
            .current
            .lock()
            .ok()
            .map(|mut current| std::mem::replace(&mut *current, ServerState::Idle));
        match state {
            Some(ServerState::Ready(connection)) => connection.kill(),
            Some(ServerState::Starting(attempt)) => attempt.cancel(),
            Some(ServerState::Idle) | None => {}
        }
    }
}

/// Thread settings MergeTray uses for every session: work inside the
/// worktree, with boundary-crossing requests reviewed by Codex.
pub(crate) fn thread_settings(cwd: &str, writable_roots: &[String], brief: &str) -> Value {
    json!({
        "cwd": cwd,
        "sandbox": "workspace-write",
        "approvalPolicy": "on-request",
        "approvalsReviewer": "auto_review",
        "developerInstructions": brief,
        "serviceName": "mergetray",
        // Narrow git metadata paths (objects, worktree dir, current branch ref/log)
        // so `git commit` works without exposing `.git/config`, `.git/hooks/`, or
        // other streams' branches.
        "config": { "sandbox_workspace_write.writable_roots": writable_roots },
    })
}

pub(crate) fn text_input(text: &str) -> Value {
    json!([{ "type": "text", "text": text, "text_elements": [] }])
}

/// The model and effort in a `thread/settings/updated` notification.
pub(crate) fn updated_settings(params: &Value) -> (Option<&str>, Option<&str>) {
    let settings = params.get("threadSettings");
    let setting = |key: &str| {
        settings
            .and_then(|settings| settings.get(key))
            .and_then(Value::as_str)
    };
    (setting("model"), setting("effort"))
}

/// The message of an `error` notification, noting when Codex will retry.
pub(crate) fn error_detail(params: &Value) -> Option<String> {
    let message = params.pointer("/error/message").and_then(Value::as_str)?;
    let will_retry = params
        .get("willRetry")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Some(if will_retry {
        format!("{message} (Codex is retrying)")
    } else {
        message.to_owned()
    })
}

/// Reads a string at a JSON pointer, or fails with a protocol error.
pub(crate) fn required_str(value: &Value, pointer: &str) -> Result<String, RpcError> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| RpcError::Protocol(format!("missing {pointer}")))
}

/// The user's Codex home directory (`$CODEX_HOME`, or `~/.codex`).
pub(crate) fn default_codex_home() -> Option<PathBuf> {
    if let Some(codex_home) = std::env::var_os("CODEX_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(codex_home));
    }
    std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".codex"))
}

fn normalized_path_variants(path: &Path) -> Vec<PathBuf> {
    let cleaned: PathBuf = path.components().collect();
    let mut variants = Vec::new();
    if !cleaned.as_os_str().is_empty() {
        variants.push(cleaned);
    }
    if let Ok(canonical) = std::fs::canonicalize(path)
        && !variants.contains(&canonical)
    {
        variants.push(canonical);
    }
    variants
}

/// Whether Codex's own user config (`<codex_home>/config.toml`) already marks
/// any of `paths` as `trust_level = "trusted"`.
pub(crate) fn user_config_trusts_paths(codex_home: Option<&Path>, paths: &[&Path]) -> bool {
    let Some(codex_home) = codex_home else {
        return false;
    };
    let Ok(contents) = std::fs::read_to_string(codex_home.join("config.toml")) else {
        return false;
    };
    let Ok(parsed) = toml::from_str::<toml::Value>(&contents) else {
        return false;
    };
    let Some(projects) = parsed.get("projects").and_then(toml::Value::as_table) else {
        return false;
    };
    let candidates: Vec<PathBuf> = paths
        .iter()
        .flat_map(|path| normalized_path_variants(path))
        .collect();
    if candidates.is_empty() {
        return false;
    }
    projects.iter().any(|(key, entry)| {
        entry.get("trust_level").and_then(toml::Value::as_str) == Some("trusted")
            && normalized_path_variants(Path::new(key))
                .iter()
                .any(|variant| candidates.contains(variant))
    })
}

/// Enforces MergeTray's repository trust decision on a Codex thread's `config`
/// overrides by setting `projects.<path>.trust_level` to `"trusted"` or `"untrusted"`.
pub(crate) fn apply_project_trust(
    config: &mut serde_json::Map<String, Value>,
    cwd: &str,
    repository_clone_path: Option<&str>,
    trusted: bool,
) {
    let trust_level = if trusted { "trusted" } else { "untrusted" };
    let mut targets = BTreeSet::new();
    let _inserted = targets.insert(cwd.to_owned());
    for variant in normalized_path_variants(Path::new(cwd)) {
        if let Some(text) = variant.to_str() {
            let _inserted = targets.insert(text.to_owned());
        }
    }
    if !trusted && let Some(clone_path) = repository_clone_path {
        let _inserted = targets.insert(clone_path.to_owned());
        for variant in normalized_path_variants(Path::new(clone_path)) {
            if let Some(text) = variant.to_str() {
                let _inserted = targets.insert(text.to_owned());
            }
        }
    }
    let mut projects = config
        .remove("projects")
        .and_then(|value| {
            if let Value::Object(map) = value {
                Some(map)
            } else {
                None
            }
        })
        .unwrap_or_default();
    for path in targets {
        let _previous = projects.insert(path, json!({ "trust_level": trust_level }));
    }
    let _previous = config.insert("projects".to_owned(), Value::Object(projects));
}

#[cfg(test)]
mod tests {
    use mergetray_tools::test_support::write_executable;
    use std::time::Instant;

    use super::*;

    fn noop_handler() -> IncomingHandler {
        Arc::new(|_, _| {})
    }

    #[test]
    fn running_and_shutdown_do_not_block_during_initialize_handshake() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-hanging-codex");
        let marker = dir.path().join("handshake-started");
        write_executable(
            &script,
            format!(
                "#!/bin/sh\nread -r _line\ntouch '{}'\nsleep 30\n",
                marker.display()
            ),
        )
        .unwrap();

        let server = Arc::new(CodexServer::new(
            Some(script),
            "/usr/bin:/bin".to_owned(),
            noop_handler(),
        ));
        let starter_server = Arc::clone(&server);
        let starter = std::thread::spawn(move || starter_server.connection());

        let deadline = Instant::now() + Duration::from_secs(5);
        while !marker.exists() {
            assert!(
                Instant::now() < deadline,
                "fake codex never received initialize"
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let check_started = Instant::now();
        assert!(
            server.running().is_none(),
            "uninitialized connection must not be exposed as running"
        );
        assert!(
            check_started.elapsed() < Duration::from_millis(500),
            "running() blocked on initialize mutex: {:?}",
            check_started.elapsed()
        );

        let shutdown_started = Instant::now();
        server.shutdown();
        assert!(
            shutdown_started.elapsed() < Duration::from_millis(500),
            "shutdown() blocked on initialize mutex: {:?}",
            shutdown_started.elapsed()
        );

        let result = starter.join().unwrap();
        assert!(
            result.is_err(),
            "connection() should fail after shutdown kills handshake"
        );
        assert!(
            shutdown_started.elapsed() < Duration::from_secs(3),
            "starter did not wake promptly after shutdown: {:?}",
            shutdown_started.elapsed()
        );
    }

    #[test]
    fn concurrent_connection_callers_share_single_startup() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-slow-codex");
        let count_file = dir.path().join("spawns");
        write_executable(
            &script,
            format!(
                "#!/bin/sh\nprintf 'x\\n' >> '{}'\nread -r _init\nsleep 0.15\nprintf '{{\"id\":1,\"result\":{{\"userAgent\":\"mergetray/0.160.0\"}}}}\\n'\nwhile read -r _rest; do :; done\n",
                count_file.display()
            ),
        )
        .unwrap();

        let server = Arc::new(CodexServer::new(
            Some(script),
            "/usr/bin:/bin".to_owned(),
            noop_handler(),
        ));
        let s1 = Arc::clone(&server);
        let s2 = Arc::clone(&server);
        let t1 = std::thread::spawn(move || s1.connection());
        let t2 = std::thread::spawn(move || s2.connection());

        let c1 = t1.join().unwrap().unwrap();
        let c2 = t2.join().unwrap().unwrap();
        assert_eq!(c1.generation, c2.generation);
        assert!(server.running().is_some());
        let spawns = std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count();
        assert_eq!(spawns, 1, "expected a single codex process to be spawned");

        server.shutdown();
    }
}
