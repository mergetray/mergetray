//! Internal broadcast and control hub connecting [`crate::Core`] to active
//! host-side remote WebSocket connections without holding an `Arc<Core>`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::ids::{DeviceId, StreamId};
use crate::remote::protocol::{DisconnectCode, ServerMessage};
use crate::sessions::SessionEvent;
use crate::terminals::{TerminalEvent, append_scrollback};
use crate::workflows::runner::RunnerSignal;

/// Bounded per-connection queue for correlated replies, attach confirmations, and pongs.
/// Coalesced state/git change flags do not consume this budget.
const MAX_OUTBOUND_MESSAGES: usize = 256;

/// Session events, and their total size, waiting on one connection. Sessions
/// say little, so a client this far behind isn't reading.
const MAX_SESSION_EVENTS: usize = 512;
const MAX_SESSION_EVENT_BYTES: usize = 4 * 1024 * 1024;

/// Upper bound on one joined [`SessionEvent::AgentDelta`].
const MAX_JOINED_DELTA_BYTES: usize = 64 * 1024;

/// Terminal output sent in one frame, so a busy terminal shares the link.
const MAX_TERMINAL_FRAME_BYTES: usize = 64 * 1024;

/// Clears a viewer's terminal before output that doesn't follow what it has.
pub(crate) const TERMINAL_RESET: &[u8] = b"\x1bc";

/// Maximum distinct pending `StreamGitChanged` notices queued per connection.
const MAX_PENDING_GIT_CHANGES: usize = 512;

/// Roughly what `event` takes on the wire.
fn session_event_bytes(event: &SessionEvent) -> usize {
    const OVERHEAD: usize = 128;
    let content = match event {
        SessionEvent::Snapshot { streaming } => {
            streaming.iter().map(|entry| entry.text.len()).sum()
        }
        SessionEvent::AgentDelta { delta, .. } | SessionEvent::Speech { text: delta, .. } => {
            delta.len()
        }
        SessionEvent::ItemStarted { item, .. } => {
            serde_json::to_string(item).map_or(0, |json| json.len())
        }
        SessionEvent::ItemCompleted { record } => {
            serde_json::to_string(record).map_or(0, |json| json.len())
        }
        SessionEvent::Changed => 0,
    };
    content.saturating_add(OVERHEAD)
}

/// Folds `next` into `last`, the event just before it. Returns the bytes added.
fn join_session_events(last: &mut SessionEvent, next: &SessionEvent) -> Option<usize> {
    match (last, next) {
        (SessionEvent::Changed, SessionEvent::Changed) => Some(0),
        (
            SessionEvent::AgentDelta { item_id, delta },
            SessionEvent::AgentDelta {
                item_id: next_id,
                delta: next_delta,
            },
        ) if item_id == next_id
            && delta.len().saturating_add(next_delta.len()) <= MAX_JOINED_DELTA_BYTES =>
        {
            delta.push_str(next_delta);
            Some(next_delta.len())
        }
        _ => None,
    }
}

#[derive(Debug)]
enum Outbound {
    /// A reply, an attach confirmation, a pong, or the end of a terminal view.
    Control(ServerMessage),
    Session {
        channel_id: u64,
        event: Box<SessionEvent>,
        bytes: usize,
    },
    /// Output a terminal viewer hasn't been sent, joined into one entry.
    /// `reset` means older output was dropped, so the viewer starts over.
    TerminalOutput {
        channel_id: u64,
        output: Vec<u8>,
        reset: bool,
    },
}

impl Outbound {
    /// Whether this belongs to channel `id`, so has to stay in order with the
    /// channel's output. A channel's id is also its attach request's.
    fn is_for_channel(&self, id: u64) -> bool {
        match self {
            Self::Session { channel_id, .. } | Self::TerminalOutput { channel_id, .. } => {
                *channel_id == id
            }
            Self::Control(message) => match message {
                ServerMessage::Response { id: about, .. }
                | ServerMessage::Error { id: about, .. }
                | ServerMessage::SessionAttached { id: about }
                | ServerMessage::TerminalAttached { id: about, .. }
                | ServerMessage::SessionEvent {
                    channel_id: about, ..
                }
                | ServerMessage::TerminalEvent {
                    channel_id: about, ..
                } => *about == id,
                ServerMessage::HelloOk { .. }
                | ServerMessage::HelloError { .. }
                | ServerMessage::StateChanged
                | ServerMessage::StreamGitChanged { .. }
                | ServerMessage::Pong { .. }
                | ServerMessage::Disconnected { .. } => false,
            },
        }
    }
}

/// Coalesced outbound messages waiting to be written onto one WebSocket.
/// Replies and live events share one queue, so what a channel sent while
/// attaching arrives before the reply that it's attached.
#[derive(Debug, Default)]
struct OutboundQueue {
    state_changed: bool,
    git_changed: VecDeque<StreamId>,
    git_changed_set: HashSet<StreamId>,
    messages: VecDeque<Outbound>,
    control_count: usize,
    session_count: usize,
    session_bytes: usize,
    disconnect: Option<(DisconnectCode, String)>,
}

impl OutboundQueue {
    /// Drops everything queued, leaving only the reason for closing.
    fn close(&mut self, code: DisconnectCode, message: String) {
        let disconnect = self.disconnect.take().or(Some((code, message)));
        *self = Self {
            disconnect,
            ..Self::default()
        };
    }

    fn pop_message(&mut self) -> Option<ServerMessage> {
        match self.messages.pop_front()? {
            Outbound::Control(message) => {
                self.control_count = self.control_count.saturating_sub(1);
                Some(message)
            }
            Outbound::Session {
                channel_id,
                event,
                bytes,
            } => {
                self.session_count = self.session_count.saturating_sub(1);
                self.session_bytes = self.session_bytes.saturating_sub(bytes);
                Some(ServerMessage::SessionEvent { channel_id, event })
            }
            Outbound::TerminalOutput {
                channel_id,
                mut output,
                reset,
            } => {
                let mut frame = if reset {
                    TERMINAL_RESET.to_vec()
                } else {
                    Vec::new()
                };
                frame.extend(output.drain(..output.len().min(MAX_TERMINAL_FRAME_BYTES)));
                if !output.is_empty() {
                    // The rest waits its turn, ahead of what follows it on
                    // this channel.
                    let next = self
                        .messages
                        .iter()
                        .position(|queued| queued.is_for_channel(channel_id))
                        .unwrap_or(self.messages.len());
                    self.messages.insert(
                        next,
                        Outbound::TerminalOutput {
                            channel_id,
                            output,
                            reset: false,
                        },
                    );
                }
                Some(ServerMessage::TerminalEvent {
                    channel_id,
                    event: TerminalEvent::output(&frame),
                })
            }
        }
    }

    fn pop_next(&mut self) -> Option<ServerMessage> {
        if let Some((code, message)) = self.disconnect.take() {
            return Some(ServerMessage::Disconnected { code, message });
        }
        // Notices wait for replies, but a busy terminal may never pause.
        let output_is_next = matches!(self.messages.front(), Some(Outbound::TerminalOutput { .. }));
        if !output_is_next && let Some(message) = self.pop_message() {
            return Some(message);
        }
        if self.state_changed {
            self.state_changed = false;
            return Some(ServerMessage::StateChanged);
        }
        if let Some(stream_id) = self.git_changed.pop_front() {
            let _removed = self.git_changed_set.remove(&stream_id);
            return Some(ServerMessage::StreamGitChanged { stream_id });
        }
        self.pop_message()
    }

    fn is_empty(&self) -> bool {
        self.disconnect.is_none()
            && self.messages.is_empty()
            && !self.state_changed
            && self.git_changed.is_empty()
    }
}

/// Control handle shared between a connection's poll loop, its request workers,
/// and [`RemoteHostHub`].
pub(crate) struct ConnectionControl {
    device_id: DeviceId,
    token_hash: String,
    outbound: Mutex<OutboundQueue>,
    wake_tx: UnixStream,
    disconnected: AtomicBool,
}

impl fmt::Debug for ConnectionControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionControl")
            .field("device_id", &self.device_id)
            .field("token_hash", &"[redacted]")
            .field("disconnected", &self.disconnected.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl ConnectionControl {
    pub(crate) fn new(device_id: DeviceId, token_hash: String, wake_tx: UnixStream) -> Self {
        Self {
            device_id,
            token_hash,
            outbound: Mutex::new(OutboundQueue::default()),
            wake_tx,
            disconnected: AtomicBool::new(false),
        }
    }

    fn matches_token_hash(&self, candidate: &str) -> bool {
        bool::from(subtle::ConstantTimeEq::ct_eq(
            self.token_hash.as_bytes(),
            candidate.as_bytes(),
        ))
    }

    pub(crate) fn is_disconnected(&self) -> bool {
        self.disconnected.load(Ordering::Acquire)
    }

    pub(crate) fn wake(&self) {
        let mut wake = &self.wake_tx;
        let _woken = wake.write(&[1_u8]);
    }

    /// Runs `add` on the queue and wakes the connection, unless it's closing.
    /// When `add` says the client is too far behind, closes the connection as
    /// [`DisconnectCode::SlowClient`]. Returns whether the connection is open.
    fn enqueue(&self, add: impl FnOnce(&mut OutboundQueue) -> bool) -> bool {
        if self.is_disconnected() {
            return false;
        }
        let Ok(mut queue) = self.outbound.lock() else {
            return false;
        };
        if queue.disconnect.is_some() {
            return false;
        }
        let keeps_up = add(&mut queue);
        if !keeps_up {
            self.disconnected.store(true, Ordering::Release);
            queue.close(
                DisconnectCode::SlowClient,
                "Connection closed because the client could not keep up.".to_owned(),
            );
        }
        drop(queue);
        self.wake();
        keeps_up
    }

    /// Queues a reply. A client with too many unread replies is disconnected.
    pub(crate) fn push_message(&self, message: ServerMessage) {
        let _open = self.enqueue(|queue| {
            if queue.control_count >= MAX_OUTBOUND_MESSAGES {
                return false;
            }
            queue.control_count += 1;
            queue.messages.push_back(Outbound::Control(message));
            true
        });
    }

    /// Queues a session's event without blocking the agent's reader. Returns
    /// whether the viewer is still there.
    pub(crate) fn push_session_event(&self, channel_id: u64, event: SessionEvent) -> bool {
        self.enqueue(|queue| {
            if let Some(Outbound::Session {
                channel_id: last_channel,
                event: last,
                bytes,
            }) = queue.messages.back_mut()
                && *last_channel == channel_id
                && let Some(added) = join_session_events(last, &event)
            {
                *bytes = bytes.saturating_add(added);
                queue.session_bytes = queue.session_bytes.saturating_add(added);
                return queue.session_bytes <= MAX_SESSION_EVENT_BYTES;
            }
            let bytes = session_event_bytes(&event);
            // One event larger than the whole budget still goes out alone.
            if queue.session_count >= MAX_SESSION_EVENTS
                || (queue.session_count > 0
                    && queue.session_bytes.saturating_add(bytes) > MAX_SESSION_EVENT_BYTES)
            {
                return false;
            }
            queue.session_count += 1;
            queue.session_bytes = queue.session_bytes.saturating_add(bytes);
            queue.messages.push_back(Outbound::Session {
                channel_id,
                event: Box::new(event),
                bytes,
            });
            true
        })
    }

    /// Queues a terminal's event without blocking its reader. A program can
    /// print faster than any link, so unsent output is kept only up to the
    /// scrollback limit. Past that the viewer starts over from recent output,
    /// as if it had just attached.
    pub(crate) fn push_terminal_event(&self, channel_id: u64, event: TerminalEvent) {
        let TerminalEvent::Output { data } = &event else {
            self.push_message(ServerMessage::TerminalEvent { channel_id, event });
            return;
        };
        let Ok(chunk) = BASE64.decode(data) else {
            return;
        };
        let _open = self.enqueue(|queue| {
            // Output joins what's unsent, unless something else on this channel
            // comes between them.
            let last = queue
                .messages
                .iter_mut()
                .rfind(|queued| queued.is_for_channel(channel_id));
            if let Some(Outbound::TerminalOutput { output, reset, .. }) = last {
                let whole = output.len().saturating_add(chunk.len());
                append_scrollback(output, &chunk);
                *reset |= output.len() < whole;
            } else {
                queue.messages.push_back(Outbound::TerminalOutput {
                    channel_id,
                    output: chunk,
                    reset: false,
                });
            }
            true
        });
    }

    pub(crate) fn push_state_changed(&self) {
        if self.is_disconnected() {
            return;
        }
        let Ok(mut queue) = self.outbound.lock() else {
            return;
        };
        if queue.disconnect.is_some() {
            return;
        }
        let should_wake = !queue.state_changed;
        queue.state_changed = true;
        drop(queue);
        if should_wake {
            self.wake();
        }
    }

    pub(crate) fn push_git_changed(&self, stream_id: StreamId) {
        if self.is_disconnected() {
            return;
        }
        let Ok(mut queue) = self.outbound.lock() else {
            return;
        };
        if queue.disconnect.is_some() {
            return;
        }
        if queue.git_changed_set.contains(&stream_id) {
            return;
        }
        if queue.git_changed.len() >= MAX_PENDING_GIT_CHANGES {
            // Fall back to a coalesced StateChanged notice rather than growing unboundedly.
            queue.state_changed = true;
            drop(queue);
            self.wake();
            return;
        }
        let _inserted = queue.git_changed_set.insert(stream_id);
        queue.git_changed.push_back(stream_id);
        drop(queue);
        self.wake();
    }

    pub(crate) fn disconnect(&self, code: DisconnectCode, message: impl Into<String>) {
        self.disconnected.store(true, Ordering::Release);
        if let Ok(mut queue) = self.outbound.lock() {
            queue.close(code, message.into());
        }
        self.wake();
    }

    pub(crate) fn pop_next(&self) -> Option<ServerMessage> {
        self.outbound.lock().ok()?.pop_next()
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.outbound.lock().is_ok_and(|queue| !queue.is_empty())
    }
}

#[derive(Debug, Default)]
struct ReconcileState {
    config_version: u64,
    reconciled_version: u64,
    manager_running: bool,
}

/// Core-owned hub for pushing notices to remote connections, kicking revoked
/// devices, and waking the host listener reconciler on config changes.
#[derive(Debug, Default)]
pub(crate) struct RemoteHostHub {
    connections: Mutex<HashMap<u64, Arc<ConnectionControl>>>,
    config_signal: RunnerSignal,
    hosts_signal: RunnerSignal,
    reconcile: Mutex<ReconcileState>,
    reconcile_wake: Condvar,
}

impl RemoteHostHub {
    pub(crate) fn register_connection(&self, id: u64, control: Arc<ConnectionControl>) {
        if let Ok(mut connections) = self.connections.lock() {
            let _previous = connections.insert(id, control);
        }
    }

    pub(crate) fn unregister_connection(&self, id: u64) {
        if let Ok(mut connections) = self.connections.lock() {
            let _removed = connections.remove(&id);
        }
    }

    pub(crate) fn notify_state_changed(&self) {
        let targets = self.snapshot_connections();
        for control in targets {
            control.push_state_changed();
        }
    }

    pub(crate) fn notify_git_changed(&self, stream_id: StreamId) {
        let targets = self.snapshot_connections();
        for control in targets {
            control.push_git_changed(stream_id);
        }
    }

    /// Disconnects live sessions for `device_id` whose credential hash matches
    /// `revoked_token_hash` (or any session for `device_id` when `None`).
    /// Leaving sessions with a newer credential intact avoids a delayed revoke
    /// signal kicking a freshly re-paired successor.
    pub(crate) fn disconnect_device_token(
        &self,
        device_id: DeviceId,
        revoked_token_hash: Option<&str>,
        code: DisconnectCode,
        message: &str,
    ) {
        let targets = self.snapshot_connections();
        for control in targets {
            if control.device_id == device_id
                && revoked_token_hash.is_none_or(|hash| control.matches_token_hash(hash))
            {
                control.disconnect(code, message);
            }
        }
    }

    /// Disconnects live sessions for `device_id` authenticated under any
    /// credential other than `current_token_hash` (used on re-pairing rotation).
    pub(crate) fn disconnect_superseded_device(
        &self,
        device_id: DeviceId,
        current_token_hash: &str,
        code: DisconnectCode,
        message: &str,
    ) {
        let targets = self.snapshot_connections();
        for control in targets {
            if control.device_id == device_id && !control.matches_token_hash(current_token_hash) {
                control.disconnect(code, message);
            }
        }
    }

    pub(crate) fn disconnect_all(&self, code: DisconnectCode, message: &str) {
        let targets = self.snapshot_connections();
        for control in targets {
            control.disconnect(code, message);
        }
    }

    pub(crate) fn notify_config_changed(&self) {
        if let Ok(mut state) = self.reconcile.lock() {
            state.config_version = state.config_version.saturating_add(1);
        }
        self.config_signal.notify();
    }

    pub(crate) fn config_version(&self) -> u64 {
        self.reconcile
            .lock()
            .map_or(0, |state| state.config_version)
    }

    pub(crate) fn set_host_manager_running(&self, running: bool) {
        if let Ok(mut state) = self.reconcile.lock() {
            state.manager_running = running;
            self.reconcile_wake.notify_all();
        }
    }

    pub(crate) fn mark_reconciled(&self, version: u64) {
        if let Ok(mut state) = self.reconcile.lock() {
            state.reconciled_version = state.reconciled_version.max(version);
            self.reconcile_wake.notify_all();
        }
    }

    /// Waits up to `timeout` for [`crate::remote::RemoteHostManager`] to
    /// complete a reconcile pass that covers `expected_version`. Returns
    /// immediately if no manager is running.
    pub(crate) fn wait_for_reconcile(&self, expected_version: u64, timeout: Duration) -> bool {
        let Ok(state) = self.reconcile.lock() else {
            return false;
        };
        if state.reconciled_version >= expected_version {
            return true;
        }
        if !state.manager_running {
            return false;
        }
        self.reconcile_wake
            .wait_timeout_while(state, timeout, |current| {
                current.manager_running && current.reconciled_version < expected_version
            })
            .is_ok_and(|(current, _)| current.reconciled_version >= expected_version)
    }

    pub(crate) fn wait_for_config_change(&self, timeout: Duration) {
        self.config_signal.wait(timeout);
    }

    pub(crate) fn notify_remote_hosts_changed(&self) {
        self.hosts_signal.notify();
    }

    pub(crate) fn wait_for_remote_hosts_change(&self, timeout: Duration) {
        self.hosts_signal.wait(timeout);
    }

    fn snapshot_connections(&self) -> Vec<Arc<ConnectionControl>> {
        self.connections
            .lock()
            .map_or_default(|connections| connections.values().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::terminals::SCROLLBACK_LIMIT;

    #[test]
    fn credential_scoped_disconnect_targets_only_matching_or_superseded_tokens() {
        let hub = RemoteHostHub::default();
        let device_id = DeviceId::generate();
        let other_device = DeviceId::generate();

        let (old_tx, _old_rx) = UnixStream::pair().unwrap();
        let (new_tx, _new_rx) = UnixStream::pair().unwrap();
        let (other_tx, _other_rx) = UnixStream::pair().unwrap();

        let old_conn = Arc::new(ConnectionControl::new(
            device_id,
            "hash-old".to_owned(),
            old_tx,
        ));
        let new_conn = Arc::new(ConnectionControl::new(
            device_id,
            "hash-new".to_owned(),
            new_tx,
        ));
        let other_conn = Arc::new(ConnectionControl::new(
            other_device,
            "hash-other".to_owned(),
            other_tx,
        ));

        hub.register_connection(1, Arc::clone(&old_conn));
        hub.register_connection(2, Arc::clone(&new_conn));
        hub.register_connection(3, Arc::clone(&other_conn));

        hub.disconnect_superseded_device(
            device_id,
            "hash-new",
            DisconnectCode::Revoked,
            "re-paired",
        );
        assert!(old_conn.is_disconnected());
        assert!(!new_conn.is_disconnected());
        assert!(!other_conn.is_disconnected());

        // A delayed revoke targeting the superseded hash does not kick the new session.
        hub.disconnect_device_token(
            device_id,
            Some("hash-old"),
            DisconnectCode::Revoked,
            "revoked",
        );
        assert!(!new_conn.is_disconnected());

        // Revoking the current hash disconnects the new session only.
        hub.disconnect_device_token(
            device_id,
            Some("hash-new"),
            DisconnectCode::Revoked,
            "revoked",
        );
        assert!(new_conn.is_disconnected());
        assert!(!other_conn.is_disconnected());
    }

    fn test_control() -> (ConnectionControl, UnixStream) {
        let (wake_tx, wake_rx) = UnixStream::pair().unwrap();
        // As in the host: unread wake-ups must not block a sender.
        wake_tx.set_nonblocking(true).unwrap();
        let control = ConnectionControl::new(DeviceId::generate(), "hash".to_owned(), wake_tx);
        (control, wake_rx)
    }

    fn delta(item_id: &str, delta: &str) -> SessionEvent {
        SessionEvent::AgentDelta {
            item_id: item_id.to_owned(),
            delta: delta.to_owned(),
        }
    }

    /// Pops every queued output frame of `channel`, checking no frame is large.
    fn drain_output(control: &ConnectionControl, channel: u64) -> Vec<u8> {
        let mut output = Vec::new();
        while let Some(message) = control.pop_next() {
            let ServerMessage::TerminalEvent {
                channel_id,
                event: TerminalEvent::Output { data },
                ..
            } = message
            else {
                panic!("expected terminal output, got {message:?}");
            };
            assert_eq!(channel_id, channel);
            let bytes = BASE64.decode(data).unwrap();
            assert!(bytes.len() <= MAX_TERMINAL_FRAME_BYTES + TERMINAL_RESET.len());
            output.extend(bytes);
        }
        output
    }

    #[test]
    fn session_events_coalesce_in_order_and_a_stalled_client_is_disconnected() {
        let (control, _wake_rx) = test_control();
        for event in [
            delta("a", "hel"),
            delta("a", "lo"),
            delta("b", "x"),
            SessionEvent::Changed,
            SessionEvent::Changed,
        ] {
            assert!(control.push_session_event(1, event));
        }
        control.push_message(ServerMessage::SessionAttached { id: 1 });

        let mut events = Vec::new();
        while let Some(ServerMessage::SessionEvent { event, .. }) = control.pop_next() {
            events.push(*event);
        }
        assert_eq!(
            events,
            vec![delta("a", "hello"), delta("b", "x"), SessionEvent::Changed]
        );

        let accepted = (0..MAX_SESSION_EVENTS + 16)
            .take_while(|index| control.push_session_event(1, delta(&index.to_string(), "x")))
            .count();
        assert_eq!(accepted, MAX_SESSION_EVENTS);
        assert!(matches!(
            control.pop_next(),
            Some(ServerMessage::Disconnected {
                code: DisconnectCode::SlowClient,
                ..
            })
        ));
    }

    #[test]
    fn terminal_output_is_joined_and_precedes_its_exit() {
        let (control, _wake_rx) = test_control();
        for chunk in [b"one ", b"two "] {
            control.push_terminal_event(2, TerminalEvent::output(chunk));
        }
        control.push_terminal_event(2, TerminalEvent::Exited { code: Some(0) });
        assert!(matches!(
            control.pop_next(),
            Some(ServerMessage::TerminalEvent {
                event: TerminalEvent::Output { data },
                ..
            }) if BASE64.decode(&data).unwrap() == b"one two "
        ));
        assert!(matches!(
            control.pop_next(),
            Some(ServerMessage::TerminalEvent {
                event: TerminalEvent::Exited { code: Some(0) },
                ..
            })
        ));
        assert!(control.pop_next().is_none());
    }

    #[test]
    fn a_terminal_that_outruns_the_link_keeps_only_recent_output_and_the_connection() {
        let (control, _wake_rx) = test_control();
        let line = b"0123456789abcdef0123456789abcdef\n".repeat(256);
        for _ in 0..400 {
            control.push_terminal_event(2, TerminalEvent::output(&line));
        }
        control.push_terminal_event(2, TerminalEvent::output(b"the end"));

        assert!(!control.is_disconnected());
        let output = drain_output(&control, 2);
        // The viewer starts over, as if it had just attached.
        assert!(output.starts_with(TERMINAL_RESET));
        assert!(output.ends_with(b"the end"));
        assert!(output.len() <= SCROLLBACK_LIMIT + TERMINAL_RESET.len());

        // Once caught up, output flows on without another reset.
        control.push_terminal_event(2, TerminalEvent::output(b"more"));
        assert_eq!(drain_output(&control, 2), b"more");
    }

    #[test]
    fn a_noisy_terminal_shares_the_link_with_everything_else() {
        let (control, _wake_rx) = test_control();
        let noise = TerminalEvent::output(&vec![b'x'; MAX_TERMINAL_FRAME_BYTES * 2]);
        control.push_terminal_event(2, noise.clone());
        control.push_message(ServerMessage::TerminalAttached {
            id: 2,
            attached: true,
        });
        control.push_terminal_event(3, TerminalEvent::output(b"quiet"));
        control.push_message(ServerMessage::Pong { seq: None });
        control.push_state_changed();

        // The program prints faster than the link sends.
        let mut sent = Vec::new();
        for _ in 0..16 {
            control.push_terminal_event(2, noise.clone());
            let message = serde_json::to_value(control.pop_next().unwrap()).unwrap();
            sent.push((message["type"].clone(), message["channelId"].clone()));
        }
        for expected in [
            (json!("terminal_attached"), json!(null)),
            (json!("terminal_event"), json!(3)),
            (json!("pong"), json!(null)),
            (json!("state_changed"), json!(null)),
        ] {
            assert!(sent.contains(&expected), "{expected:?} starved: {sent:?}");
        }
        assert!(!control.is_disconnected());
    }

    #[test]
    fn a_terminal_waiting_its_turn_still_sends_all_its_output_before_its_exit() {
        let (control, _wake_rx) = test_control();
        let output: Vec<u8> = (0..=u8::MAX)
            .cycle()
            .take(MAX_TERMINAL_FRAME_BYTES * 3)
            .collect();
        control.push_terminal_event(2, TerminalEvent::output(&output));
        control.push_message(ServerMessage::Pong { seq: None });
        control.push_terminal_event(2, TerminalEvent::Exited { code: Some(0) });

        let mut received = Vec::new();
        let mut exited = false;
        while let Some(message) = control.pop_next() {
            let ServerMessage::TerminalEvent { event, .. } = message else {
                continue;
            };
            assert!(!exited, "output after the exit");
            match event {
                TerminalEvent::Output { data } => received.extend(BASE64.decode(data).unwrap()),
                TerminalEvent::Exited { .. } => exited = true,
                TerminalEvent::TakenOver { .. } => panic!("not taken over"),
            }
        }
        assert!(exited);
        assert_eq!(received, output);
    }

    #[test]
    fn reconcile_wait_tracks_config_versions_and_stops_when_manager_exits() {
        let hub = Arc::new(RemoteHostHub::default());
        assert_eq!(hub.config_version(), 0);
        // When no manager is running, waiting returns false right away.
        assert!(!hub.wait_for_reconcile(1, Duration::from_secs(5)));

        hub.set_host_manager_running(true);
        hub.notify_config_changed();
        let expected = hub.config_version();
        assert_eq!(expected, 1);

        let worker = Arc::clone(&hub);
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            worker.mark_reconciled(expected);
        });
        assert!(hub.wait_for_reconcile(expected, Duration::from_secs(2)));
        handle.join().unwrap();

        // Already-reconciled version returns immediately.
        assert!(hub.wait_for_reconcile(expected, Duration::from_millis(10)));

        // If the manager stops while a newer version is pending, waiters wake immediately.
        hub.notify_config_changed();
        let next = hub.config_version();
        let stopper = Arc::clone(&hub);
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            stopper.set_host_manager_running(false);
        });
        assert!(!hub.wait_for_reconcile(next, Duration::from_secs(2)));
        handle.join().unwrap();
    }
}
