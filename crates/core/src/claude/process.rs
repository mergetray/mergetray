//! One `claude -p` child process speaking stream-json over stdio.
//!
//! Prompts go in as JSON lines on stdin; everything Claude says comes back as
//! JSON lines on stdout, handed in order to an [`IncomingHandler`] on the
//! reader thread. Stderr is kept (the end of it) to explain an exit.

use std::sync::Arc;
#[cfg(test)]
use std::{
    path::Path,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

use mergetray_types::ids::SessionId;
use serde_json::{Value, json};

pub(crate) use crate::sessions::processes::{Incoming, Spawn};
use crate::sessions::processes::{JsonlChild, Supervised};

#[derive(Debug, Clone, thiserror::Error)]
pub enum ClaudeError {
    #[error("Claude Code stopped{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Closed(String),
    #[error("couldn't talk to Claude Code: {0}")]
    Io(String),
}

pub(crate) type IncomingHandler = Arc<dyn Fn(&ClaudeProcess, Incoming) + Send + Sync>;

pub(crate) struct ClaudeProcess {
    pub(crate) session_id: SessionId,
    /// Distinguishes this process from later ones for the same session.
    pub(crate) generation: u64,
    /// A process-wide contract; follow-ups must resume without it.
    pub(crate) has_output_schema: bool,
    child: JsonlChild,
}

impl std::fmt::Debug for ClaudeProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaudeProcess")
            .field("session_id", &self.session_id)
            .field("generation", &self.generation)
            .field("alive", &self.child.is_alive())
            .finish_non_exhaustive()
    }
}

impl Supervised for ClaudeProcess {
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

impl ClaudeProcess {
    /// Starts the process and its reader threads.
    pub(crate) fn spawn(
        spawn: &Spawn<'_>,
        session_id: SessionId,
        generation: u64,
        handler: IncomingHandler,
    ) -> Result<Arc<Self>, ClaudeError> {
        let (child, stdout) = JsonlChild::spawn(spawn, "claude").map_err(ClaudeError::Io)?;
        let process = Arc::new(Self {
            session_id,
            generation,
            child,
            has_output_schema: spawn.args.iter().any(|arg| arg == "--json-schema"),
        });
        JsonlChild::listen(
            &process,
            stdout,
            |process| &process.child,
            move |process, incoming| handler(process, incoming),
        )
        .map_err(ClaudeError::Io)?;
        Ok(process)
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.child.is_alive()
    }

    /// Whether MergeTray stopped the process (rather than it exiting).
    pub(crate) fn was_stopped(&self) -> bool {
        self.child.was_stopped()
    }

    /// Sends a person's message: Claude starts a turn on it.
    pub(crate) fn send_user_message(&self, text: &str) -> Result<(), ClaudeError> {
        self.write(&json!({
            "type": "user",
            "message": { "role": "user", "content": [{ "type": "text", "text": text }] },
            "parent_tool_use_id": null,
        }))
    }

    /// Stops the process on purpose. The reader then reports `Closed`.
    pub(crate) fn stop(&self) {
        self.child.stop();
    }

    pub(crate) fn request_usage(&self) -> Result<(), ClaudeError> {
        self.write(
            &json!({ "type": "control_request", "request_id": "mergetray-usage",
            "request": { "subtype": "get_usage", "skip_behaviors": true } }),
        )
    }

    pub(crate) fn respond(&self, request_id: &Value, response: &Value) -> Result<(), ClaudeError> {
        self.write(&json!({ "type": "control_response", "response": {
            "subtype": "success", "request_id": request_id, "response": response,
        } }))
    }

    pub(crate) fn respond_error(&self, request_id: &Value, error: &str) -> Result<(), ClaudeError> {
        self.write(&json!({ "type": "control_response", "response": {
            "subtype": "error", "request_id": request_id, "error": error,
        } }))
    }

    fn write(&self, message: &Value) -> Result<(), ClaudeError> {
        self.child
            .write(message, ClaudeError::Io, ClaudeError::Closed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_a_process_stops_its_shell_descendants() {
        let dir = tempfile::tempdir().unwrap();
        let process = ClaudeProcess::spawn(
            &Spawn {
                exe: Path::new("/bin/sh"),
                args: vec![
                    "-c".to_owned(),
                    "ps -o pgid= -p $$ | tr -d ' ' > group; echo $$ > pid; sh -c 'touch started; sleep 1; touch finished' & wait".to_owned(),
                ],
                cwd: Some(dir.path()),
                env: Vec::new(),
            },
            SessionId::generate(),
            1,
            Arc::new(|_, _| {}),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !dir.path().join("started").exists() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        let group = std::fs::read_to_string(dir.path().join("group")).unwrap();
        let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
        process.stop();
        assert_eq!(group.trim(), pid.trim());
        thread::sleep(Duration::from_millis(1500));
        assert!(
            !dir.path().join("finished").exists(),
            "the shell kept running after interruption"
        );
    }

    #[test]
    fn stopping_a_process_that_closed_stdout_but_kept_running() {
        let dir = tempfile::tempdir().unwrap();
        let (closed, on_closed) = mpsc::channel();
        let closed = Mutex::new(closed);
        let process = ClaudeProcess::spawn(
            &Spawn {
                exe: Path::new("/bin/sh"),
                args: vec!["-c".to_owned(), "exec >&-; sleep 30".to_owned()],
                cwd: Some(dir.path()),
                env: Vec::new(),
            },
            SessionId::generate(),
            1,
            Arc::new(move |_, incoming| {
                if matches!(incoming, Incoming::Closed { .. }) {
                    closed.lock().unwrap().send(()).unwrap();
                }
            }),
        )
        .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while process.is_alive() {
            assert!(std::time::Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        let (stopped, on_stopped) = mpsc::channel();
        let process_to_stop = Arc::clone(&process);
        let _stopper = thread::spawn(move || {
            process_to_stop.stop();
            stopped.send(()).unwrap();
        });
        on_stopped
            .recv_timeout(Duration::from_secs(5))
            .expect("stop hung while the reader waited for the exit");
        on_closed
            .recv_timeout(Duration::from_secs(5))
            .expect("the reader never reported the exit");
    }
}
