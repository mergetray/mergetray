//! Internal broadcast and control hub connecting [`crate::Core`] to active
//! host-side remote WebSocket connections without holding an `Arc<Core>`.

use std::collections::{HashMap, HashSet, VecDeque};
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
#[derive(Debug)]
pub(crate) struct ConnectionControl {
    device_id: DeviceId,
    outbound: Mutex<OutboundQueue>,
    wake_tx: UnixStream,
    disconnected: AtomicBool,
}

impl ConnectionControl {
    pub(crate) fn new(device_id: DeviceId, wake_tx: UnixStream) -> Self {
        Self {
            device_id,
            outbound: Mutex::new(OutboundQueue::default()),
            wake_tx,
            disconnected: AtomicBool::new(false),
        }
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

    pub(crate) fn disconnect_device(
        &self,
        device_id: DeviceId,
        code: DisconnectCode,
        message: &str,
    ) {
        let targets = self.snapshot_connections();
        for control in targets {
            if control.device_id == device_id {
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

    fn snapshot_connections(&self) -> Vec<Arc<ConnectionControl>> {
        self.connections
            .lock()
            .map_or_default(|connections| connections.values().cloned().collect())
    }
}
