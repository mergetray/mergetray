//! One `pi --mode rpc` child process speaking JSONL over stdio.
//!
//! Commands go in as JSON lines on stdin. Stdout carries responses to
//! commands, session events, and extension UI requests, one JSON object per
//! LF-terminated line (split only on LF: Unicode line separators are valid
//! inside JSON strings). A response to a command MergeTray is waiting on goes
//! to its caller; everything else goes, in order, to an [`IncomingHandler`] on
//! the reader thread. Stderr is diagnostics only; its end explains an exit.

use std::collections::HashMap;
#[cfg(test)]
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::ids::SessionId;
pub(crate) use crate::sessions::processes::{Incoming, Spawn};
use crate::sessions::processes::{JsonlChild, Supervised, lock};

#[derive(Debug, Clone, thiserror::Error)]
pub enum PiError {
    #[error("Pi stopped{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Closed(String),
    #[error("couldn't talk to Pi: {0}")]
    Io(String),
    /// Pi refused a command; its own words.
    #[error("{0}")]
    Refused(String),
    #[error("Pi didn't answer {0} in time.")]
    Timeout(String),
}

pub(crate) type IncomingHandler = Arc<dyn Fn(&PiProcess, Incoming) + Send + Sync>;

type Waiters = HashMap<String, SyncSender<Result<Value, PiError>>>;

pub(crate) struct PiProcess {
    pub(crate) session_id: SessionId,
    /// Distinguishes this process from later ones for the same session.
    pub(crate) generation: u64,
    child: JsonlChild,
    /// Commands waiting for their response, by id.
    waiting: Mutex<Waiters>,
    next_id: AtomicU64,
    result_schema: Option<String>,
    started_prompt: AtomicBool,
}

impl std::fmt::Debug for PiProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PiProcess")
            .field("session_id", &self.session_id)
            .field("generation", &self.generation)
            .field("alive", &self.child.is_alive())
            .finish_non_exhaustive()
    }
}

impl Supervised for PiProcess {
    fn session_id(&self) -> SessionId {
        self.session_id
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    fn is_alive(&self) -> bool {
        Self::is_alive(self)
    }

    fn was_stopped(&self) -> bool {
        Self::was_stopped(self)
    }

    fn stop(&self) {
        Self::stop(self);
    }
}

impl PiProcess {
    /// Starts the process and its reader threads.
    pub(crate) fn spawn(
        spawn: &Spawn<'_>,
        session_id: SessionId,
        generation: u64,
        result_schema: Option<String>,
        handler: IncomingHandler,
    ) -> Result<Arc<Self>, PiError> {
        let (child, stdout) = JsonlChild::spawn(spawn, "pi").map_err(PiError::Io)?;
        let process = Arc::new(Self {
            session_id,
            generation,
            child,
            waiting: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            result_schema,
            started_prompt: AtomicBool::new(false),
        });
        JsonlChild::listen(
            &process,
            stdout,
            |process| &process.child,
            move |process, incoming| {
                match &incoming {
                    Incoming::Message(message) if process.answer(message) => return,
                    Incoming::Closed { reason } => process.close_waiters(reason),
                    Incoming::Message(_) => {}
                }
                handler(process, incoming);
            },
        )
        .map_err(PiError::Io)?;
        Ok(process)
    }

    pub(crate) fn prompt_for_turn(&self, text: &str) -> String {
        let first = !self.started_prompt.swap(true, Ordering::SeqCst);
        if first && let Some(schema) = &self.result_schema {
            crate::sessions::results::append_schema_instructions(text, schema)
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.child.is_alive()
    }

    /// Whether MergeTray stopped the process (rather than it exiting).
    pub(crate) fn was_stopped(&self) -> bool {
        self.child.was_stopped()
    }

    /// Sends a command and waits for its response's `data` (`null` if none).
    /// Pi's error, if it refuses, is returned as [`PiError::Refused`].
    pub(crate) fn request(&self, mut command: Value, timeout: Duration) -> Result<Value, PiError> {
        let id = format!(
            "mergetray-{}",
            self.next_id
                .fetch_add(1, Ordering::SeqCst)
                .saturating_add(1)
        );
        let name = command
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("a command")
            .to_owned();
        if let Value::Object(map) = &mut command {
            let _previous = map.insert("id".to_owned(), Value::String(id.clone()));
        }
        let (answer, answered) = mpsc::sync_channel(1);
        let _previous = lock(&self.waiting, PiError::Io)?.insert(id.clone(), answer);
        if let Err(error) = self.write(&command) {
            let _forgotten = lock(&self.waiting, PiError::Io)?.remove(&id);
            return Err(error);
        }
        let result = answered.recv_timeout(timeout);
        let _forgotten = lock(&self.waiting, PiError::Io)?.remove(&id);
        let response = match result {
            Ok(response) => response?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Err(PiError::Timeout(format!("`{name}`")));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(PiError::Closed(self.child.stderr()));
            }
        };
        if response.get("success").and_then(Value::as_bool) == Some(true) {
            return Ok(response.get("data").cloned().unwrap_or(Value::Null));
        }
        Err(PiError::Refused(
            response
                .get("error")
                .and_then(Value::as_str)
                .map_or_else(|| format!("Pi refused `{name}`."), ToOwned::to_owned),
        ))
    }

    /// Answers an extension UI request.
    pub(crate) fn respond_ui(&self, request_id: &Value, answer: &Value) -> Result<(), PiError> {
        let mut response = json!({ "type": "extension_ui_response", "id": request_id });
        if let (Value::Object(map), Value::Object(answer)) = (&mut response, answer) {
            map.extend(answer.clone());
        }
        self.write(&response)
    }

    /// Stops the process on purpose. The reader then reports `Closed`.
    pub(crate) fn stop(&self) {
        self.child.stop();
    }

    fn write(&self, message: &Value) -> Result<(), PiError> {
        self.child.write(message, PiError::Io, PiError::Closed)
    }

    /// A response to a command someone is waiting on, handed to them.
    fn answer(&self, message: &Value) -> bool {
        if message.get("type").and_then(Value::as_str) != Some("response") {
            return false;
        }
        let Some(id) = message.get("id").and_then(Value::as_str) else {
            return false;
        };
        let waiter = self
            .waiting
            .lock()
            .ok()
            .and_then(|mut waiting| waiting.remove(id));
        waiter.is_some_and(|waiter| {
            let _sent = waiter.try_send(Ok(message.clone()));
            true
        })
    }

    fn close_waiters(&self, reason: &str) {
        let waiters: Vec<_> = self
            .waiting
            .lock()
            .map_or_default(|mut waiting| waiting.drain().map(|(_, waiter)| waiter).collect());
        for waiter in waiters {
            let _sent = waiter.try_send(Err(PiError::Closed(reason.to_owned())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(dir: &Path, body: &str) -> Spawn<'static> {
        let path = dir.join("pi.sh");
        std::fs::write(&path, body).unwrap();
        Spawn {
            exe: Path::new("/bin/sh"),
            args: vec![path.display().to_string()],
            cwd: Some(Path::new("/")),
            env: Vec::new(),
        }
    }

    #[test]
    fn responses_reach_their_caller_and_records_split_only_on_lf() {
        let dir = tempfile::tempdir().unwrap();
        // Echoes a record holding U+2028, then answers the first command.
        let spawn = script(
            dir.path(),
            "printf '{\"type\":\"note\",\"text\":\"a\\342\\200\\250b\"}\\r\\n'\n\
             read line\n\
             printf '{\"id\":\"mergetray-1\",\"type\":\"response\",\"success\":true,\"data\":{\"ok\":1}}\\n'\n\
             read line\n\
             printf '{\"id\":\"mergetray-2\",\"type\":\"response\",\"success\":false,\"error\":\"No model\"}\\n'\n",
        );
        let (seen, notes) = mpsc::channel();
        let seen = Mutex::new(seen);
        let process = PiProcess::spawn(
            &spawn,
            SessionId::generate(),
            1,
            None,
            Arc::new(move |_, incoming| {
                if let Incoming::Message(message) = incoming {
                    seen.lock().unwrap().send(message).unwrap();
                }
            }),
        )
        .unwrap();
        let note = notes.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(note["text"], "a\u{2028}b");
        let data = process
            .request(json!({ "type": "get_state" }), Duration::from_secs(5))
            .unwrap();
        assert_eq!(data, json!({ "ok": 1 }));
        let refused = process
            .request(json!({ "type": "set_model" }), Duration::from_secs(5))
            .unwrap_err();
        assert_eq!(refused.to_string(), "No model");
        // A process that has exited can't be asked anything.
        let closed = process
            .request(json!({ "type": "get_state" }), Duration::from_secs(5))
            .unwrap_err();
        assert!(
            matches!(closed, PiError::Closed(_) | PiError::Io(_)),
            "{closed}"
        );
    }
}
