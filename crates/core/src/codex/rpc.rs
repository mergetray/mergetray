//! A JSON-RPC connection to a `codex app-server` child process over stdio.
//!
//! Messages are newline-delimited JSON objects without a `jsonrpc` field.
//! Responses are routed to the waiting request; notifications and requests
//! from the server go to an [`IncomingHandler`] on the reader thread, in order.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::sessions::processes::{Incoming as ChildEvent, JsonlChild, Spawn, lock};

#[derive(Debug, Clone, thiserror::Error)]
pub enum RpcError {
    #[error("Codex returned an error: {message}")]
    Remote { message: String },
    #[error("Codex stopped{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Closed(String),
    #[error("Codex didn't answer `{method}` within {seconds} seconds")]
    Timeout { method: String, seconds: u64 },
    #[error("couldn't talk to Codex: {0}")]
    Io(String),
    #[error("unexpected reply from Codex: {0}")]
    Protocol(String),
}

/// A message the server sent that isn't a response.
#[derive(Debug)]
pub(crate) enum Incoming {
    Notification {
        method: String,
        params: Value,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// The connection ended. Sent exactly once, last.
    Closed {
        reason: String,
    },
}

pub(crate) type IncomingHandler = Arc<dyn Fn(&RpcConnection, Incoming) + Send + Sync>;

type Waiter = Sender<Result<Value, RpcError>>;

pub(crate) struct RpcConnection {
    /// Distinguishes this connection from later ones after a restart; server
    /// request ids are only meaningful on the connection that sent them.
    pub(crate) generation: u64,
    user_agent: Mutex<String>,
    child: JsonlChild,
    closed: Mutex<bool>,
    close_done: Condvar,
    pending: Mutex<HashMap<i64, Waiter>>,
    next_id: AtomicI64,
    /// Provider threads loaded on this connection (started or resumed).
    loaded_threads: Mutex<HashSet<String>>,
    /// Unsubscribes sent and not yet waited for: thread id → the request.
    unloading: Mutex<HashMap<String, Sent>>,
}

/// A request written to Codex whose reply hasn't been read yet.
pub(crate) struct Sent {
    pub(crate) id: i64,
    method: String,
    reply: Receiver<Result<Value, RpcError>>,
}

impl fmt::Debug for RpcConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RpcConnection")
            .field("generation", &self.generation)
            .field("alive", &self.is_alive())
            .finish_non_exhaustive()
    }
}

impl RpcConnection {
    /// Starts `<exe> app-server --stdio` and the reader threads. Does not
    /// perform the `initialize` handshake; see [`RpcConnection::initialize`].
    pub(crate) fn spawn(
        exe: &Path,
        path_env: &str,
        generation: u64,
        handler: IncomingHandler,
    ) -> Result<Arc<Self>, RpcError> {
        let (child, stdout) = JsonlChild::spawn(
            &Spawn {
                exe,
                args: vec!["app-server".to_owned(), "--stdio".to_owned()],
                cwd: None,
                env: vec![("PATH", path_env.to_owned())],
            },
            "codex",
        )
        .map_err(RpcError::Io)?;

        let connection = Arc::new(Self {
            generation,
            user_agent: Mutex::new(String::new()),
            child,
            closed: Mutex::new(false),
            close_done: Condvar::new(),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(1),
            loaded_threads: Mutex::new(HashSet::new()),
            unloading: Mutex::new(HashMap::new()),
        });

        JsonlChild::listen(
            &connection,
            stdout,
            |rpc| &rpc.child,
            move |rpc, event| match event {
                ChildEvent::Message(message) => rpc.route(&message, &handler),
                ChildEvent::Closed { reason } => rpc.closed(reason, &handler),
            },
        )
        .map_err(RpcError::Io)?;
        Ok(connection)
    }

    /// The protocol handshake: `initialize`, then the `initialized` notification.
    pub(crate) fn initialize(&self, version: &str) -> Result<(), RpcError> {
        let result = self.request(
            "initialize",
            &json!({
                "clientInfo": { "name": "mergetray", "title": "MergeTray", "version": version },
                "capabilities": { "experimentalApi": true },
            }),
            Duration::from_secs(30),
        )?;
        result
            .get("userAgent")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .clone_into(&mut *lock(&self.user_agent, RpcError::Io)?);
        self.notify("initialized")
    }

    pub(crate) fn supports_observation(&self) -> Result<bool, RpcError> {
        Ok(user_agent_supports_observation(&lock(
            &self.user_agent,
            RpcError::Io,
        )?))
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.child.is_alive() && !self.child.was_stopped()
    }

    pub(crate) fn wait_for_close(&self) -> Result<(), RpcError> {
        let closed = lock(&self.closed, RpcError::Io)?;
        let (closed, _) = self
            .close_done
            .wait_timeout_while(closed, Duration::from_secs(5), |closed| !*closed)
            .map_err(|error| RpcError::Io(error.to_string()))?;
        if *closed {
            Ok(())
        } else {
            Err(RpcError::Closed(
                "previous connection is still closing".to_owned(),
            ))
        }
    }

    pub(crate) fn request(
        &self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        let sent = self.send(method, params)?;
        self.wait(sent, timeout)
    }

    pub(crate) fn send(&self, method: &str, params: &Value) -> Result<Sent, RpcError> {
        if !self.is_alive() {
            return Err(RpcError::Closed(self.child.stderr()));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, reply) = mpsc::channel();
        let _previous = lock(&self.pending, RpcError::Io)?.insert(id, tx);
        if let Err(error) = self.write(&json!({ "id": id, "method": method, "params": params })) {
            let _removed = lock(&self.pending, RpcError::Io)?.remove(&id);
            return Err(error);
        }
        Ok(Sent {
            id,
            method: method.to_owned(),
            reply,
        })
    }

    pub(crate) fn wait(&self, sent: Sent, timeout: Duration) -> Result<Value, RpcError> {
        match sent.reply.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                let _removed = lock(&self.pending, RpcError::Io)?.remove(&sent.id);
                Err(RpcError::Timeout {
                    method: sent.method,
                    seconds: timeout.as_secs(),
                })
            }
            Err(RecvTimeoutError::Disconnected) => Err(RpcError::Closed(self.child.stderr())),
        }
    }

    pub(crate) fn notify(&self, method: &str) -> Result<(), RpcError> {
        self.write(&json!({ "method": method }))
    }

    pub(crate) fn respond(&self, id: &Value, result: &Value) -> Result<(), RpcError> {
        self.write(&json!({ "id": id, "result": result }))
    }

    pub(crate) fn respond_error(
        &self,
        id: &Value,
        code: i64,
        message: &str,
    ) -> Result<(), RpcError> {
        self.write(&json!({ "id": id, "error": { "code": code, "message": message } }))
    }

    pub(crate) fn mark_loaded(&self, thread_id: &str) {
        if let Ok(mut loaded) = self.loaded_threads.lock() {
            let _new = loaded.insert(thread_id.to_owned());
        }
    }

    pub(crate) fn is_loaded(&self, thread_id: &str) -> bool {
        self.loaded_threads
            .lock()
            .is_ok_and(|loaded| loaded.contains(thread_id))
    }

    /// How many threads are loaded on this connection.
    pub(crate) fn loaded_count(&self) -> usize {
        self.loaded_threads
            .lock()
            .map_or_default(|loaded| loaded.len())
    }

    /// Unsubscribes from a thread whose turn ended, so Codex unloads it about
    /// a minute later (then sends `thread/closed`). One Codex process serves
    /// every session, and each loaded thread keeps dozens of files open in it,
    /// with its own MCP servers; unloading keeps it under its open-file limit.
    /// The next turn resumes the thread. Doesn't wait for the reply, because
    /// this runs on the reader thread; see [`RpcConnection::settle_unload`].
    pub(crate) fn unload(&self, thread_id: &str) {
        let Ok(mut loaded) = self.loaded_threads.lock() else {
            return;
        };
        if !loaded.remove(thread_id) {
            return;
        }
        // Still holding `loaded`, so no one sees the thread unloaded before
        // its unsubscribe can be waited for.
        match self.send("thread/unsubscribe", &json!({ "threadId": thread_id })) {
            Ok(sent) => {
                if let Ok(mut unloading) = self.unloading.lock() {
                    let _previous = unloading.insert(thread_id.to_owned(), sent);
                }
            }
            Err(error) => {
                tracing::warn!(%error, thread_id, "couldn't unsubscribe from a Codex thread");
            }
        }
        drop(loaded);
    }

    /// Waits for an unsubscribe still in flight, so a resume can't overtake it.
    pub(crate) fn settle_unload(&self, thread_id: &str, timeout: Duration) {
        let sent = self
            .unloading
            .lock()
            .ok()
            .and_then(|mut unloading| unloading.remove(thread_id));
        if let Some(sent) = sent
            && let Err(error) = self.wait(sent, timeout)
        {
            tracing::warn!(%error, thread_id, "Codex didn't confirm unsubscribing from a thread");
        }
    }

    /// Codex unloaded a thread; the next turn has to resume it.
    pub(crate) fn forget(&self, thread_id: &str) {
        if let Ok(mut loaded) = self.loaded_threads.lock() {
            let _removed = loaded.remove(thread_id);
        }
        // Its unsubscribe, if any, has been handled.
        if let Ok(mut unloading) = self.unloading.lock() {
            let _settled = unloading.remove(thread_id);
        }
    }

    /// The server's process id, while it runs.
    pub(crate) fn pid(&self) -> Option<u32> {
        self.child.pid()
    }

    /// Stops the server process. The reader then reports `Closed`.
    pub(crate) fn kill(&self) {
        self.child.stop();
    }

    fn write(&self, message: &Value) -> Result<(), RpcError> {
        self.child.write(message, RpcError::Io, RpcError::Closed)
    }

    fn closed(&self, reason: String, handler: &IncomingHandler) {
        if let Ok(mut pending) = self.pending.lock() {
            for (_, waiter) in pending.drain() {
                let _sent = waiter.send(Err(RpcError::Closed(reason.clone())));
            }
        }
        handler(self, Incoming::Closed { reason });
        if let Ok(mut closed) = self.closed.lock() {
            *closed = true;
            self.close_done.notify_all();
        }
    }

    fn route(&self, message: &Value, handler: &IncomingHandler) {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let id = message.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => handler(
                self,
                Incoming::Request {
                    id,
                    method,
                    params: message.get("params").cloned().unwrap_or(Value::Null),
                },
            ),
            (Some(method), None) => handler(
                self,
                Incoming::Notification {
                    method,
                    params: message.get("params").cloned().unwrap_or(Value::Null),
                },
            ),
            (None, Some(id)) => {
                let Some(id) = id.as_i64() else {
                    tracing::warn!(%id, "response with an id MergeTray didn't send");
                    return;
                };
                let waiter = self
                    .pending
                    .lock()
                    .ok()
                    .and_then(|mut pending| pending.remove(&id));
                let Some(waiter) = waiter else { return };
                let result = match message.get("error") {
                    Some(error) => Err(RpcError::Remote {
                        message: error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown error")
                            .to_owned(),
                    }),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                // The requester may have timed out and gone away.
                let _sent = waiter.send(result);
            }
            (None, None) => tracing::warn!("ignoring a message from Codex with no method or id"),
        }
    }
}

const MIN_OBSERVATION_CODEX_VERSION: (u64, u64, u64) = (0, 159, 2);

/// Whether the `initialize` `userAgent` reports Codex `0.159.2` or later.
fn user_agent_supports_observation(user_agent: &str) -> bool {
    user_agent.split_whitespace().any(|part| {
        let Some(version) = part.strip_prefix("mergetray/") else {
            return false;
        };
        let without_build = version.split('+').next().unwrap_or(version);
        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let (Some(major), Some(minor), Some(patch), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let (Ok(major), Ok(minor), Ok(patch)) = (
            major.parse::<u64>(),
            minor.parse::<u64>(),
            patch.parse::<u64>(),
        ) else {
            return false;
        };
        let parsed = (major, minor, patch);
        parsed > MIN_OBSERVATION_CODEX_VERSION
            || (parsed == MIN_OBSERVATION_CODEX_VERSION && prerelease.is_none())
    })
}

#[cfg(test)]
mod tests {
    use super::user_agent_supports_observation;

    #[test]
    fn observation_accepts_codex_0_159_2_and_newer_versions() {
        assert!(user_agent_supports_observation("mergetray/0.159.2"));
        assert!(user_agent_supports_observation(
            "mergetray/0.159.2 (Mac OS 15.0; arm64)"
        ));
        assert!(user_agent_supports_observation("mergetray/0.159.3"));
        assert!(user_agent_supports_observation("mergetray/0.160.0"));
        assert!(user_agent_supports_observation("mergetray/0.160.0-alpha.1"));
        assert!(user_agent_supports_observation("mergetray/0.159.2+build.4"));
        assert!(user_agent_supports_observation("mergetray/1.0.0"));
    }

    #[test]
    fn observation_rejects_older_prerelease_or_malformed_versions() {
        assert!(!user_agent_supports_observation(""));
        assert!(!user_agent_supports_observation("mergetray/0.159.1"));
        assert!(!user_agent_supports_observation("mergetray/0.158.99"));
        assert!(!user_agent_supports_observation(
            "mergetray/0.159.2-alpha.1"
        ));
        assert!(!user_agent_supports_observation("other/0.159.2"));
        assert!(!user_agent_supports_observation("mergetray/0.159"));
        assert!(!user_agent_supports_observation("mergetray/not-a-version"));
    }
}
