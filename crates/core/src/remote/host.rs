//! Host-side remote access WebSocket server and `Runtime` lifecycle manager.
//!
//! Uses synchronous `tungstenite` over a `TcpListener` bound strictly to this
//! machine's Tailscale IP address (never `0.0.0.0`, `::`, or loopback in
//! production). Each authenticated connection runs a non-blocking `poll(2)`
//! loop that handles correlated `Request`/`Response` frames concurrently while
//! pushing `StateChanged`, `StreamGitChanged`, and `Disconnected` frames with
//! bounded backpressure and zero idle polling.

use std::collections::{HashMap, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error as WsError, Message, WebSocket};

use crate::Core;
use crate::device::DeviceIdentity;
use crate::error::{ApiError, CoreError};
use crate::ids::{DeviceId, SessionId, TerminalId};
use crate::local_socket::ConnectionLimiter;
use crate::remote::hub::ConnectionControl;
use crate::remote::protocol::{
    ClientMessage, DisconnectCode, HelloAuth, HelloErrorCode, PROTOCOL_VERSION, ServerMessage,
};
use crate::remote_access::RemoteHostStatus;
use crate::request::{Request, RequestContext, Response};
use crate::sessions::{SessionSink, ViewerGone};
use crate::terminals::TerminalSink;
use crate::tools::process::ToolError;

/// Maximum simultaneous remote WebSocket connections (handshake or authenticated).
const MAX_CONCURRENT_CONNECTIONS: usize = 32;

/// Maximum concurrent in-flight `Core::handle_with_context` requests per connection.
const MAX_IN_FLIGHT_REQUESTS: usize = 8;

/// Maximum additional requests queued behind in-flight workers on one connection.
/// Lets normal UI view transitions and action refreshes burst past
/// [`MAX_IN_FLIGHT_REQUESTS`] without failing while still bounding memory.
const MAX_QUEUED_REQUESTS: usize = 128;

/// Maximum inbound frames drained before yielding back to outbound/disconnect handling.
const MAX_INBOUND_FRAMES_PER_TURN: usize = 32;

/// Maximum outbound frames drained before yielding back to inbound handling, so
/// noisy PTY output cannot starve Ctrl-C writes, detaches, or requests.
const MAX_OUTBOUND_FRAMES_PER_TURN: usize = 64;

/// Maximum live session and terminal channels attached on one connection.
const MAX_ATTACHED_CHANNELS: usize = 64;

/// Maximum attaches still running on one connection. Detaching frees a channel
/// at once, but not the worker attaching it.
const MAX_ATTACH_WORKERS: usize = 64;

/// Writes and resizes waiting on one terminal.
const MAX_TERMINAL_INPUT_QUEUE: usize = 256;

/// Total deadline for the HTTP upgrade + initial `ClientMessage::Hello` exchange.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum byte size of an unauthenticated handshake JSON frame.
const MAX_HANDSHAKE_MESSAGE_BYTES: usize = 64 * 1024;

/// Maximum total raw wire bytes read across the HTTP upgrade and initial
/// `Hello` frame (prevents empty-continuation-frame floods within the deadline).
const MAX_HANDSHAKE_RAW_BYTES: usize = 128 * 1024;

/// Maximum WebSocket frame/message and write buffer sizes for authenticated peers.
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Largest reply sent to a peer. The rest of the write buffer is left for
/// frames written just before it, which can still be waiting there.
const MAX_REPLY_BYTES: usize = MAX_MESSAGE_BYTES - 256 * 1024;

/// Idle interval before sending a WebSocket keepalive ping.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// Maximum wait when flushing a final `Disconnected` + WebSocket Close frame.
const CLOSE_FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

/// Short write bound when notifying an interrupted unauthenticated peer on stop.
const STOP_HANDSHAKE_FLUSH_TIMEOUT: Duration = Duration::from_millis(200);

/// Maximum idle wait between reconcile wakeups when not in an error retry state.
const IDLE_RECONCILE_WAIT: Duration = Duration::from_secs(60);

/// Custom listener binder used by [`RemoteHostManager::start_with_binder`] in tests.
pub type RemoteBinder = Box<dyn Fn(&Core, u16) -> Result<TcpListener, String> + Send + Sync>;

static NEXT_CONNECTION_ID: AtomicU64 = AtomicU64::new(1);

fn ws_config() -> WebSocketConfig {
    let mut config = WebSocketConfig::default();
    config.max_message_size = Some(MAX_MESSAGE_BYTES);
    config.max_frame_size = Some(MAX_MESSAGE_BYTES);
    config.max_write_buffer_size = MAX_MESSAGE_BYTES;
    config
}

fn nonblocking_wake_pair() -> io::Result<(UnixStream, UnixStream)> {
    let (tx, rx) = UnixStream::pair()?;
    tx.set_nonblocking(true)?;
    rx.set_nonblocking(true)?;
    Ok((tx, rx))
}

fn drain_wake_rx(rx: &mut UnixStream) {
    let mut buf = [0_u8; 64];
    loop {
        match rx.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => break,
            Err(_) => break,
        }
    }
}

fn wake_tx_notify(tx: &UnixStream) {
    let mut writer = tx;
    let _woken = writer.write(&[1_u8]);
}

fn format_tailscale_error(error: &ToolError) -> String {
    match error {
        ToolError::Missing { .. } => {
            "Tailscale is not installed or not on PATH. Install and connect Tailscale to turn on remote access.".to_owned()
        }
        ToolError::Output { detail, .. } => {
            format!("Tailscale did not provide a usable address: {detail}")
        }
        ToolError::Cancelled { .. }
        | ToolError::Spawn { .. }
        | ToolError::Timeout { .. }
        | ToolError::Failed { .. } => format!("Tailscale is unavailable: {error}"),
    }
}

/// Resolves this machine's Tailscale IP and binds a TCP listener strictly on
/// that address. Refuses missing Tailscale, unspecified (`0.0.0.0`, `::`),
/// loopback, and multicast addresses.
pub fn bind_tailscale_listener(core: &Core, port: u16) -> Result<TcpListener, String> {
    let tailscale = core
        .deps
        .tools
        .tailscale()
        .map_err(|error| format_tailscale_error(&error))?;
    let ip = tailscale
        .bind_ip()
        .map_err(|error| format_tailscale_error(&error))?;
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return Err(format!(
            "Refusing to bind remote access to non-Tailscale address {ip}."
        ));
    }
    let address = SocketAddr::new(ip, port);
    TcpListener::bind(address)
        .map_err(|error| format!("Could not listen for remote access on {address}: {error}"))
}

/// Tracks unauthenticated sockets currently in HTTP upgrade or `Hello` exchange
/// so [`RemoteHost::stop_with`] can interrupt them without waiting for timeouts.
#[derive(Debug, Default)]
struct PendingHandshakesState {
    closed: bool,
    sockets: HashMap<u64, TcpStream>,
}

#[derive(Debug, Default)]
struct PendingHandshakes {
    state: Mutex<PendingHandshakesState>,
}

impl PendingHandshakes {
    /// Registers an unauthenticated socket so [`Self::interrupt_all`] can
    /// unblock its handshake reads. Returns `false` if interruption has
    /// already started.
    fn register(&self, conn_id: u64, stream: TcpStream) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.closed {
            return false;
        }
        let _previous = state.sockets.insert(conn_id, stream);
        true
    }

    /// Removes `conn_id` from the interruptible handshake set. Returns `true`
    /// only if the socket was removed before [`Self::interrupt_all`] could
    /// take ownership of it and shut down its read half.
    fn unregister(&self, conn_id: u64) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let removed = state.sockets.remove(&conn_id).is_some();
        !state.closed && removed
    }

    fn interrupt_all(&self) {
        let sockets: Vec<TcpStream> = match self.state.lock() {
            Ok(mut state) => {
                state.closed = true;
                state.sockets.drain().map(|(_, stream)| stream).collect()
            }
            Err(_) => Vec::new(),
        };
        for stream in sockets {
            let _shutdown = stream.shutdown(Shutdown::Read);
        }
    }
}

struct HandshakeSocketGuard {
    pending: Arc<PendingHandshakes>,
    conn_id: u64,
    armed: bool,
}

impl HandshakeSocketGuard {
    fn register(pending: &Arc<PendingHandshakes>, conn_id: u64, stream: TcpStream) -> Option<Self> {
        pending.register(conn_id, stream).then(|| Self {
            pending: Arc::clone(pending),
            conn_id,
            armed: true,
        })
    }

    /// Transitions the connection out of the interruptible handshake set.
    /// Returns `true` iff the socket was removed before `interrupt_all` could
    /// shut down its read half.
    fn disarm(mut self) -> bool {
        self.armed = false;
        self.pending.unregister(self.conn_id)
    }
}

impl Drop for HandshakeSocketGuard {
    fn drop(&mut self) {
        if self.armed {
            let _unregistered = self.pending.unregister(self.conn_id);
        }
    }
}

/// Wraps a `TcpStream` so both the WebSocket HTTP upgrade and the initial
/// `Hello` read share one absolute deadline, one raw-byte budget (defeating
/// trickled or flooded empty continuation frames inside `tungstenite::read`),
/// and immediate host-stop cancellation. Cleared once authenticated.
#[derive(Debug)]
struct HandshakeDeadlineStream {
    stream: TcpStream,
    deadline: Option<Instant>,
    remaining_read_bytes: Option<usize>,
    stopping: Arc<AtomicBool>,
}

impl HandshakeDeadlineStream {
    const fn new(
        stream: TcpStream,
        deadline: Instant,
        max_read_bytes: usize,
        stopping: Arc<AtomicBool>,
    ) -> Self {
        Self {
            stream,
            deadline: Some(deadline),
            remaining_read_bytes: Some(max_read_bytes),
            stopping,
        }
    }

    fn prepare_blocking_write(&mut self, timeout: Duration) {
        self.deadline = None;
        self.remaining_read_bytes = None;
        let _blocking = self.stream.set_nonblocking(false);
        let _write_timeout = self.stream.set_write_timeout(Some(timeout));
    }

    fn finish_handshake(&mut self) -> io::Result<()> {
        self.deadline = None;
        self.remaining_read_bytes = None;
        self.stream.set_nonblocking(true)?;
        let _clear_read = self.stream.set_read_timeout(None);
        let _clear_write = self.stream.set_write_timeout(None);
        Ok(())
    }

    fn remaining_deadline(&self) -> io::Result<Option<Duration>> {
        let Some(deadline) = self.deadline else {
            return Ok(None);
        };
        if self.stopping.load(Ordering::Acquire) {
            return Err(io::Error::new(
                ErrorKind::ConnectionAborted,
                "The host is shutting down.",
            ));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(ErrorKind::TimedOut, "Handshake timed out."));
        };
        if remaining.is_zero() {
            return Err(io::Error::new(ErrorKind::TimedOut, "Handshake timed out."));
        }
        Ok(Some(remaining.max(Duration::from_millis(1))))
    }
}

impl AsFd for HandshakeDeadlineStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

impl Read for HandshakeDeadlineStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(remaining) = self.remaining_deadline()? {
            self.stream.set_read_timeout(Some(remaining))?;
        }
        let read = self.stream.read(buf)?;
        if let Some(budget) = self.remaining_read_bytes.as_mut() {
            if read > *budget {
                *budget = 0;
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Handshake exceeded maximum size.",
                ));
            }
            *budget -= read;
        }
        Ok(read)
    }
}

impl Write for HandshakeDeadlineStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(remaining) = self.remaining_deadline()? {
            self.stream.set_write_timeout(Some(remaining))?;
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(remaining) = self.remaining_deadline()? {
            self.stream.set_write_timeout(Some(remaining))?;
        }
        self.stream.flush()
    }
}

/// An active host-side remote access WebSocket listener. Dropping it stops
/// accepting connections, disconnects active clients, and joins all workers.
#[derive(Debug)]
pub struct RemoteHost {
    address: SocketAddr,
    stopping: Arc<AtomicBool>,
    pending_handshakes: Arc<PendingHandshakes>,
    stop_wake: UnixStream,
    core: Arc<Core>,
    thread: Option<JoinHandle<()>>,
}

impl RemoteHost {
    /// Serves authenticated remote access WebSocket clients on an already-bound
    /// `listener`.
    pub fn serve_listener(core: Arc<Core>, listener: TcpListener) -> io::Result<Self> {
        let address = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let (stop_wake, mut stop_rx) = nonblocking_wake_pair()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let pending_handshakes = Arc::new(PendingHandshakes::default());
        let limiter = ConnectionLimiter::new(MAX_CONCURRENT_CONNECTIONS);

        let accept_core = Arc::clone(&core);
        let accept_stopping = Arc::clone(&stopping);
        let accept_pending = Arc::clone(&pending_handshakes);
        let thread = thread::Builder::new()
            .name("remote-ws-accept".to_owned())
            .spawn(move || {
                let mut connections: Vec<JoinHandle<()>> = Vec::new();
                while !accept_stopping.load(Ordering::Acquire) && !accept_core.is_stopping() {
                    let mut fds = [
                        PollFd::new(&listener, PollFlags::IN),
                        PollFd::new(&stop_rx, PollFlags::IN),
                    ];
                    match poll(&mut fds, None) {
                        Ok(_) => {}
                        Err(rustix::io::Errno::INTR) => continue,
                        Err(error) => {
                            tracing::error!(%error, "remote WebSocket accept poll failed");
                            break;
                        }
                    }
                    drain_wake_rx(&mut stop_rx);
                    if accept_stopping.load(Ordering::Acquire) || accept_core.is_stopping() {
                        break;
                    }
                    loop {
                        match listener.accept() {
                            Ok((stream, peer)) => {
                                connections.retain(|handle| !handle.is_finished());
                                let Some(permit) = limiter.try_acquire() else {
                                    tracing::warn!(
                                        %peer,
                                        limit = MAX_CONCURRENT_CONNECTIONS,
                                        "rejected remote connection: too many concurrent connections"
                                    );
                                    drop(stream);
                                    continue;
                                };
                                let conn_core = Arc::clone(&accept_core);
                                let conn_stopping = Arc::clone(&accept_stopping);
                                let conn_pending = Arc::clone(&accept_pending);
                                let conn_id = NEXT_CONNECTION_ID.fetch_add(1, Ordering::Relaxed);
                                match thread::Builder::new()
                                    .name(format!("remote-ws-{conn_id}"))
                                    .spawn(move || {
                                        let _permit = permit;
                                        serve_connection(
                                            &conn_core,
                                            &conn_stopping,
                                            &conn_pending,
                                            conn_id,
                                            stream,
                                            peer,
                                        );
                                    }) {
                                    Ok(handle) => connections.push(handle),
                                    Err(error) => {
                                        tracing::error!(%error, "could not spawn remote WebSocket worker");
                                    }
                                }
                            }
                            Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                            Err(error) if error.kind() == ErrorKind::Interrupted => {}
                            Err(error) => {
                                tracing::warn!(%error, "remote WebSocket accept failed");
                                break;
                            }
                        }
                    }
                }
                drop(listener);
                accept_pending.interrupt_all();
                for handle in connections {
                    if handle.join().is_err() {
                        tracing::error!("remote WebSocket connection thread panicked");
                    }
                }
            })?;

        let _changed = core.set_remote_host_status(RemoteHostStatus::Listening {
            address: address.to_string(),
        });
        tracing::info!(%address, "accepting remote access WebSocket connections");
        Ok(Self {
            address,
            stopping,
            pending_handshakes,
            stop_wake,
            core,
            thread: Some(thread),
        })
    }

    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    /// Stops listening and disconnects active clients with an explicit reason.
    pub fn stop_with(&mut self, code: DisconnectCode, reason: &str) {
        self.stopping.store(true, Ordering::Release);
        wake_tx_notify(&self.stop_wake);
        self.core.remote_hub.disconnect_all(code, reason);
        self.pending_handshakes.interrupt_all();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("remote WebSocket accept thread panicked");
        }
        let expected = RemoteHostStatus::Listening {
            address: self.address.to_string(),
        };
        if self.core.remote_host_status() == expected
            && self.core.set_remote_host_status(RemoteHostStatus::Disabled)
            && !self.core.is_stopping()
        {
            self.core.notify_change();
        }
    }

    /// Stops listening, disconnects active clients as shutting down, and joins
    /// all worker threads.
    pub fn shutdown(&mut self) {
        self.stop_with(
            DisconnectCode::HostShuttingDown,
            "The host is shutting down.",
        );
    }
}

impl Drop for RemoteHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconcileMode {
    Idle,
    Retry,
}

/// Manages [`RemoteHost`] dynamically for [`crate::runtime::Runtime`], reacting
/// immediately to `SetRemoteAccessConfig` changes and retrying Tailscale binds
/// while enabled and unavailable.
pub struct RemoteHostManager {
    stopping: Arc<AtomicBool>,
    core: Arc<Core>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for RemoteHostManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteHostManager")
            .field("stopping", &self.stopping.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl RemoteHostManager {
    /// Starts managing the host-side remote access listener, binding strictly
    /// to this machine's Tailscale IP whenever remote access is enabled.
    pub fn start(core: Arc<Core>, retry_interval: Duration) -> io::Result<Self> {
        Self::start_with_binder(core, retry_interval, Box::new(bind_tailscale_listener))
    }

    /// Starts managing the host-side remote access listener using a custom
    /// `binder` (used by tests to bind loopback without Tailscale).
    pub fn start_with_binder(
        core: Arc<Core>,
        retry_interval: Duration,
        binder: RemoteBinder,
    ) -> io::Result<Self> {
        struct ManagerRunningGuard(Arc<Core>);
        impl Drop for ManagerRunningGuard {
            fn drop(&mut self) {
                self.0.remote_hub.set_host_manager_running(false);
            }
        }

        let mut active: Option<(u16, RemoteHost)> = None;
        let initial_version = core.remote_hub.config_version();
        let mut mode = reconcile_once(&core, &binder, &mut active, false);
        core.remote_hub.mark_reconciled(initial_version);
        core.remote_hub.set_host_manager_running(true);
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_core = Arc::clone(&core);
        let worker_stopping = Arc::clone(&stopping);
        let spawn_result = thread::Builder::new()
            .name("remote-host-manager".to_owned())
            .spawn(move || {
                let _running_guard = ManagerRunningGuard(Arc::clone(&worker_core));
                while !worker_stopping.load(Ordering::Acquire) && !worker_core.is_stopping() {
                    let wait = match mode {
                        ReconcileMode::Idle => IDLE_RECONCILE_WAIT,
                        ReconcileMode::Retry => retry_interval,
                    };
                    worker_core.remote_hub.wait_for_config_change(wait);
                    if worker_stopping.load(Ordering::Acquire) || worker_core.is_stopping() {
                        break;
                    }
                    let version = worker_core.remote_hub.config_version();
                    mode = reconcile_once(&worker_core, &binder, &mut active, true);
                    worker_core.remote_hub.mark_reconciled(version);
                }
                if let Some((_, mut host)) = active.take() {
                    host.stop_with(
                        DisconnectCode::HostShuttingDown,
                        "The host is shutting down.",
                    );
                }
                let _changed = worker_core.set_remote_host_status(RemoteHostStatus::Disabled);
            });
        let thread = match spawn_result {
            Ok(thread) => thread,
            Err(error) => {
                core.remote_hub.set_host_manager_running(false);
                return Err(error);
            }
        };
        Ok(Self {
            stopping,
            core,
            thread: Some(thread),
        })
    }

    pub fn shutdown(&mut self) {
        self.stopping.store(true, Ordering::Release);
        self.core.remote_hub.notify_config_changed();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("remote host manager thread panicked");
        }
    }
}

impl Drop for RemoteHostManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn update_status(core: &Core, status: RemoteHostStatus, notify: bool) {
    if core.set_remote_host_status(status) && notify {
        core.notify_change();
    }
}

fn reconcile_once(
    core: &Arc<Core>,
    binder: &RemoteBinder,
    active: &mut Option<(u16, RemoteHost)>,
    notify: bool,
) -> ReconcileMode {
    if core.is_stopping() {
        if let Some((_, mut host)) = active.take() {
            host.stop_with(
                DisconnectCode::HostShuttingDown,
                "The host is shutting down.",
            );
        }
        update_status(core, RemoteHostStatus::Disabled, notify);
        return ReconcileMode::Idle;
    }
    let config = match core.remote_access_config() {
        Ok(config) => config,
        Err(error) => {
            update_status(
                core,
                RemoteHostStatus::Error {
                    message: format!("Could not read remote access configuration: {error}"),
                },
                notify,
            );
            return ReconcileMode::Retry;
        }
    };
    if !config.enabled {
        if let Some((_, mut host)) = active.take() {
            host.stop_with(
                DisconnectCode::HostDisabled,
                "Remote access was turned off on this machine.",
            );
        }
        update_status(core, RemoteHostStatus::Disabled, notify);
        return ReconcileMode::Idle;
    }
    if active
        .as_ref()
        .is_some_and(|(bound_port, _)| *bound_port == config.port)
    {
        return ReconcileMode::Idle;
    }
    if let Some((_, mut old_host)) = active.take() {
        old_host.stop_with(
            DisconnectCode::HostShuttingDown,
            "Remote access listener is restarting on a new port.",
        );
    }
    match binder(core, config.port) {
        Ok(listener) => match RemoteHost::serve_listener(Arc::clone(core), listener) {
            Ok(host) => {
                let address = host.address().to_string();
                *active = Some((config.port, host));
                // `serve_listener` already stored `Listening`; notify UI if changed.
                if notify {
                    core.notify_change();
                }
                tracing::info!(%address, "remote access host listening");
                ReconcileMode::Idle
            }
            Err(error) => {
                let message = format!("Could not start remote access listener: {error}");
                let changed = core.set_remote_host_status(RemoteHostStatus::Error {
                    message: message.clone(),
                });
                if changed {
                    tracing::warn!(%message, "remote access host error");
                    if notify {
                        core.notify_change();
                    }
                }
                ReconcileMode::Retry
            }
        },
        Err(message) => {
            let changed = core.set_remote_host_status(RemoteHostStatus::Error {
                message: message.clone(),
            });
            if changed {
                tracing::warn!(%message, "remote access host unavailable");
                if notify {
                    core.notify_change();
                }
            }
            ReconcileMode::Retry
        }
    }
}

struct AuthenticatedPeer {
    device: DeviceIdentity,
    control: Arc<ConnectionControl>,
    wake_rx: UnixStream,
}

fn is_host_stopping(core: &Core, stopping: &AtomicBool) -> bool {
    stopping.load(Ordering::Acquire) || core.is_stopping()
}

fn serve_connection(
    core: &Arc<Core>,
    stopping: &Arc<AtomicBool>,
    pending_handshakes: &Arc<PendingHandshakes>,
    conn_id: u64,
    stream: TcpStream,
    peer: SocketAddr,
) {
    let Ok(cancel_handle) = stream.try_clone() else {
        return;
    };
    let Some(handshake_guard) =
        HandshakeSocketGuard::register(pending_handshakes, conn_id, cancel_handle)
    else {
        return;
    };
    if is_host_stopping(core, stopping) {
        return;
    }
    // On macOS, accepted sockets inherit O_NONBLOCK from a nonblocking listener.
    // Perform the WebSocket HTTP upgrade and Hello exchange in blocking mode with
    // one shared absolute deadline and raw byte budget, then switch back to
    // nonblocking for the poll loop.
    if let Err(error) = stream.set_nonblocking(false) {
        tracing::debug!(%peer, %error, "could not switch remote socket to blocking for handshake");
        return;
    }
    let _nodelay = stream.set_nodelay(true);

    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let bounded_stream = HandshakeDeadlineStream::new(
        stream,
        deadline,
        MAX_HANDSHAKE_RAW_BYTES,
        Arc::clone(stopping),
    );
    let mut ws = match tungstenite::accept_with_config(bounded_stream, Some(ws_config())) {
        Ok(ws) => ws,
        Err(error) => {
            tracing::debug!(%peer, %error, "remote WebSocket upgrade failed");
            return;
        }
    };

    let Some(authed) = perform_handshake(core, stopping, conn_id, handshake_guard, &mut ws) else {
        return;
    };

    run_authenticated_connection(core, conn_id, ws, authed);
}

fn send_hello_error_and_close(
    ws: &mut WebSocket<HandshakeDeadlineStream>,
    core: &Core,
    stopping: &AtomicBool,
    error_code: HelloErrorCode,
    message: impl Into<String>,
) {
    let timeout = if is_host_stopping(core, stopping) {
        STOP_HANDSHAKE_FLUSH_TIMEOUT
    } else {
        CLOSE_FLUSH_TIMEOUT
    };
    ws.get_mut().prepare_blocking_write(timeout);
    let frame = ServerMessage::HelloError {
        code: error_code,
        message: message.into(),
        host_protocol_version: PROTOCOL_VERSION,
        host_app_version: core.app_version().to_owned(),
    };
    if let Ok(text) = serde_json::to_string(&frame) {
        let _sent = ws.send(Message::text(text));
    }
    let _closed = ws.close(None);
    let _flushed = ws.flush();
}

fn read_handshake_text(
    ws: &mut WebSocket<HandshakeDeadlineStream>,
) -> Result<String, &'static str> {
    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                if text.len() > MAX_HANDSHAKE_MESSAGE_BYTES {
                    return Err("Handshake message is too large.");
                }
                return Ok(text.as_str().to_owned());
            }
            Ok(Message::Ping(_)) => {
                let _flushed = ws.flush();
            }
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                return Err("Connection closed before handshake completed.");
            }
            Ok(Message::Binary(_) | Message::Frame(_)) => {
                return Err("Handshake must be a JSON text frame.");
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::ConnectionAborted => {
                return Err("The host is shutting down.");
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::InvalidData => {
                return Err("Handshake message is too large.");
            }
            Err(WsError::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                return Err("Handshake timed out.");
            }
            Err(_) => return Err("Could not read handshake frame."),
        }
    }
}

struct ValidatedHello {
    device_id: DeviceId,
    device_name: String,
    auth: HelloAuth,
}

fn read_and_validate_hello(
    core: &Core,
    ws: &mut WebSocket<HandshakeDeadlineStream>,
) -> Result<ValidatedHello, (HelloErrorCode, String)> {
    let text = read_handshake_text(ws)
        .map_err(|message| (HelloErrorCode::ProtocolError, message.to_owned()))?;
    let client_msg = serde_json::from_str::<ClientMessage>(&text).map_err(|error| {
        (
            HelloErrorCode::ProtocolError,
            format!("Invalid handshake message: {error}"),
        )
    })?;
    let ClientMessage::Hello {
        protocol_version,
        app_version,
        device_id,
        device_name,
        auth,
    } = client_msg
    else {
        return Err((
            HelloErrorCode::ProtocolError,
            "Expected a hello handshake message first.".to_owned(),
        ));
    };
    if protocol_version != PROTOCOL_VERSION {
        return Err((
            HelloErrorCode::ProtocolMismatch,
            format!(
                "Incompatible remote access protocol (host expects v{PROTOCOL_VERSION}, client sent v{protocol_version}). Update MergeTray on both computers."
            ),
        ));
    }
    let host_app_version = core.app_version();
    let client_app_version = app_version.trim();
    if client_app_version != host_app_version {
        return Err((
            HelloErrorCode::VersionMismatch,
            format!(
                "MergeTray versions don't match: this computer is running {host_app_version}, but the connecting computer is running {client_app_version}. Update both to the same version."
            ),
        ));
    }
    Ok(ValidatedHello {
        device_id,
        device_name,
        auth,
    })
}

fn authenticate_hello(
    core: &Core,
    hello: ValidatedHello,
) -> Result<(DeviceIdentity, Option<String>, String), (HelloErrorCode, String)> {
    let (device_name, issued_token, token_hash) = match hello.auth {
        HelloAuth::Pair { code } => core
            .redeem_pairing_code(&code, hello.device_id, &hello.device_name)
            .map(|grant| {
                let hash = crate::remote_access::hash_device_token(&grant.token);
                (grant.device.name, Some(grant.token), hash)
            })
            .map_err(|error| (HelloErrorCode::PairingFailed, error.to_string()))?,
        HelloAuth::Token { token } => core
            .authenticate_remote_device(hello.device_id, &token, Some(&hello.device_name))
            .map(|paired| {
                let hash = crate::remote_access::hash_device_token(&token);
                (paired.name, None, hash)
            })
            .map_err(|error| (HelloErrorCode::AuthFailed, error.to_string()))?,
    };
    Ok((
        DeviceIdentity {
            id: hello.device_id,
            name: device_name,
        },
        issued_token,
        token_hash,
    ))
}

fn perform_handshake(
    core: &Core,
    stopping: &AtomicBool,
    conn_id: u64,
    handshake_guard: HandshakeSocketGuard,
    ws: &mut WebSocket<HandshakeDeadlineStream>,
) -> Option<AuthenticatedPeer> {
    match try_perform_handshake(core, stopping, conn_id, handshake_guard, ws) {
        Ok(peer) => Some(peer),
        Err(Some((error_code, message))) => {
            send_hello_error_and_close(ws, core, stopping, error_code, message);
            None
        }
        Err(None) => None,
    }
}

fn try_perform_handshake(
    core: &Core,
    stopping: &AtomicBool,
    conn_id: u64,
    handshake_guard: HandshakeSocketGuard,
    ws: &mut WebSocket<HandshakeDeadlineStream>,
) -> Result<AuthenticatedPeer, Option<(HelloErrorCode, String)>> {
    let hello = read_and_validate_hello(core, ws).map_err(|(error_code, message)| {
        let message = if is_host_stopping(core, stopping) {
            "The host is shutting down.".to_owned()
        } else {
            message
        };
        Some((error_code, message))
    })?;
    // Leave the interruptible pending-handshake set as soon as the blocking
    // handshake read completes so a concurrent host stop cannot call
    // `Shutdown::Read` on a socket that is about to send `HelloOk` and enter
    // `run_authenticated_connection`.
    let handshake_uninterrupted = handshake_guard.disarm();
    if !handshake_uninterrupted || is_host_stopping(core, stopping) {
        return Err(Some((
            HelloErrorCode::ProtocolError,
            "The host is shutting down.".to_owned(),
        )));
    }
    let (device, issued_token, token_hash) = authenticate_hello(core, hello).map_err(Some)?;
    let device_id = device.id;
    let host_identity = core
        .device_identity()
        .map_err(|error| Some((HelloErrorCode::ProtocolError, error.to_string())))?;
    let (wake_tx, wake_rx) = nonblocking_wake_pair().map_err(|_io| {
        Some((
            HelloErrorCode::ProtocolError,
            "Could not initialize remote connection state.".to_owned(),
        ))
    })?;

    let control = Arc::new(ConnectionControl::new(
        device_id,
        token_hash.clone(),
        wake_tx,
    ));
    core.remote_hub
        .register_connection(conn_id, Arc::clone(&control));

    // Re-check shutdown and credential authorization after registering so a
    // concurrent listener stop, revocation, token rotation, or host disable
    // cannot race past `register_connection`.
    if is_host_stopping(core, stopping) {
        core.remote_hub.unregister_connection(conn_id);
        return Err(Some((
            HelloErrorCode::ProtocolError,
            "The host is shutting down.".to_owned(),
        )));
    }
    let still_authorized = !control.is_disconnected()
        && core
            .is_remote_device_authorized(device_id, &token_hash)
            .unwrap_or(false);
    if !still_authorized {
        core.remote_hub.unregister_connection(conn_id);
        return Err(Some((
            HelloErrorCode::AuthFailed,
            "This device is not paired or has been revoked.".to_owned(),
        )));
    }

    let ok_frame = ServerMessage::HelloOk {
        protocol_version: PROTOCOL_VERSION,
        app_version: core.app_version().to_owned(),
        host: host_identity,
        issued_token,
    };
    let Ok(text) = serde_json::to_string(&ok_frame) else {
        core.remote_hub.unregister_connection(conn_id);
        return Err(None);
    };
    // Commit to writing `HelloOk` with a bounded blocking timeout without
    // aborting on `stopping`: if a host stop races between `write` and `flush`
    // inside `ws.send`, aborting here would drop the socket after the client
    // already received `HelloOk`, skipping `ServerMessage::Disconnected`. Any
    // concurrent stop queues `Disconnected` via `remote_hub`, which
    // `run_authenticated_connection` drains first.
    ws.get_mut().prepare_blocking_write(CLOSE_FLUSH_TIMEOUT);
    if ws.send(Message::text(text)).is_err() {
        core.remote_hub.unregister_connection(conn_id);
        return Err(None);
    }

    Ok(AuthenticatedPeer {
        device,
        control,
        wake_rx,
    })
}

struct InFlightGuard {
    counter: Arc<AtomicUsize>,
    control: Arc<ConnectionControl>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let _previous = self.counter.fetch_sub(1, Ordering::AcqRel);
        self.control.wake();
    }
}

#[derive(Debug, Clone, Copy)]
enum ChannelTarget {
    Session(SessionId),
    Terminal(TerminalId),
}

/// A session or terminal streamed to this connection.
#[derive(Debug, Clone, Copy)]
struct Channel {
    /// Tells this channel from an earlier one that had the same id.
    reservation: u64,
    target: ChannelTarget,
    /// The core's attachment token, once attached.
    token: Option<u64>,
    /// The terminal ended or was taken over before the attach finished.
    ended: bool,
}

impl Channel {
    fn detach(self, core: &Core) {
        let Some(token) = self.token else { return };
        let detached = match self.target {
            ChannelTarget::Session(id) => core.detach_session(id, token),
            ChannelTarget::Terminal(id) => core.detach_terminal(id, token),
        };
        if let Err(error) = detached {
            tracing::debug!(%error, "could not detach a remote channel");
        }
    }
}

/// The channels of one connection, by the id its client chose.
#[derive(Debug, Default)]
struct ConnectionChannels {
    closed: bool,
    last_reservation: u64,
    /// Attach workers still running, including those of detached channels.
    attaching: usize,
    entries: HashMap<u64, Channel>,
}

impl ConnectionChannels {
    /// The channel with this id, if it's still the one that was reserved.
    fn reserved(&mut self, id: u64, reservation: u64) -> Option<&mut Channel> {
        self.entries
            .get_mut(&id)
            .filter(|channel| channel.reservation == reservation)
    }
}

/// One running attach worker, counted until dropped.
struct AttachSlot(Arc<Mutex<ConnectionChannels>>);

impl Drop for AttachSlot {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.attaching = state.attaching.saturating_sub(1);
        }
    }
}

/// One channel, as its attach worker and its sink see it. Both can outlive the
/// channel, whose id the client may use again.
#[derive(Clone)]
struct ChannelHandle {
    id: u64,
    reservation: u64,
    control: Arc<ConnectionControl>,
    channels: Arc<Mutex<ConnectionChannels>>,
}

impl ChannelHandle {
    fn is_open(&self) -> bool {
        self.channels
            .lock()
            .is_ok_and(|mut state| state.reserved(self.id, self.reservation).is_some())
    }

    /// Records that a terminal sends nothing after this. Returns whether the
    /// channel was still open.
    fn end(&self) -> bool {
        let Ok(mut state) = self.channels.lock() else {
            return false;
        };
        let Some(channel) = state.reserved(self.id, self.reservation) else {
            return false;
        };
        if channel.token.is_some() {
            let _ended = state.entries.remove(&self.id);
            return true;
        }
        !std::mem::replace(&mut channel.ended, true)
    }

    /// Keeps the core's `token` for a finished attach. Returns whether the
    /// channel is live; if not, the token is detached.
    fn finish_attach(&self, core: &Core, target: ChannelTarget, token: u64) -> bool {
        if let Ok(mut state) = self.channels.lock()
            && let Some(channel) = state.reserved(self.id, self.reservation)
            && !channel.ended
        {
            channel.token = Some(token);
            return true;
        }
        self.remove();
        let unwanted = Channel {
            reservation: self.reservation,
            target,
            token: Some(token),
            ended: true,
        };
        unwanted.detach(core);
        false
    }

    fn remove(&self) {
        if let Ok(mut state) = self.channels.lock()
            && state.reserved(self.id, self.reservation).is_some()
        {
            let _removed = state.entries.remove(&self.id);
        }
    }

    fn fail(&self, error: ApiError) {
        self.remove();
        self.control
            .push_message(ServerMessage::Error { id: self.id, error });
    }
}

enum TerminalInput {
    Write(String),
    Resize { rows: u16, cols: u16 },
}

/// The worker typing into one terminal, as the connection sees it.
#[derive(Clone)]
struct TerminalInputWorker {
    tx: SyncSender<(u64, TerminalInput)>,
    /// Inputs accepted but not yet typed.
    unfinished: Arc<AtomicUsize>,
}

struct ConnectionCleanup {
    core: Arc<Core>,
    conn_id: u64,
    control: Arc<ConnectionControl>,
    channels: Arc<Mutex<ConnectionChannels>>,
    workers: Vec<JoinHandle<()>>,
}

impl Drop for ConnectionCleanup {
    fn drop(&mut self) {
        self.control
            .disconnect(DisconnectCode::HostShuttingDown, "Connection closed.");
        self.core.remote_hub.unregister_connection(self.conn_id);
        let open: Vec<Channel> = self.channels.lock().map_or_default(|mut state| {
            state.closed = true;
            state.entries.drain().map(|(_, channel)| channel).collect()
        });
        for channel in open {
            channel.detach(&self.core);
        }
        for worker in self.workers.drain(..) {
            if worker.join().is_err() {
                tracing::error!("remote request worker panicked");
            }
        }
        // Clear focus only after all in-flight request workers have finished,
        // so a late `FocusStream` worker cannot reinsert this connection's slot.
        self.core.clear_remote_focus(self.conn_id);
    }
}

fn flush_and_close_blocking(ws: &mut WebSocket<HandshakeDeadlineStream>) {
    ws.get_mut().prepare_blocking_write(CLOSE_FLUSH_TIMEOUT);
    let _close = ws.close(None);
    let _flush = ws.flush();
}

enum OutboundStep {
    Continue,
    CloseConnection,
}

/// Encodes `message` for the wire. A reply too large to send becomes an error
/// for its request, since writing it would close the whole connection.
fn encode_outbound(message: &ServerMessage) -> serde_json::Result<String> {
    let text = serde_json::to_string(message)?;
    if let ServerMessage::Response { id, .. } = message
        && text.len() > MAX_REPLY_BYTES
    {
        return serde_json::to_string(&ServerMessage::Error {
            id: *id,
            error: CoreError::invalid("This is too large to send to another computer.").into(),
        });
    }
    Ok(text)
}

fn drain_outbound(
    ws: &mut WebSocket<HandshakeDeadlineStream>,
    control: &ConnectionControl,
    need_write_flush: &mut bool,
) -> OutboundStep {
    // While the socket is full, leave messages queued, where they coalesce.
    if *need_write_flush && !control.is_disconnected() {
        match ws.flush() {
            Ok(()) => *need_write_flush = false,
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                return OutboundStep::Continue;
            }
            Err(_) => return OutboundStep::CloseConnection,
        }
    }

    let mut closing_after_flush = false;
    for _ in 0..MAX_OUTBOUND_FRAMES_PER_TURN {
        let Some(message) = control.pop_next() else {
            break;
        };
        let is_disconnect = matches!(message, ServerMessage::Disconnected { .. });
        let Ok(text) = encode_outbound(&message) else {
            return OutboundStep::CloseConnection;
        };
        match ws.write(Message::text(text)) {
            Ok(()) => {
                *need_write_flush = true;
            }
            Err(WsError::WriteBufferFull(_)) => {
                closing_after_flush = true;
                break;
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                *need_write_flush = true;
                if is_disconnect {
                    closing_after_flush = true;
                }
                break;
            }
            Err(_) => return OutboundStep::CloseConnection,
        }
        if is_disconnect {
            closing_after_flush = true;
            break;
        }
    }

    if closing_after_flush {
        flush_and_close_blocking(ws);
        return OutboundStep::CloseConnection;
    }

    if *need_write_flush {
        match ws.flush() {
            Ok(()) => *need_write_flush = false,
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            Err(_) => return OutboundStep::CloseConnection,
        }
    }

    OutboundStep::Continue
}

enum BeforePoll {
    Wait,
    GoAgain,
    CloseConnection,
}

/// Flushes what's written, and says whether the connection has more to do
/// before it waits. With the socket full, only its becoming writable makes
/// progress.
fn before_poll(
    ws: &mut WebSocket<HandshakeDeadlineStream>,
    control: &ConnectionControl,
    need_write_flush: &mut bool,
) -> BeforePoll {
    if control.is_disconnected() {
        return BeforePoll::GoAgain;
    }
    if *need_write_flush {
        match ws.flush() {
            Ok(()) => *need_write_flush = false,
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                return BeforePoll::Wait;
            }
            Err(_) => return BeforePoll::CloseConnection,
        }
    }
    // Their wake-ups may already be spent, so nothing else would send these.
    if control.has_pending() {
        BeforePoll::GoAgain
    } else {
        BeforePoll::Wait
    }
}

struct ConnectionContext<'a> {
    core: &'a Arc<Core>,
    conn_id: u64,
    authed: &'a AuthenticatedPeer,
    in_flight: &'a Arc<AtomicUsize>,
    pending_requests: &'a mut VecDeque<(u64, Request)>,
    channels: &'a Arc<Mutex<ConnectionChannels>>,
    terminal_inputs: &'a mut HashMap<TerminalId, TerminalInputWorker>,
    workers: &'a mut Vec<JoinHandle<()>>,
}

fn reserve_channel(
    control: &Arc<ConnectionControl>,
    channels: &Arc<Mutex<ConnectionChannels>>,
    id: u64,
    target: ChannelTarget,
) -> Result<(ChannelHandle, AttachSlot), ApiError> {
    let mut state = channels
        .lock()
        .map_err(|_poisoned| ApiError::from(CoreError::LockPoisoned))?;
    if state.closed {
        return Err(CoreError::invalid("Connection is closing.").into());
    }
    if state.entries.contains_key(&id) {
        return Err(CoreError::invalid("That channel is already attached.").into());
    }
    if state.entries.len() >= MAX_ATTACHED_CHANNELS || state.attaching >= MAX_ATTACH_WORKERS {
        return Err(CoreError::invalid("Too many live views on this connection.").into());
    }
    state.attaching += 1;
    state.last_reservation += 1;
    let reservation = state.last_reservation;
    let _previous = state.entries.insert(
        id,
        Channel {
            reservation,
            target,
            token: None,
            ended: false,
        },
    );
    let channel = ChannelHandle {
        id,
        reservation,
        control: Arc::clone(control),
        channels: Arc::clone(channels),
    };
    Ok((channel, AttachSlot(Arc::clone(channels))))
}

/// Attaches channel `id` to `target` on a worker, since attaching a session
/// can ask its agent for history.
fn attach_channel(ctx: &mut ConnectionContext<'_>, id: u64, target: ChannelTarget, resume: bool) {
    if ctx.authed.control.is_disconnected() {
        return;
    }
    let (channel, slot) = match reserve_channel(&ctx.authed.control, ctx.channels, id, target) {
        Ok(reserved) => reserved,
        Err(error) => {
            ctx.authed
                .control
                .push_message(ServerMessage::Error { id, error });
            return;
        }
    };
    let worker_channel = channel.clone();
    let core = Arc::clone(ctx.core);
    let device = ctx.authed.device.clone();
    let spawned = thread::Builder::new()
        .name(format!("remote-attach-{}-{id}", ctx.conn_id))
        .spawn(move || {
            let attached = match target {
                ChannelTarget::Session(session_id) => {
                    attach_session_channel(&core, &worker_channel, session_id)
                }
                ChannelTarget::Terminal(terminal_id) => {
                    attach_terminal_channel(&core, &worker_channel, terminal_id, device, resume)
                }
            };
            // Freed before the reply, so a client that waits for it can attach again.
            drop(slot);
            match attached {
                Ok(reply) => worker_channel.control.push_message(reply),
                Err(error) => worker_channel.fail(error.into()),
            }
        });
    match spawned {
        Ok(handle) => ctx.workers.push(handle),
        Err(error) => channel.fail(ApiError::internal(format!(
            "Could not start a live view: {error}"
        ))),
    }
}

fn attach_session_channel(
    core: &Core,
    channel: &ChannelHandle,
    session_id: SessionId,
) -> Result<ServerMessage, CoreError> {
    let viewer = channel.clone();
    let sink: SessionSink = Arc::new(move |event| {
        if viewer.is_open() && viewer.control.push_session_event(viewer.id, event) {
            Ok(())
        } else {
            Err(ViewerGone)
        }
    });
    let token = core.attach_session(session_id, sink)?;
    let _live = channel.finish_attach(core, ChannelTarget::Session(session_id), token);
    Ok(ServerMessage::SessionAttached { id: channel.id })
}

fn attach_terminal_channel(
    core: &Core,
    channel: &ChannelHandle,
    terminal_id: TerminalId,
    device: DeviceIdentity,
    resume: bool,
) -> Result<ServerMessage, CoreError> {
    let viewer = channel.clone();
    let sink: TerminalSink = Arc::new(move |event| {
        let open = if event.ends_view() {
            viewer.end()
        } else {
            viewer.is_open()
        };
        if open {
            viewer.control.push_terminal_event(viewer.id, event);
        }
    });
    let wanted = || channel.is_open();
    let attached = if let Some(token) =
        core.attach_terminal_as(terminal_id, device, resume, &sink, &wanted)?
    {
        channel.finish_attach(core, ChannelTarget::Terminal(terminal_id), token)
    } else {
        channel.remove();
        false
    };
    Ok(ServerMessage::TerminalAttached {
        id: channel.id,
        attached,
    })
}

fn detach_channel(ctx: &ConnectionContext<'_>, channel_id: u64) {
    let removed = ctx
        .channels
        .lock()
        .ok()
        .and_then(|mut state| state.entries.remove(&channel_id));
    if let Some(channel) = removed {
        channel.detach(ctx.core);
    }
}

/// Starts the worker that types into one terminal, in order. Nothing joins it:
/// a program that isn't reading blocks its input, and that must hold up neither
/// other terminals nor closing the connection.
fn start_terminal_input(
    ctx: &ConnectionContext<'_>,
    terminal_id: TerminalId,
) -> io::Result<TerminalInputWorker> {
    let (tx, rx) = mpsc::sync_channel::<(u64, TerminalInput)>(MAX_TERMINAL_INPUT_QUEUE);
    let core = Arc::clone(ctx.core);
    let control = Arc::clone(&ctx.authed.control);
    let unfinished = Arc::new(AtomicUsize::new(0));
    let worker_unfinished = Arc::clone(&unfinished);
    let _worker = thread::Builder::new()
        .name(format!("remote-input-{}-{terminal_id}", ctx.conn_id))
        .spawn(move || {
            for (id, input) in rx {
                if control.is_disconnected() {
                    break;
                }
                let done = match input {
                    TerminalInput::Write(data) => core.write_terminal(terminal_id, data.as_bytes()),
                    TerminalInput::Resize { rows, cols } => {
                        core.resize_terminal(terminal_id, rows, cols)
                    }
                };
                let _previous = worker_unfinished.fetch_sub(1, Ordering::AcqRel);
                control.push_message(match done {
                    Ok(()) => ServerMessage::Response {
                        id,
                        response: Box::new(Response::Unit),
                    },
                    Err(error) => ServerMessage::Error {
                        id,
                        error: error.into(),
                    },
                });
            }
        })?;
    Ok(TerminalInputWorker { tx, unfinished })
}

fn queue_terminal_input(
    ctx: &mut ConnectionContext<'_>,
    id: u64,
    terminal_id: TerminalId,
    input: TerminalInput,
) {
    let error = match terminal_input(ctx, terminal_id) {
        Ok(worker) => {
            let _previous = worker.unfinished.fetch_add(1, Ordering::AcqRel);
            let Err(refused) = worker.tx.try_send((id, input)) else {
                return;
            };
            let _previous = worker.unfinished.fetch_sub(1, Ordering::AcqRel);
            match refused {
                TrySendError::Full(_) => {
                    CoreError::invalid("The terminal isn't reading its input.").into()
                }
                TrySendError::Disconnected(_) => {
                    ApiError::internal("Terminal input stopped.".to_owned())
                }
            }
        }
        Err(error) => ApiError::internal(format!("Could not start terminal input: {error}")),
    };
    ctx.authed
        .control
        .push_message(ServerMessage::Error { id, error });
}

fn terminal_input(
    ctx: &mut ConnectionContext<'_>,
    terminal_id: TerminalId,
) -> io::Result<TerminalInputWorker> {
    if let Some(worker) = ctx.terminal_inputs.get(&terminal_id) {
        return Ok(worker.clone());
    }
    if let Ok(state) = ctx.channels.lock() {
        forget_idle_inputs(ctx.terminal_inputs, &state);
    }
    let worker = start_terminal_input(ctx, terminal_id)?;
    let _previous = ctx.terminal_inputs.insert(terminal_id, worker.clone());
    Ok(worker)
}

/// Stops the input workers of terminals no longer in view. One with input left
/// is kept, or a second worker could type later input ahead of it.
fn forget_idle_inputs(
    inputs: &mut HashMap<TerminalId, TerminalInputWorker>,
    channels: &ConnectionChannels,
) {
    inputs.retain(|id, worker| {
        worker.unfinished.load(Ordering::Acquire) > 0
            || channels.entries.values().any(
                |channel| matches!(channel.target, ChannelTarget::Terminal(open) if open == *id),
            )
    });
}

fn try_acquire_in_flight(in_flight: &AtomicUsize) -> bool {
    in_flight
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            (current < MAX_IN_FLIGHT_REQUESTS).then_some(current + 1)
        })
        .is_ok()
}

fn spawn_request_worker(ctx: &mut ConnectionContext<'_>, id: u64, request: Request) {
    let worker_core = Arc::clone(ctx.core);
    let worker_control = Arc::clone(&ctx.authed.control);
    let worker_counter = Arc::clone(ctx.in_flight);
    let device_id = ctx.authed.device.id;
    let conn_id = ctx.conn_id;
    match thread::Builder::new()
        .name(format!("remote-req-{conn_id}-{id}"))
        .spawn(move || {
            let _guard = InFlightGuard {
                counter: worker_counter,
                control: Arc::clone(&worker_control),
            };
            if worker_control.is_disconnected() {
                return;
            }
            let reply = match worker_core.handle_with_context(
                request,
                RequestContext {
                    actor_device_id: Some(device_id),
                    focus_slot: Some(conn_id),
                },
            ) {
                Ok(response) => ServerMessage::Response {
                    id,
                    response: Box::new(response),
                },
                Err(error) => ServerMessage::Error {
                    id,
                    error: ApiError::from(error),
                },
            };
            worker_control.push_message(reply);
        }) {
        Ok(handle) => ctx.workers.push(handle),
        Err(error) => {
            let _previous = ctx.in_flight.fetch_sub(1, Ordering::AcqRel);
            ctx.authed.control.wake();
            ctx.authed.control.push_message(ServerMessage::Error {
                id,
                error: ApiError::internal(format!("Could not schedule remote request: {error}")),
            });
        }
    }
}

fn drain_pending_requests(ctx: &mut ConnectionContext<'_>) {
    while !ctx.authed.control.is_disconnected() && !ctx.pending_requests.is_empty() {
        if !try_acquire_in_flight(ctx.in_flight) {
            break;
        }
        let Some((id, request)) = ctx.pending_requests.pop_front() else {
            let _previous = ctx.in_flight.fetch_sub(1, Ordering::AcqRel);
            break;
        };
        spawn_request_worker(ctx, id, request);
    }
}

fn handle_request(ctx: &mut ConnectionContext<'_>, id: u64, request: Request) {
    if ctx.authed.control.is_disconnected() {
        return;
    }
    if ctx.pending_requests.is_empty() && try_acquire_in_flight(ctx.in_flight) {
        spawn_request_worker(ctx, id, request);
        return;
    }
    if ctx.pending_requests.len() >= MAX_QUEUED_REQUESTS {
        ctx.authed.control.push_message(ServerMessage::Error {
            id,
            error: ApiError::from(CoreError::Invalid(
                "Too many concurrent requests on this connection.".to_owned(),
            )),
        });
        return;
    }
    ctx.pending_requests.push_back((id, request));
}

fn handle_client_text(ctx: &mut ConnectionContext<'_>, text: &str) {
    match serde_json::from_str::<ClientMessage>(text) {
        Ok(ClientMessage::Request { id, request }) => handle_request(ctx, id, *request),
        Ok(ClientMessage::AttachSession { id, session_id }) => {
            attach_channel(ctx, id, ChannelTarget::Session(session_id), false);
        }
        Ok(ClientMessage::AttachTerminal {
            id,
            terminal_id,
            resume,
        }) => attach_channel(ctx, id, ChannelTarget::Terminal(terminal_id), resume),
        Ok(ClientMessage::Detach { channel_id }) => detach_channel(ctx, channel_id),
        Ok(ClientMessage::WriteTerminal {
            id,
            terminal_id,
            data,
        }) => queue_terminal_input(ctx, id, terminal_id, TerminalInput::Write(data)),
        Ok(ClientMessage::ResizeTerminal {
            id,
            terminal_id,
            rows,
            cols,
        }) => queue_terminal_input(ctx, id, terminal_id, TerminalInput::Resize { rows, cols }),
        Ok(ClientMessage::Ping { seq }) => {
            ctx.authed.control.push_message(ServerMessage::Pong { seq });
        }
        Ok(ClientMessage::Hello { .. }) => {
            ctx.authed.control.disconnect(
                DisconnectCode::ProtocolError,
                "Unexpected duplicate hello handshake.",
            );
        }
        Err(parse_error) => {
            let request_id = serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|value| value.get("id").and_then(serde_json::Value::as_u64));
            if let Some(id) = request_id {
                ctx.authed.control.push_message(ServerMessage::Error {
                    id,
                    error: ApiError::from(CoreError::Invalid(parse_error.to_string())),
                });
            } else {
                ctx.authed.control.disconnect(
                    DisconnectCode::ProtocolError,
                    format!("Invalid protocol message: {parse_error}"),
                );
            }
        }
    }
}

enum InboundStep {
    Drained,
    Yield,
    CloseConnection,
}

fn drain_inbound(
    ws: &mut WebSocket<HandshakeDeadlineStream>,
    ctx: &mut ConnectionContext<'_>,
    need_write_flush: &mut bool,
) -> InboundStep {
    for _ in 0..MAX_INBOUND_FRAMES_PER_TURN {
        if ctx.authed.control.is_disconnected() {
            return InboundStep::Yield;
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                if ctx.authed.control.is_disconnected() {
                    return InboundStep::Yield;
                }
                handle_client_text(ctx, text.as_str());
            }
            Ok(Message::Ping(_)) => {
                *need_write_flush = true;
            }
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => {
                flush_and_close_blocking(ws);
                return InboundStep::CloseConnection;
            }
            Ok(Message::Binary(_) | Message::Frame(_)) => {
                ctx.authed.control.disconnect(
                    DisconnectCode::ProtocolError,
                    "Binary WebSocket frames are not supported.",
                );
                return InboundStep::Yield;
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                return InboundStep::Drained;
            }
            Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                return InboundStep::CloseConnection;
            }
            Err(error) => {
                tracing::debug!(
                    conn_id = ctx.conn_id,
                    %error,
                    "remote WebSocket connection ended"
                );
                return InboundStep::CloseConnection;
            }
        }
    }
    InboundStep::Yield
}

fn run_authenticated_connection(
    core: &Arc<Core>,
    conn_id: u64,
    mut ws: WebSocket<HandshakeDeadlineStream>,
    mut authed: AuthenticatedPeer,
) {
    let channels = Arc::new(Mutex::new(ConnectionChannels::default()));
    let mut cleanup = ConnectionCleanup {
        core: Arc::clone(core),
        conn_id,
        control: Arc::clone(&authed.control),
        channels: Arc::clone(&channels),
        workers: Vec::new(),
    };
    if ws.get_mut().finish_handshake().is_err() {
        return;
    }

    let in_flight = Arc::new(AtomicUsize::new(0));
    let mut pending_requests: VecDeque<(u64, Request)> = VecDeque::new();
    let mut terminal_inputs = HashMap::new();
    let mut need_write_flush = false;
    let keepalive_timeout = Timespec {
        tv_sec: i64::try_from(KEEPALIVE_INTERVAL.as_secs()).unwrap_or(30),
        tv_nsec: 0,
    };

    loop {
        cleanup.workers.retain(|worker| !worker.is_finished());

        if matches!(
            drain_outbound(&mut ws, &authed.control, &mut need_write_flush),
            OutboundStep::CloseConnection
        ) {
            break;
        }

        let inbound_step = {
            let mut ctx = ConnectionContext {
                core,
                conn_id,
                authed: &authed,
                in_flight: &in_flight,
                pending_requests: &mut pending_requests,
                channels: &channels,
                terminal_inputs: &mut terminal_inputs,
                workers: &mut cleanup.workers,
            };
            drain_pending_requests(&mut ctx);
            let step = drain_inbound(&mut ws, &mut ctx, &mut need_write_flush);
            drain_pending_requests(&mut ctx);
            step
        };
        match inbound_step {
            InboundStep::CloseConnection => break,
            InboundStep::Yield => continue,
            InboundStep::Drained => {}
        }

        match before_poll(&mut ws, &authed.control, &mut need_write_flush) {
            BeforePoll::Wait => {}
            BeforePoll::GoAgain => continue,
            BeforePoll::CloseConnection => break,
        }

        let tcp_flags = if need_write_flush {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        let mut fds = [
            PollFd::new(ws.get_ref(), tcp_flags),
            PollFd::new(&authed.wake_rx, PollFlags::IN),
        ];
        match poll(&mut fds, Some(&keepalive_timeout)) {
            Ok(0) => {
                // Idle keepalive ping so NAT/tailnet paths stay fresh.
                if ws.write(Message::Ping(Vec::new().into())).is_ok() {
                    need_write_flush = true;
                } else {
                    break;
                }
            }
            Ok(_) => {
                drain_wake_rx(&mut authed.wake_rx);
            }
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => {
                tracing::debug!(conn_id, %error, "remote WebSocket poll failed");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    /// Masked empty non-final text frame (FIN=0, opcode=0x1, MASK=1, len=0, mask=0).
    const EMPTY_NONFINAL_TEXT: [u8; 6] = [0x01, 0x80, 0x00, 0x00, 0x00, 0x00];
    /// Masked empty non-final continuation frame (FIN=0, opcode=0x0, MASK=1, len=0, mask=0).
    const EMPTY_NONFINAL_CONTINUATION: [u8; 6] = [0x00, 0x80, 0x00, 0x00, 0x00, 0x00];

    #[test]
    fn handshake_deadline_bounds_trickled_empty_continuation_frames() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();

        let client = thread::spawn(move || {
            let stream = TcpStream::connect(addr).unwrap();
            let (mut ws, _resp) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
            let raw = ws.get_mut();
            if raw.write_all(&EMPTY_NONFINAL_TEXT).is_err() {
                return;
            }
            for _ in 0..30 {
                thread::sleep(Duration::from_millis(35));
                if raw.write_all(&EMPTY_NONFINAL_CONTINUATION).is_err() {
                    return;
                }
            }
        });

        let (server_stream, _) = listener.accept().unwrap();
        let stopping = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let bounded = HandshakeDeadlineStream::new(
            server_stream,
            started + Duration::from_millis(150),
            MAX_HANDSHAKE_RAW_BYTES,
            stopping,
        );
        let mut ws = tungstenite::accept_with_config(bounded, Some(ws_config())).unwrap();
        let err = read_handshake_text(&mut ws).unwrap_err();
        let elapsed = started.elapsed();
        drop(ws);
        client.join().unwrap();

        assert_eq!(err, "Handshake timed out.");
        assert!(
            elapsed < Duration::from_millis(500),
            "trickled empty continuation frames exceeded total handshake deadline: {elapsed:?}"
        );
    }

    #[test]
    fn handshake_byte_budget_stops_empty_continuation_frame_flood() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();

        let client = thread::spawn(move || {
            let stream = TcpStream::connect(addr).unwrap();
            let (mut ws, _resp) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
            let raw = ws.get_mut();
            if raw.write_all(&EMPTY_NONFINAL_TEXT).is_err() {
                return;
            }
            let chunk = EMPTY_NONFINAL_CONTINUATION.repeat(256);
            for _ in 0..200 {
                if raw.write_all(&chunk).is_err() {
                    return;
                }
            }
        });

        let (server_stream, _) = listener.accept().unwrap();
        let stopping = Arc::new(AtomicBool::new(false));
        let started = Instant::now();
        let bounded = HandshakeDeadlineStream::new(
            server_stream,
            started + Duration::from_secs(10),
            MAX_HANDSHAKE_RAW_BYTES,
            stopping,
        );
        let mut ws = tungstenite::accept_with_config(bounded, Some(ws_config())).unwrap();
        let err = read_handshake_text(&mut ws).unwrap_err();
        let elapsed = started.elapsed();
        drop(ws);
        client.join().unwrap();

        assert_eq!(err, "Handshake message is too large.");
        assert!(
            elapsed < Duration::from_secs(2),
            "empty continuation flood was not bounded promptly: {elapsed:?}"
        );
    }

    fn test_control() -> (Arc<ConnectionControl>, UnixStream) {
        let (wake_tx, wake_rx) = nonblocking_wake_pair().unwrap();
        let control = ConnectionControl::new(DeviceId::generate(), "hash".to_owned(), wake_tx);
        (Arc::new(control), wake_rx)
    }

    fn test_core(dir: &std::path::Path) -> Core {
        let tools = crate::tools::env::ToolPaths::from_path_env(
            "/usr/bin:/bin",
            crate::tools::env::PathSource::Fallback,
            None,
        );
        let mut deps = crate::CoreDeps::system(tools, dir.to_path_buf());
        deps.default_device_name = Some("Laptop".to_owned());
        Core::open_in_memory(deps).unwrap()
    }

    #[test]
    fn messages_left_when_the_socket_drains_are_sent_before_waiting() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = thread::spawn(move || {
            let stream = TcpStream::connect(addr).unwrap();
            tungstenite::client(format!("ws://{addr}/"), stream)
                .unwrap()
                .0
        });
        let (server_stream, _) = listener.accept().unwrap();
        let bounded = HandshakeDeadlineStream::new(
            server_stream,
            Instant::now() + Duration::from_secs(10),
            MAX_HANDSHAKE_RAW_BYTES,
            Arc::new(AtomicBool::new(false)),
        );
        let mut ws = tungstenite::accept_with_config(bounded, Some(ws_config())).unwrap();
        let _client = client.join().unwrap();

        // The socket was full, so this stayed queued. It has room again now.
        let (control, _wake_rx) = test_control();
        control.push_message(ServerMessage::SessionAttached { id: 1 });
        let mut need_write_flush = true;

        assert!(matches!(
            before_poll(&mut ws, &control, &mut need_write_flush),
            BeforePoll::GoAgain
        ));
        assert!(!need_write_flush);
    }

    #[test]
    fn a_detached_channel_cannot_touch_the_one_that_reuses_its_id() {
        let dir = tempfile::tempdir().unwrap();
        let core = test_core(dir.path());
        let (control, _wake_rx) = test_control();
        let channels = Arc::new(Mutex::new(ConnectionChannels::default()));
        let target = ChannelTarget::Terminal(TerminalId::generate());
        let reserve = || reserve_channel(&control, &channels, 1, target).unwrap().0;

        let old = reserve();
        old.remove();
        let new = reserve();

        assert!(!old.is_open());
        assert!(!old.end());
        assert!(!old.finish_attach(&core, target, 1));
        old.remove();

        assert!(new.is_open());
        assert!(new.finish_attach(&core, target, 2));
        assert!(!old.end());
        assert!(new.end());
        assert!(!new.is_open());
    }

    #[test]
    fn detaching_does_not_free_the_worker_still_attaching() {
        let (control, _wake_rx) = test_control();
        let channels = Arc::new(Mutex::new(ConnectionChannels::default()));
        let target = ChannelTarget::Session(SessionId::generate());
        let mut slots = Vec::new();
        for id in 0..u64::try_from(MAX_ATTACH_WORKERS).unwrap() {
            let (channel, slot) = reserve_channel(&control, &channels, id, target).unwrap();
            channel.remove();
            slots.push(slot);
        }
        assert!(reserve_channel(&control, &channels, 1_000, target).is_err());

        // One finishing makes room for another.
        drop(slots.pop());
        assert!(reserve_channel(&control, &channels, 1_000, target).is_ok());
    }

    #[test]
    fn a_terminal_out_of_view_keeps_its_input_worker_until_it_has_typed_everything() {
        let worker = |unfinished| TerminalInputWorker {
            tx: mpsc::sync_channel(1).0,
            unfinished: Arc::new(AtomicUsize::new(unfinished)),
        };
        let (busy, idle) = (TerminalId::generate(), TerminalId::generate());
        let mut inputs = HashMap::from([(busy, worker(1)), (idle, worker(0))]);

        forget_idle_inputs(&mut inputs, &ConnectionChannels::default());
        assert!(inputs.contains_key(&busy));
        assert!(!inputs.contains_key(&idle));

        inputs[&busy].unfinished.store(0, Ordering::Release);
        forget_idle_inputs(&mut inputs, &ConnectionChannels::default());
        assert!(inputs.is_empty());
    }

    fn read_server_message(ws: &mut WebSocket<TcpStream>) -> ServerMessage {
        let frame = ws.read().unwrap();
        let Message::Text(text) = frame else {
            panic!("expected server text frame, got {frame:?}");
        };
        serde_json::from_str(text.as_str()).unwrap()
    }

    #[test]
    fn pending_handshake_interrupt_after_hello_ok_does_not_drop_disconnected_frame() {
        use crate::CoreDeps;
        use crate::actions::{Action, ActionOutcome, Actor};
        use crate::tools::env::{PathSource, ToolPaths};

        let dir = tempfile::tempdir().unwrap();
        let core = Arc::new(
            Core::open_in_memory(CoreDeps::system(
                ToolPaths::from_path_env("", PathSource::Fallback, None),
                dir.path().to_path_buf(),
            ))
            .unwrap(),
        );
        let _enabled = core
            .dispatch(
                Actor::Human,
                Action::SetRemoteAccessConfig {
                    enabled: true,
                    port: None,
                },
            )
            .unwrap();
        let client_id = DeviceId::generate();
        let ActionOutcome::PairingCodeCreated { code, .. } = core
            .dispatch(Actor::Human, Action::CreatePairingCode)
            .unwrap()
        else {
            panic!("expected PairingCodeCreated");
        };
        let token = core
            .redeem_pairing_code(&code, client_id, "Laptop")
            .unwrap()
            .token;
        let app_version = core.app_version().to_owned();

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();

        let client = thread::spawn(move || {
            let stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let (mut ws, _resp) = tungstenite::client(format!("ws://{addr}/"), stream).unwrap();
            let hello = serde_json::to_string(&ClientMessage::Hello {
                protocol_version: PROTOCOL_VERSION,
                app_version,
                device_id: client_id,
                device_name: "Laptop".to_owned(),
                auth: HelloAuth::Token { token },
            })
            .unwrap();
            ws.send(Message::text(hello)).unwrap();
            let first = read_server_message(&mut ws);
            assert!(
                matches!(first, ServerMessage::HelloOk { .. }),
                "expected HelloOk, got {first:?}"
            );
            let second = read_server_message(&mut ws);
            assert!(
                matches!(
                    second,
                    ServerMessage::Disconnected {
                        code: DisconnectCode::HostShuttingDown,
                        ..
                    }
                ),
                "expected HostShuttingDown Disconnected frame, got {second:?}"
            );
        });

        let (server_stream, _) = listener.accept().unwrap();
        let pending = Arc::new(PendingHandshakes::default());
        let conn_id = 42;
        let handshake_guard =
            HandshakeSocketGuard::register(&pending, conn_id, server_stream.try_clone().unwrap())
                .unwrap();
        let stopping = Arc::new(AtomicBool::new(false));
        let bounded = HandshakeDeadlineStream::new(
            server_stream,
            Instant::now() + HANDSHAKE_TIMEOUT,
            MAX_HANDSHAKE_RAW_BYTES,
            Arc::clone(&stopping),
        );
        let mut ws = tungstenite::accept_with_config(bounded, Some(ws_config())).unwrap();

        let authed = perform_handshake(&core, &stopping, conn_id, handshake_guard, &mut ws)
            .expect("handshake should succeed");

        // Simulate `stop_with` setting `stopping = true` and interrupting pending
        // handshakes right after `HelloOk` was sent, before `disconnect_all` runs.
        stopping.store(true, Ordering::Release);
        assert!(
            ws.get_mut().flush().is_ok(),
            "HelloOk write/flush path must not abort once stopping flips"
        );
        pending.interrupt_all();

        let conn_core = Arc::clone(&core);
        let conn_thread = thread::spawn(move || {
            run_authenticated_connection(&conn_core, conn_id, ws, authed);
        });
        thread::sleep(Duration::from_millis(25));
        core.remote_hub.disconnect_all(
            DisconnectCode::HostShuttingDown,
            "The host is shutting down.",
        );

        conn_thread.join().unwrap();
        client.join().unwrap();
        core.shutdown();
    }
}
