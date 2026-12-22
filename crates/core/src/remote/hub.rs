//! Internal broadcast and control hub connecting [`crate::Core`] to active
//! host-side remote WebSocket connections without holding an `Arc<Core>`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::ids::{DeviceId, StreamId};
use crate::remote::protocol::{DisconnectCode, ServerMessage};
use crate::workflows::runner::RunnerSignal;

/// Bounded per-connection queue for correlated replies and pongs.
/// Coalesced state/git change flags do not consume this budget.
const MAX_OUTBOUND_MESSAGES: usize = 256;

/// Maximum distinct pending `StreamGitChanged` notices queued per connection.
const MAX_PENDING_GIT_CHANGES: usize = 512;

/// Coalesced outbound messages waiting to be written onto one WebSocket.
#[derive(Debug, Default)]
struct OutboundQueue {
    state_changed: bool,
    git_changed: VecDeque<StreamId>,
    git_changed_set: HashSet<StreamId>,
    messages: VecDeque<ServerMessage>,
    disconnect: Option<(DisconnectCode, String)>,
}

impl OutboundQueue {
    fn pop_next(&mut self) -> Option<ServerMessage> {
        if let Some((code, message)) = self.disconnect.take() {
            return Some(ServerMessage::Disconnected { code, message });
        }
        if let Some(message) = self.messages.pop_front() {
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
        None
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

    /// Enqueues a correlated response or pong. If the client has fallen behind
    /// the bounded queue limit, schedules a [`DisconnectCode::SlowClient`] close.
    pub(crate) fn push_message(&self, message: ServerMessage) {
        if self.is_disconnected() {
            return;
        }
        let Ok(mut queue) = self.outbound.lock() else {
            return;
        };
        if queue.disconnect.is_some() {
            return;
        }
        if queue.messages.len() >= MAX_OUTBOUND_MESSAGES {
            self.disconnected.store(true, Ordering::Release);
            queue.messages.clear();
            queue.state_changed = false;
            queue.git_changed.clear();
            queue.git_changed_set.clear();
            queue.disconnect = Some((
                DisconnectCode::SlowClient,
                "Connection closed because the client could not keep up.".to_owned(),
            ));
        } else {
            queue.messages.push_back(message);
        }
        drop(queue);
        self.wake();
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
            queue.messages.clear();
            queue.state_changed = false;
            queue.git_changed.clear();
            queue.git_changed_set.clear();
            if queue.disconnect.is_none() {
                queue.disconnect = Some((code, message.into()));
            }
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

/// Core-owned hub for pushing notices to remote connections, kicking revoked
/// devices, and waking the host listener reconciler on config changes.
#[derive(Debug, Default)]
pub(crate) struct RemoteHostHub {
    connections: Mutex<HashMap<u64, Arc<ConnectionControl>>>,
    config_signal: RunnerSignal,
    hosts_signal: RunnerSignal,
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
        self.config_signal.notify();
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
    use super::*;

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
}
