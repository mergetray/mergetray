//! Terminal sessions: PTY-backed shells and agent CLIs owned by the app process.
//!
//! Each terminal has a reader thread (PTY output into scrollback and the
//! attached sink) and a waiter thread (process exit). Exits are reported on a
//! channel so the core can persist them; the manager itself never touches the
//! database. An exit hook runs first, before the terminal stops reading as
//! running, for anything that must not lag behind that.

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::device::DeviceIdentity;
use crate::domain::TerminalEndReason;
use crate::error::CoreError;
use crate::ids::{DeviceId, StreamId, TerminalId};

/// Scrollback kept per terminal. Older output is dropped a line at a time.
pub(crate) const SCROLLBACK_LIMIT: usize = 512 * 1024;

/// What an attached viewer receives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum TerminalEvent {
    /// Output bytes, base64-encoded (PTY output is not guaranteed to be UTF-8
    /// at chunk boundaries).
    Output {
        data: String,
    },
    Exited {
        code: Option<i32>,
    },
    /// Another viewer has the terminal now, on the named device.
    TakenOver {
        device_id: DeviceId,
        device_name: String,
    },
}

impl TerminalEvent {
    pub(crate) fn output(bytes: &[u8]) -> Self {
        Self::Output {
            data: BASE64.encode(bytes),
        }
    }

    fn taken_over(device: &DeviceIdentity) -> Self {
        Self::TakenOver {
            device_id: device.id,
            device_name: device.name.clone(),
        }
    }

    /// Whether the viewer that receives this gets nothing more.
    pub(crate) const fn ends_view(&self) -> bool {
        matches!(self, Self::Exited { .. } | Self::TakenOver { .. })
    }
}

/// Receives terminal events for one viewer. Called with the terminal's state
/// locked, so it must not block; a transport's non-blocking send is ideal.
pub type TerminalSink = Arc<dyn Fn(TerminalEvent) + Send + Sync>;

/// Terminal persistence work, including its shutdown signal.
#[derive(Debug)]
pub(crate) enum TerminalMessage {
    Exited(TerminalExit),
    Shutdown,
}

/// Sent when a terminal's process ends.
#[derive(Debug)]
pub(crate) struct TerminalExit {
    pub id: TerminalId,
    /// `None` for a setup terminal, which belongs to no stream and isn't saved.
    pub stream_id: Option<StreamId>,
    pub code: Option<i32>,
    pub reason: TerminalEndReason,
    pub scrollback: Vec<u8>,
}

pub(crate) struct SpawnRequest<'a> {
    /// What to run in the terminal.
    pub program: &'a Path,
    pub args: Vec<String>,
    pub cwd: &'a Path,
    pub env: Vec<(&'a str, String)>,
    pub rows: u16,
    pub cols: u16,
    /// Typed into the shell once its prompt is up, without pressing Return.
    pub input: Option<&'a str>,
}

/// Who is looking at a terminal. There is one viewer at a time.
struct Viewer {
    token: u64,
    device: DeviceIdentity,
    sink: TerminalSink,
}

/// What came of asking to view a terminal.
pub(crate) enum Attachment {
    /// Attached, with the token that detaches it.
    Attached(u64),
    /// A resuming viewer found another device viewing the terminal.
    HeldElsewhere,
    /// The viewer went away before it was attached.
    Unwanted,
    NotRunning,
}

#[derive(Default)]
struct Shared {
    scrollback: Vec<u8>,
    viewer: Option<Viewer>,
    /// Scrollback changed since it was last persisted.
    dirty: bool,
    /// Set when the core ends the terminal, so the exit is attributed correctly.
    ending: Option<TerminalEndReason>,
    /// Told about output while typed input waits for the shell to go quiet.
    output_signal: Option<Sender<()>>,
}

struct Live {
    stream_id: Option<StreamId>,
    master: Box<dyn MasterPty + Send>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    shared: Arc<Mutex<Shared>>,
}

type LiveMap = Arc<Mutex<HashMap<TerminalId, Live>>>;

pub(crate) struct TerminalManager {
    live: LiveMap,
    exits: Sender<TerminalMessage>,
    /// Source of attachment tokens, so a stale detach can't remove a newer viewer.
    attachments: AtomicU64,
}

impl fmt::Debug for TerminalManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.live.lock().map_or(0, |live| live.len());
        f.debug_struct("TerminalManager")
            .field("live", &count)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<MutexGuard<'_, T>, CoreError> {
    mutex.lock().map_err(|_poisoned| CoreError::LockPoisoned)
}

/// A PTY size with sane minimums; pixel sizes aren't used.
fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows: rows.max(2),
        cols: cols.max(10),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn pty_error(context: &str, error: &impl fmt::Display) -> CoreError {
    CoreError::Terminal(format!("{context}: {error}"))
}

impl TerminalManager {
    pub(crate) fn new(exits: Sender<TerminalMessage>) -> Self {
        Self {
            live: Arc::new(Mutex::new(HashMap::new())),
            exits,
            attachments: AtomicU64::new(1),
        }
    }

    pub(crate) fn spawn(
        &self,
        id: TerminalId,
        stream_id: Option<StreamId>,
        request: &SpawnRequest<'_>,
    ) -> Result<(), CoreError> {
        let pair = native_pty_system()
            .openpty(pty_size(request.rows, request.cols))
            .map_err(|error| pty_error("could not open a terminal", &error))?;

        let mut command = CommandBuilder::new(request.program);
        command.args(&request.args);
        command.cwd(request.cwd);
        for key in crate::tools::env::child_env_removals() {
            command.env_remove(key);
        }
        for (key, value) in &request.env {
            command.env(key, value);
        }
        let mut child = pair.slave.spawn_command(command).map_err(|error| {
            pty_error(
                &format!("could not start {}", request.program.display()),
                &error,
            )
        })?;
        // Our copy of the slave must close so the reader sees EOF when the shell exits.
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| pty_error("could not read from the terminal", &error))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| pty_error("could not write to the terminal", &error))?;
        let killer = child.clone_killer();
        let (output_tx, output_rx) = mpsc::channel::<()>();
        let shared = Arc::new(Mutex::new(Shared {
            output_signal: request.input.map(|_| output_tx),
            ..Shared::default()
        }));

        let _previous = lock(&self.live)?.insert(
            id,
            Live {
                stream_id,
                master: pair.master,
                writer: Arc::new(Mutex::new(writer)),
                killer,
                shared: Arc::clone(&shared),
            },
        );

        let (reader_done_tx, reader_done_rx) = mpsc::channel::<()>();
        let reader_shared = Arc::clone(&shared);
        let _reader = thread::Builder::new()
            .name(format!("terminal-reader-{id}"))
            .spawn(move || {
                read_output(reader, &reader_shared);
                // The waiter may already have given up waiting; that's fine.
                let _sent = reader_done_tx.send(());
            })
            .map_err(|error| pty_error("could not start the output reader", &error))?;

        if let Some(input) = request.input {
            self.type_at_prompt(id, input, output_rx, Arc::clone(&shared))?;
        }

        let live = Arc::clone(&self.live);
        let exits = self.exits.clone();
        let _waiter = thread::Builder::new()
            .name(format!("terminal-waiter-{id}"))
            .spawn(move || {
                let code = child
                    .wait()
                    .ok()
                    .and_then(|status| i32::try_from(status.exit_code()).ok());
                // Give the reader a moment to drain final output. A background
                // process holding the PTY open must not block us forever.
                let _drained = reader_done_rx.recv_timeout(Duration::from_millis(500));
                let _removed = live.lock().ok().and_then(|mut live| live.remove(&id));
                let (reason, scrollback) = match shared.lock() {
                    Ok(mut state) => {
                        if let Some(viewer) = &state.viewer {
                            (viewer.sink)(TerminalEvent::Exited { code });
                        }
                        state.dirty = false;
                        (
                            state.ending.unwrap_or(TerminalEndReason::Exited),
                            std::mem::take(&mut state.scrollback),
                        )
                    }
                    Err(_poisoned) => (TerminalEndReason::Exited, Vec::new()),
                };
                // The receiver is gone only when the core is shutting down.
                let _sent = exits.send(TerminalMessage::Exited(TerminalExit {
                    id,
                    stream_id,
                    code,
                    reason,
                    scrollback,
                }));
            })
            .map_err(|error| pty_error("could not start the exit watcher", &error))?;
        Ok(())
    }

    /// Types `input` into the terminal once the shell's startup output goes
    /// quiet, without pressing Return. Typed any earlier, the terminal echoes it
    /// before the prompt, and zsh then starts the prompt on a fresh line.
    fn type_at_prompt(
        &self,
        id: TerminalId,
        input: &str,
        output: mpsc::Receiver<()>,
        shared: Arc<Mutex<Shared>>,
    ) -> Result<(), CoreError> {
        const QUIET: Duration = Duration::from_millis(250);
        const MOST: Duration = Duration::from_secs(5);
        let input = input.as_bytes().to_vec();
        let live = Arc::clone(&self.live);
        let _typist = thread::Builder::new()
            .name(format!("terminal-input-{id}"))
            .spawn(move || {
                // A shell that never prints, or never stops, still gets the input.
                let deadline = Instant::now() + MOST;
                if output.recv_timeout(MOST).is_ok() {
                    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                        if output.recv_timeout(QUIET.min(left)).is_err() {
                            break;
                        }
                    }
                }
                if let Ok(mut state) = shared.lock() {
                    state.output_signal = None;
                }
                let writer = live
                    .lock()
                    .ok()
                    .and_then(|live| live.get(&id).map(|terminal| Arc::clone(&terminal.writer)));
                if let Some(writer) = writer
                    && let Ok(mut writer) = writer.lock()
                    && let Err(error) = writer.write_all(&input).and_then(|()| writer.flush())
                {
                    tracing::warn!(%id, %error, "could not type into a terminal");
                }
            })
            .map_err(|error| pty_error("could not start the input writer", &error))?;
        Ok(())
    }

    /// Attaches a viewer, replacing any previous one. The current scrollback is
    /// sent first, under the same lock as live output, so nothing is lost or
    /// duplicated. The replaced viewer receives [`TerminalEvent::TakenOver`]
    /// naming `device`. When `resume` is set, a terminal that another device is
    /// viewing stays there, and it's `sink` that receives the event. `wanted` is
    /// asked at the moment of replacing, so a viewer that has already gone
    /// can't take the terminal from one that came after it.
    pub(crate) fn attach(
        &self,
        id: TerminalId,
        device: DeviceIdentity,
        resume: bool,
        sink: TerminalSink,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Attachment, CoreError> {
        let Some(shared) = lock(&self.live)?
            .get(&id)
            .map(|live| Arc::clone(&live.shared))
        else {
            return Ok(Attachment::NotRunning);
        };
        let token = self.attachments.fetch_add(1, Ordering::SeqCst);
        let mut state = lock(&shared)?;
        if !wanted() {
            return Ok(Attachment::Unwanted);
        }
        if resume
            && let Some(holder) = &state.viewer
            && holder.device.id != device.id
        {
            sink(TerminalEvent::taken_over(&holder.device));
            return Ok(Attachment::HeldElsewhere);
        }
        sink(TerminalEvent::output(&state.scrollback));
        let taken_over = TerminalEvent::taken_over(&device);
        let replaced = state.viewer.replace(Viewer {
            token,
            device,
            sink,
        });
        if let Some(previous) = replaced {
            (previous.sink)(taken_over);
        }
        Ok(Attachment::Attached(token))
    }

    /// Detaches the viewer holding `token`. A viewer attached since is kept.
    pub(crate) fn detach(&self, id: TerminalId, token: u64) -> Result<(), CoreError> {
        let shared = lock(&self.live)?
            .get(&id)
            .map(|live| Arc::clone(&live.shared));
        if let Some(shared) = shared {
            let mut state = lock(&shared)?;
            if state
                .viewer
                .as_ref()
                .is_some_and(|viewer| viewer.token == token)
            {
                state.viewer = None;
            }
        }
        Ok(())
    }

    pub(crate) fn write(&self, id: TerminalId, data: &[u8]) -> Result<(), CoreError> {
        let writer = {
            let live = lock(&self.live)?;
            Arc::clone(
                &live
                    .get(&id)
                    .ok_or_else(|| CoreError::not_found("Running terminal", &id))?
                    .writer,
            )
        };
        let mut writer = lock(&writer)?;
        writer
            .write_all(data)
            .and_then(|()| writer.flush())
            .map_err(|error| pty_error("could not send input", &error))
    }

    pub(crate) fn resize(&self, id: TerminalId, rows: u16, cols: u16) -> Result<(), CoreError> {
        let live = lock(&self.live)?;
        let terminal = live
            .get(&id)
            .ok_or_else(|| CoreError::not_found("Running terminal", &id))?;
        terminal
            .master
            .resize(pty_size(rows, cols))
            .map_err(|error| pty_error("could not resize", &error))
    }

    /// Ends a running terminal. Its exit is reported through the exit channel.
    pub(crate) fn end(&self, id: TerminalId, reason: TerminalEndReason) -> Result<(), CoreError> {
        let mut live = lock(&self.live)?;
        let terminal = live
            .get_mut(&id)
            .ok_or_else(|| CoreError::not_found("Running terminal", &id))?;
        lock(&terminal.shared)?.ending = Some(reason);
        terminal
            .killer
            .kill()
            .map_err(|error| pty_error("could not stop the shell", &error))
    }

    pub(crate) fn is_running(&self, id: TerminalId) -> Result<bool, CoreError> {
        Ok(lock(&self.live)?.contains_key(&id))
    }

    /// Whether `id` is a running setup terminal, which belongs to no stream.
    pub(crate) fn is_setup(&self, id: TerminalId) -> Result<bool, CoreError> {
        Ok(lock(&self.live)?
            .get(&id)
            .is_some_and(|live| live.stream_id.is_none()))
    }

    /// Running setup terminals, which belong to no stream.
    pub(crate) fn running_setup(&self) -> Result<Vec<TerminalId>, CoreError> {
        Ok(lock(&self.live)?
            .iter()
            .filter(|(_, live)| live.stream_id.is_none())
            .map(|(id, _)| *id)
            .collect())
    }

    pub(crate) fn running_for_stream(
        &self,
        stream_id: StreamId,
    ) -> Result<Vec<TerminalId>, CoreError> {
        Ok(lock(&self.live)?
            .iter()
            .filter(|(_, live)| live.stream_id == Some(stream_id))
            .map(|(id, _)| *id)
            .collect())
    }

    /// Streams that currently have at least one running terminal.
    pub(crate) fn running_stream_ids(
        &self,
    ) -> Result<std::collections::HashSet<StreamId>, CoreError> {
        Ok(lock(&self.live)?
            .values()
            .filter_map(|live| live.stream_id)
            .collect())
    }

    /// The current scrollback of a running terminal.
    pub(crate) fn scrollback(&self, id: TerminalId) -> Result<Option<Vec<u8>>, CoreError> {
        let Some(shared) = lock(&self.live)?
            .get(&id)
            .map(|live| Arc::clone(&live.shared))
        else {
            return Ok(None);
        };
        Ok(Some(lock(&shared)?.scrollback.clone()))
    }

    /// Scrollback of running stream terminals that changed since the last call.
    pub(crate) fn take_dirty_scrollback(&self) -> Result<Vec<(TerminalId, Vec<u8>)>, CoreError> {
        let shared: Vec<(TerminalId, Arc<Mutex<Shared>>)> = lock(&self.live)?
            .iter()
            .filter(|(_, live)| live.stream_id.is_some())
            .map(|(id, live)| (*id, Arc::clone(&live.shared)))
            .collect();
        let mut dirty = Vec::new();
        for (id, shared) in shared {
            let mut state = lock(&shared)?;
            if state.dirty {
                state.dirty = false;
                dirty.push((id, state.scrollback.clone()));
            }
        }
        Ok(dirty)
    }

    /// Ends every running terminal because the app is quitting. Returns the
    /// stream terminals' final scrollback so the caller can persist it without waiting.
    pub(crate) fn end_all(&self) -> Result<Vec<(TerminalId, Vec<u8>)>, CoreError> {
        let mut live = lock(&self.live)?;
        let mut ended = Vec::new();
        for (id, terminal) in live.iter_mut() {
            let scrollback = {
                let mut state = lock(&terminal.shared)?;
                state.ending = Some(TerminalEndReason::AppQuit);
                state.scrollback.clone()
            };
            if let Err(error) = terminal.killer.kill() {
                tracing::warn!(%id, %error, "could not stop a terminal while quitting");
            }
            if terminal.stream_id.is_some() {
                ended.push((*id, scrollback));
            }
        }
        Ok(ended)
    }
}

fn read_output(mut reader: Box<dyn Read + Send>, shared: &Mutex<Shared>) {
    let mut buffer = [0_u8; 8192];
    loop {
        let count = match reader.read(&mut buffer) {
            // EOF, or EIO once the shell has exited: either way, we're done.
            Ok(0) | Err(_) => return,
            Ok(count) => count,
        };
        let Some(chunk) = buffer.get(..count) else {
            return;
        };
        let Ok(mut state) = shared.lock() else { return };
        if let Some(signal) = &state.output_signal {
            // The typist may have given up waiting; that's fine.
            let _sent = signal.send(());
        }
        append_scrollback(&mut state.scrollback, chunk);
        state.dirty = true;
        if let Some(viewer) = &state.viewer {
            (viewer.sink)(TerminalEvent::output(chunk));
        }
    }
}

/// Appends output, dropping whole old lines once the limit is exceeded.
pub(crate) fn append_scrollback(scrollback: &mut Vec<u8>, chunk: &[u8]) {
    scrollback.extend_from_slice(chunk);
    if scrollback.len() > SCROLLBACK_LIMIT {
        let excess = scrollback.len() - SCROLLBACK_LIMIT;
        let mut cut = scrollback
            .iter()
            .skip(excess)
            .position(|byte| *byte == b'\n')
            .map_or(excess, |offset| excess + offset + 1);
        // A single long line may need cutting between UTF-8 characters.
        while scrollback.get(cut).is_some_and(|byte| byte & 0xc0 == 0x80) {
            cut += 1;
        }
        let _dropped = scrollback.drain(..cut);
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn scrollback_keeps_utf8_intact_when_a_long_line_is_cut() {
        for character in ['é', '界', '🦀'] {
            let text = character.to_string().repeat(SCROLLBACK_LIMIT);
            let mut scrollback = Vec::new();
            append_scrollback(&mut scrollback, text.as_bytes());
            append_scrollback(&mut scrollback, b"x");
            let kept = std::str::from_utf8(&scrollback).unwrap();
            assert!(kept.starts_with(character));
            assert!(kept.ends_with('x'));
            assert!(scrollback.len() <= SCROLLBACK_LIMIT);
        }
    }

    #[test]
    fn terminal_event_taken_over_roundtrips_camel_case_json() {
        let device_id = DeviceId::generate();
        let event = TerminalEvent::TakenOver {
            device_id,
            device_name: "Studio".to_owned(),
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "type": "taken_over",
                "deviceId": device_id,
                "deviceName": "Studio",
            })
        );
        let decoded: TerminalEvent = serde_json::from_value(value).unwrap();
        assert_eq!(decoded, event);
    }
}
