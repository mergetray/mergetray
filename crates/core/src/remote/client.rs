//! Client-side remote access WebSocket client and target resolution.
//!
//! Speaks the versioned JSON wire protocol in [`crate::remote::protocol`] over
//! synchronous `tungstenite` using a non-blocking `poll(2)` I/O thread. Supports
//! pairing (`HelloAuth::Pair`) and bearer-token (`HelloAuth::Token`) handshakes,
//! concurrent correlated [`Request`]/[`Response`] calls, live session and
//! terminal channels, application keepalive probes, and host-pushed [`ServerMessage::StateChanged`] /
//! [`ServerMessage::StreamGitChanged`] notices.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error as WsError, Message, WebSocket};

use crate::Core;
use crate::device::DeviceIdentity;
use crate::error::{ApiError, ApiErrorKind, CoreError};
use crate::ids::{DeviceId, SessionId, StreamId, TerminalId};
use crate::remote::protocol::{
    ClientMessage, DisconnectCode, HelloAuth, HelloErrorCode, PROTOCOL_VERSION, ServerMessage,
};
use crate::remote_access::validate_host_port;
use crate::request::{Request, Response};
use crate::sessions::SessionSink;
use crate::terminals::TerminalSink;
use crate::tools::process::ToolError;

/// Maximum WebSocket frame/message and write buffer sizes (matches host).
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum inbound frames drained before yielding back to outbound/close handling.
const MAX_INBOUND_FRAMES_PER_TURN: usize = 32;

/// Short write bound when sending a clean WebSocket close frame.
const CLOSE_FLUSH_TIMEOUT: Duration = Duration::from_millis(500);

/// Default TCP dial timeout.
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Default handshake timeout (HTTP upgrade + `Hello`/`HelloOk`, matches host).
const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Default timeout for a single correlated remote request.
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// Default idle interval before sending an application-level `Ping`.
const DEFAULT_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);

/// Default maximum wait for a keepalive `Pong` (or any inbound traffic) before
/// considering the connection dead.
const DEFAULT_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(10);

/// Tuning options for [`RemoteClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientOptions {
    pub connect_timeout: Duration,
    pub handshake_timeout: Duration,
    pub request_timeout: Duration,
    pub keepalive_interval: Duration,
    pub keepalive_timeout: Duration,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            keepalive_interval: DEFAULT_KEEPALIVE_INTERVAL,
            keepalive_timeout: DEFAULT_KEEPALIVE_TIMEOUT,
        }
    }
}

/// Local client device identity advertised during the WebSocket `Hello` handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteClientIdentity {
    pub device_id: DeviceId,
    pub device_name: String,
    pub app_version: String,
}

/// Information returned once when a pairing handshake succeeds.
#[derive(Clone, PartialEq, Eq)]
pub struct PairedHostInfo {
    pub host: DeviceIdentity,
    pub issued_token: String,
    pub connected_address: String,
}

impl fmt::Debug for PairedHostInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairedHostInfo")
            .field("host", &self.host)
            .field("issued_token", &"[redacted]")
            .field("connected_address", &self.connected_address)
            .finish()
    }
}

/// Why an authenticated [`RemoteClient`] connection ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteDisconnect {
    /// Host sent an explicit [`ServerMessage::Disconnected`] frame.
    Server {
        code: DisconnectCode,
        message: String,
    },
    /// Local caller invoked [`RemoteClient::close`] or dropped the client.
    LocalClose,
    /// Socket/WebSocket error, EOF, or keepalive timeout.
    Transport { reason: String },
}

impl RemoteDisconnect {
    pub(crate) fn to_api_error(&self) -> ApiError {
        match self {
            Self::Server {
                code: DisconnectCode::Revoked | DisconnectCode::HostDisabled,
                message,
            } => ApiError {
                kind: ApiErrorKind::Invalid,
                message: message.clone(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
            Self::Server {
                code:
                    DisconnectCode::HostShuttingDown
                    | DisconnectCode::SlowClient
                    | DisconnectCode::ProtocolError,
                message,
            } => ApiError {
                kind: ApiErrorKind::Tool,
                message: message.clone(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
            Self::LocalClose => ApiError {
                kind: ApiErrorKind::Tool,
                message: "The remote connection was closed.".to_owned(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
            Self::Transport { reason } => ApiError {
                kind: ApiErrorKind::Tool,
                message: "The remote connection was lost.".to_owned(),
                detail: Some(reason.clone()),
                existing_stream_id: None,
                existing_repository_id: None,
            },
        }
    }
}

/// Asynchronous notices pushed by the host or emitted when the connection drops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteClientNotice {
    StateChanged,
    StreamGitChanged { stream_id: StreamId },
    Disconnected(RemoteDisconnect),
}

/// Callback receiving host-pushed notices and disconnect events from [`RemoteClient`].
pub type RemoteNoticeSink = Arc<dyn Fn(RemoteClientNotice) + Send + Sync>;

/// Failures while dialing or completing the initial WebSocket `Hello` handshake.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RemoteClientError {
    #[error("{message}")]
    HelloRejected {
        code: HelloErrorCode,
        message: String,
        host_protocol_version: u32,
        host_app_version: String,
    },
    #[error("Connected to unexpected device {actual} (expected {expected}).")]
    UnexpectedHostIdentity {
        expected: DeviceId,
        actual: DeviceId,
    },
    #[error("A device cannot connect to itself.")]
    SelfConnection,
    #[error(
        "Refusing to connect to {address} ({ip}) over unencrypted WebSocket. Use Tailscale, a private VPN address, or a loopback SSH tunnel."
    )]
    DisallowedAddress { address: String, ip: IpAddr },
    #[error("{0}")]
    Protocol(String),
    #[error("{0}")]
    Transport(String),
}

impl RemoteClientError {
    pub fn to_api_error(&self) -> ApiError {
        match self {
            Self::HelloRejected { message, .. } => ApiError {
                kind: ApiErrorKind::Invalid,
                message: message.clone(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
            Self::UnexpectedHostIdentity { .. }
            | Self::SelfConnection
            | Self::DisallowedAddress { .. } => ApiError {
                kind: ApiErrorKind::Invalid,
                message: self.to_string(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
            Self::Protocol(message) | Self::Transport(message) => ApiError {
                kind: ApiErrorKind::Tool,
                message: message.clone(),
                detail: None,
                existing_stream_id: None,
                existing_repository_id: None,
            },
        }
    }
}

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
            "Tailscale is not installed or not on PATH. Install and connect Tailscale, or enter a host:port address.".to_owned()
        }
        ToolError::Output { detail, .. } => {
            format!("Tailscale did not return a usable peer list: {detail}")
        }
        ToolError::Cancelled { .. }
        | ToolError::Spawn { .. }
        | ToolError::Timeout { .. }
        | ToolError::Failed { .. } => format!("Tailscale is unavailable: {error}"),
    }
}

fn format_ip_port(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => format!("[{v6}]:{port}"),
    }
}

/// Resolves a Tailscale peer's current IP address via `tailscale status --json`
/// and returns a `host:port` string suitable for dialing.
pub fn resolve_tailscale_peer_address(
    core: &Core,
    node_id: &str,
    port: u16,
) -> Result<String, CoreError> {
    let trimmed = node_id.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid("Tailscale node ID cannot be blank."));
    }
    if port == 0 {
        return Err(CoreError::invalid("Port must be between 1 and 65535."));
    }
    let tailscale = core
        .deps
        .tools
        .tailscale()
        .map_err(|error| CoreError::Invalid(format_tailscale_error(&error)))?;
    let status = tailscale
        .status()
        .map_err(|error| CoreError::Invalid(format_tailscale_error(&error)))?;
    if !status.is_running() {
        return Err(CoreError::Invalid(
            "Tailscale is not running on this computer. Start Tailscale and try again.".to_owned(),
        ));
    }
    let Some(peer) = status.peers.iter().find(|peer| peer.id == trimmed) else {
        return Err(CoreError::Invalid(format!(
            "Tailscale peer `{trimmed}` was not found on your tailnet."
        )));
    };
    if !peer.online {
        return Err(CoreError::Invalid(format!(
            "{} is offline on Tailscale.",
            peer.short_name()
        )));
    }
    let Some(ip) = peer.preferred_ip() else {
        return Err(CoreError::Invalid(format!(
            "Tailscale peer {} has no usable IP address.",
            peer.short_name()
        )));
    };
    if ip.is_unspecified() || ip.is_multicast() {
        return Err(CoreError::Invalid(format!(
            "Refusing to connect to invalid Tailscale address {ip}."
        )));
    }
    Ok(format_ip_port(ip, port))
}

/// Resolves the dial address for a saved remote host, preferring an explicit
/// `host:port` address when configured and falling back to Tailscale peer
/// resolution by `tailscale_node_id`.
pub fn resolve_host_dial_address(
    core: &Core,
    address: Option<&str>,
    tailscale_node_id: Option<&str>,
    default_tailscale_port: u16,
) -> Result<String, CoreError> {
    if let Some(raw_address) = address {
        return validate_host_port(raw_address);
    }
    if let Some(node_id) = tailscale_node_id {
        return resolve_tailscale_peer_address(core, node_id, default_tailscale_port);
    }
    Err(CoreError::invalid(
        "No address or Tailscale peer is configured for this remote host.",
    ))
}

/// Cancellation handle that also interrupts any blocking handshake socket I/O
/// immediately by shutting down registered `TcpStream` handles.
#[derive(Debug, Default)]
pub(crate) struct DialCancel {
    cancelled: AtomicBool,
    next_id: AtomicU64,
    sockets: Mutex<HashMap<u64, TcpStream>>,
}

impl DialCancel {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let pending: Vec<TcpStream> = self
            .sockets
            .lock()
            .map_or_default(|mut map| map.drain().map(|(_, stream)| stream).collect());
        for stream in pending {
            let _shutdown = stream.shutdown(Shutdown::Both);
        }
    }

    fn register(self: &Arc<Self>, stream: TcpStream) -> Option<DialSocketGuard> {
        let Ok(mut sockets) = self.sockets.lock() else {
            return None;
        };
        if self.is_cancelled() {
            let _shutdown = stream.shutdown(Shutdown::Both);
            return None;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let _prev = sockets.insert(id, stream);
        Some(DialSocketGuard {
            cancel: Arc::clone(self),
            id,
        })
    }
}

struct DialSocketGuard {
    cancel: Arc<DialCancel>,
    id: u64,
}

impl Drop for DialSocketGuard {
    fn drop(&mut self) {
        if let Ok(mut sockets) = self.cancel.sockets.lock() {
            let _removed = sockets.remove(&self.id);
        }
    }
}

/// Wraps a `TcpStream` so HTTP upgrade and the initial `Hello` exchange share
/// one absolute deadline and immediate cancellation.
#[derive(Debug)]
struct ClientStream {
    stream: TcpStream,
    deadline: Option<Instant>,
    cancelled: Arc<DialCancel>,
}

impl ClientStream {
    const fn new(stream: TcpStream, deadline: Instant, cancelled: Arc<DialCancel>) -> Self {
        Self {
            stream,
            deadline: Some(deadline),
            cancelled,
        }
    }

    fn finish_handshake(&mut self) -> io::Result<()> {
        self.deadline = None;
        self.stream.set_nonblocking(true)?;
        let _clear_read = self.stream.set_read_timeout(None);
        let _clear_write = self.stream.set_write_timeout(None);
        Ok(())
    }

    fn prepare_close_write(&mut self, timeout: Duration) {
        self.deadline = None;
        let _blocking = self.stream.set_nonblocking(false);
        let _write_timeout = self.stream.set_write_timeout(Some(timeout));
    }

    fn remaining_deadline(&self) -> io::Result<Option<Duration>> {
        let Some(deadline) = self.deadline else {
            return Ok(None);
        };
        if self.cancelled.is_cancelled() {
            return Err(io::Error::new(
                ErrorKind::ConnectionAborted,
                "Connection attempt was cancelled.",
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

impl AsFd for ClientStream {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(remaining) = self.remaining_deadline()? {
            self.stream.set_read_timeout(Some(remaining))?;
        }
        self.stream.read(buf)
    }
}

impl Write for ClientStream {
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

/// Returns whether `ip` is on an allowed local, Tailscale, or private VPN route
/// for unencrypted remote access WebSocket connections.
fn is_allowed_remote_dial_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [first, second, _, _] = v4.octets();
            let is_cgnat = first == 100 && (second & 0b1100_0000) == 64;
            v4.is_loopback() || v4.is_private() || is_cgnat
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_allowed_remote_dial_ip(IpAddr::V4(mapped));
            }
            let [first, ..] = v6.segments();
            let is_ula = (first & 0xfe00) == 0xfc00;
            v6.is_loopback() || is_ula
        }
    }
}

fn dial_tcp(
    address: &str,
    timeout: Duration,
    cancelled: &DialCancel,
) -> Result<(TcpStream, SocketAddr), RemoteClientError> {
    if cancelled.is_cancelled() {
        return Err(RemoteClientError::Transport(
            "Connection attempt was cancelled.".to_owned(),
        ));
    }
    let addrs: Vec<SocketAddr> = address
        .to_socket_addrs()
        .map_err(|error| {
            RemoteClientError::Transport(format!("Could not resolve `{address}`: {error}"))
        })?
        .collect();
    if addrs.is_empty() {
        return Err(RemoteClientError::Transport(format!(
            "No network addresses found for `{address}`."
        )));
    }
    for socket_addr in &addrs {
        if !is_allowed_remote_dial_ip(socket_addr.ip()) {
            return Err(RemoteClientError::DisallowedAddress {
                address: address.to_owned(),
                ip: socket_addr.ip(),
            });
        }
    }
    let deadline = Instant::now() + timeout;
    let mut last_error: Option<io::Error> = None;
    for socket_addr in addrs {
        if cancelled.is_cancelled() {
            return Err(RemoteClientError::Transport(
                "Connection attempt was cancelled.".to_owned(),
            ));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&socket_addr, remaining) {
            Ok(stream) => {
                let _nodelay = stream.set_nodelay(true);
                return Ok((stream, socket_addr));
            }
            Err(error) => {
                last_error = Some(error);
            }
        }
    }
    Err(RemoteClientError::Transport(match last_error {
        Some(error) => format!("Could not connect to {address}: {error}"),
        None => format!("Timed out connecting to {address}."),
    }))
}

fn read_hello_reply(ws: &mut WebSocket<ClientStream>) -> Result<ServerMessage, RemoteClientError> {
    loop {
        match ws.read() {
            Ok(Message::Text(text)) => {
                return serde_json::from_str::<ServerMessage>(text.as_str()).map_err(|error| {
                    RemoteClientError::Protocol(format!(
                        "Host returned an invalid handshake message: {error}"
                    ))
                });
            }
            Ok(Message::Ping(_)) => {
                let _flushed = ws.flush();
            }
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                return Err(RemoteClientError::Transport(
                    "Host closed the connection before completing the handshake.".to_owned(),
                ));
            }
            Ok(Message::Binary(_) | Message::Frame(_)) => {
                return Err(RemoteClientError::Protocol(
                    "Host sent a binary frame during handshake.".to_owned(),
                ));
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::ConnectionAborted => {
                return Err(RemoteClientError::Transport(
                    "Connection attempt was cancelled.".to_owned(),
                ));
            }
            Err(WsError::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                return Err(RemoteClientError::Transport(
                    "Timed out waiting for handshake response from host.".to_owned(),
                ));
            }
            Err(error) => {
                return Err(RemoteClientError::Transport(format!(
                    "Handshake failed: {error}"
                )));
            }
        }
    }
}

/// The host's answer to a message with an `id`.
enum Reply {
    Response(Box<Response>),
    SessionAttached,
    TerminalAttached(bool),
}

/// Receives a channel's events on the I/O thread, so it must not block.
#[derive(Clone)]
enum ChannelSink {
    Session(SessionSink),
    Terminal(TerminalSink),
}

struct ClientIoState {
    outbound: VecDeque<ClientMessage>,
    pending: HashMap<u64, mpsc::Sender<Result<Reply, ApiError>>>,
    /// Live views, by the id of the message that attached them.
    channels: HashMap<u64, ChannelSink>,
    closed: bool,
    close_reason: Option<RemoteDisconnect>,
}

impl ClientIoState {
    fn new() -> Self {
        Self {
            outbound: VecDeque::new(),
            pending: HashMap::new(),
            channels: HashMap::new(),
            closed: false,
            close_reason: None,
        }
    }
}

struct ClientShared {
    io: Mutex<ClientIoState>,
    wake_tx: UnixStream,
    closed: AtomicBool,
    closing_local: AtomicBool,
    raw_socket: TcpStream,
}

impl ClientShared {
    fn wake(&self) {
        wake_tx_notify(&self.wake_tx);
    }

    fn finish_close(&self, reason: RemoteDisconnect) -> Option<RemoteDisconnect> {
        let Ok(mut state) = self.io.lock() else {
            self.closed.store(true, Ordering::Release);
            return None;
        };
        if state.closed {
            return None;
        }
        state.closed = true;
        state.outbound.clear();
        state.close_reason = Some(reason.clone());
        self.closed.store(true, Ordering::Release);
        let api_error = reason.to_api_error();
        let channels = std::mem::take(&mut state.channels);
        let waiters: Vec<_> = state.pending.drain().map(|(_, tx)| tx).collect();
        drop(state);
        drop(channels);
        for waiter in waiters {
            let _sent = waiter.send(Err(api_error.clone()));
        }
        Some(reason)
    }

    fn pop_outbound(&self) -> Option<ClientMessage> {
        let mut state = self.io.lock().ok()?;
        if state.closed {
            return None;
        }
        state.outbound.pop_front()
    }

    fn has_outbound(&self) -> bool {
        self.io
            .lock()
            .is_ok_and(|state| !state.closed && !state.outbound.is_empty())
    }

    fn complete_request(&self, id: u64, result: Result<Reply, ApiError>) {
        let waiter = self
            .io
            .lock()
            .ok()
            .and_then(|mut state| state.pending.remove(&id));
        if let Some(tx) = waiter {
            let _sent = tx.send(result);
        }
    }

    fn channel(&self, id: u64) -> Option<ChannelSink> {
        self.io.lock().ok()?.channels.get(&id).cloned()
    }

    /// Forgets a channel the host has already ended.
    fn end_channel(&self, id: u64) {
        let ended = self
            .io
            .lock()
            .ok()
            .and_then(|mut state| state.channels.remove(&id));
        drop(ended);
    }

    /// Stops delivering a channel and tells the host to stop sending it.
    fn detach_channel(&self, id: u64) {
        let Ok(mut state) = self.io.lock() else {
            return;
        };
        if state.channels.remove(&id).is_none() || state.closed {
            return;
        }
        state
            .outbound
            .push_back(ClientMessage::Detach { channel_id: id });
        drop(state);
        self.wake();
    }
}

/// An active, authenticated WebSocket client connected to one remote host.
pub struct RemoteClient {
    host: DeviceIdentity,
    connected_address: String,
    request_timeout: Duration,
    next_request_id: AtomicU64,
    shared: Arc<ClientShared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for RemoteClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteClient")
            .field("host", &self.host)
            .field("connected_address", &self.connected_address)
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

struct HandshakeSuccess {
    ws: WebSocket<ClientStream>,
    host: DeviceIdentity,
    issued_token: Option<String>,
    connected_address: String,
    raw_socket: TcpStream,
}

fn cancel_or_transport(
    cancelled: &DialCancel,
    detail: impl FnOnce() -> String,
) -> RemoteClientError {
    if cancelled.is_cancelled() {
        RemoteClientError::Transport("Connection attempt was cancelled.".to_owned())
    } else {
        RemoteClientError::Transport(detail())
    }
}

fn check_host(
    protocol_version: u32,
    host_id: DeviceId,
    own_id: DeviceId,
    expected: Option<DeviceId>,
) -> Result<(), RemoteClientError> {
    if protocol_version != PROTOCOL_VERSION {
        return Err(RemoteClientError::Protocol(format!(
            "Incompatible remote access protocol (expected v{PROTOCOL_VERSION}, host replied v{protocol_version})."
        )));
    }
    if host_id == own_id {
        return Err(RemoteClientError::SelfConnection);
    }
    match expected {
        Some(expected) if host_id != expected => Err(RemoteClientError::UnexpectedHostIdentity {
            expected,
            actual: host_id,
        }),
        Some(_) | None => Ok(()),
    }
}

fn perform_client_handshake(
    address: &str,
    identity: &RemoteClientIdentity,
    expected_host_id: Option<DeviceId>,
    auth: HelloAuth,
    options: &ClientOptions,
    cancelled: &Arc<DialCancel>,
) -> Result<HandshakeSuccess, RemoteClientError> {
    let normalized = validate_host_port(address)
        .map_err(|error| RemoteClientError::Transport(error.to_string()))?;
    let is_pairing = matches!(auth, HelloAuth::Pair { .. });
    let (stream, _peer_addr) = dial_tcp(&normalized, options.connect_timeout, cancelled)?;
    let raw_socket = stream.try_clone().map_err(|error| {
        RemoteClientError::Transport(format!("Could not clone remote socket: {error}"))
    })?;
    let cancel_socket = stream.try_clone().map_err(|error| {
        RemoteClientError::Transport(format!("Could not clone remote socket: {error}"))
    })?;
    let Some(_cancel_guard) = cancelled.register(cancel_socket) else {
        return Err(RemoteClientError::Transport(
            "Connection attempt was cancelled.".to_owned(),
        ));
    };

    let deadline = Instant::now() + options.handshake_timeout;
    let bounded = ClientStream::new(stream, deadline, Arc::clone(cancelled));
    let url = format!("ws://{normalized}/");
    let (mut ws, _http_response) =
        tungstenite::client::client_with_config(url, bounded, Some(ws_config())).map_err(
            |error| cancel_or_transport(cancelled, || format!("WebSocket upgrade failed: {error}")),
        )?;

    let hello = ClientMessage::Hello {
        protocol_version: PROTOCOL_VERSION,
        app_version: identity.app_version.clone(),
        device_id: identity.device_id,
        device_name: identity.device_name.clone(),
        auth,
    };
    let text = serde_json::to_string(&hello)
        .map_err(|error| RemoteClientError::Protocol(format!("Could not encode hello: {error}")))?;
    ws.send(Message::text(text)).map_err(|error| {
        cancel_or_transport(cancelled, || {
            format!("Could not send hello handshake: {error}")
        })
    })?;

    let reply = read_hello_reply(&mut ws).map_err(|error| {
        if cancelled.is_cancelled() {
            RemoteClientError::Transport("Connection attempt was cancelled.".to_owned())
        } else {
            error
        }
    })?;
    match reply {
        ServerMessage::HelloOk {
            protocol_version,
            app_version: _host_app_version,
            host,
            issued_token,
        } => {
            check_host(
                protocol_version,
                host.id,
                identity.device_id,
                expected_host_id,
            )?;
            if is_pairing && issued_token.as_deref().is_none_or(str::is_empty) {
                return Err(RemoteClientError::Protocol(
                    "Host accepted pairing without issuing a bearer token.".to_owned(),
                ));
            }
            Ok(HandshakeSuccess {
                ws,
                host,
                issued_token,
                connected_address: normalized,
                raw_socket,
            })
        }
        ServerMessage::HelloError {
            code,
            message,
            host_protocol_version,
            host_app_version,
        } => Err(RemoteClientError::HelloRejected {
            code,
            message,
            host_protocol_version,
            host_app_version,
        }),
        ServerMessage::Response { .. }
        | ServerMessage::Error { .. }
        | ServerMessage::SessionAttached { .. }
        | ServerMessage::SessionEvent { .. }
        | ServerMessage::TerminalAttached { .. }
        | ServerMessage::TerminalEvent { .. }
        | ServerMessage::StateChanged
        | ServerMessage::StreamGitChanged { .. }
        | ServerMessage::Pong { .. }
        | ServerMessage::Disconnected { .. } => Err(RemoteClientError::Protocol(
            "Host sent an unexpected message before completing handshake.".to_owned(),
        )),
    }
}

impl RemoteClient {
    /// Connects to `address` (`host:port`) and redeems a one-time pairing code,
    /// returning the live authenticated [`RemoteClient`] and the issued bearer token.
    pub fn pair(
        address: &str,
        identity: &RemoteClientIdentity,
        code: &str,
        options: ClientOptions,
        on_notice: RemoteNoticeSink,
    ) -> Result<(Self, PairedHostInfo), RemoteClientError> {
        let cancelled = Arc::new(DialCancel::default());
        Self::pair_with_cancel(address, identity, code, options, on_notice, &cancelled)
    }

    pub(crate) fn pair_with_cancel(
        address: &str,
        identity: &RemoteClientIdentity,
        code: &str,
        options: ClientOptions,
        on_notice: RemoteNoticeSink,
        cancelled: &Arc<DialCancel>,
    ) -> Result<(Self, PairedHostInfo), RemoteClientError> {
        let trimmed_code = code.trim();
        if trimmed_code.is_empty() {
            return Err(RemoteClientError::HelloRejected {
                code: HelloErrorCode::PairingFailed,
                message: "Enter the pairing code shown on the host computer.".to_owned(),
                host_protocol_version: PROTOCOL_VERSION,
                host_app_version: identity.app_version.clone(),
            });
        }
        let success = perform_client_handshake(
            address,
            identity,
            None,
            HelloAuth::Pair {
                code: trimmed_code.to_owned(),
            },
            &options,
            cancelled,
        )?;
        let Some(issued_token) = success.issued_token else {
            return Err(RemoteClientError::Protocol(
                "Host accepted pairing without issuing a bearer token.".to_owned(),
            ));
        };
        let info = PairedHostInfo {
            host: success.host.clone(),
            issued_token,
            connected_address: success.connected_address.clone(),
        };
        let client = Self::spawn_authenticated(
            success.ws,
            success.host,
            success.connected_address,
            success.raw_socket,
            options,
            on_notice,
        )?;
        Ok((client, info))
    }

    /// Connects to `address` (`host:port`) using a previously issued per-device
    /// bearer token. When `expected_host_id` is `Some`, refuses if the remote
    /// host reports a different [`DeviceId`].
    pub fn connect_with_token(
        address: &str,
        identity: &RemoteClientIdentity,
        expected_host_id: Option<DeviceId>,
        token: &str,
        options: ClientOptions,
        on_notice: RemoteNoticeSink,
    ) -> Result<(Self, DeviceIdentity, String), RemoteClientError> {
        let cancelled = Arc::new(DialCancel::default());
        Self::connect_with_token_cancel(
            address,
            identity,
            expected_host_id,
            token,
            options,
            on_notice,
            &cancelled,
        )
    }

    pub(crate) fn connect_with_token_cancel(
        address: &str,
        identity: &RemoteClientIdentity,
        expected_host_id: Option<DeviceId>,
        token: &str,
        options: ClientOptions,
        on_notice: RemoteNoticeSink,
        cancelled: &Arc<DialCancel>,
    ) -> Result<(Self, DeviceIdentity, String), RemoteClientError> {
        let success = perform_client_handshake(
            address,
            identity,
            expected_host_id,
            HelloAuth::Token {
                token: token.to_owned(),
            },
            &options,
            cancelled,
        )?;
        let host = success.host.clone();
        let connected_address = success.connected_address.clone();
        let client = Self::spawn_authenticated(
            success.ws,
            success.host,
            success.connected_address,
            success.raw_socket,
            options,
            on_notice,
        )?;
        Ok((client, host, connected_address))
    }

    fn spawn_authenticated(
        mut ws: WebSocket<ClientStream>,
        host: DeviceIdentity,
        connected_address: String,
        raw_socket: TcpStream,
        options: ClientOptions,
        on_notice: RemoteNoticeSink,
    ) -> Result<Self, RemoteClientError> {
        ws.get_mut().finish_handshake().map_err(|error| {
            RemoteClientError::Transport(format!("Could not configure remote socket: {error}"))
        })?;
        let (wake_tx, wake_rx) = nonblocking_wake_pair().map_err(|error| {
            RemoteClientError::Transport(format!("Could not create client wake pipe: {error}"))
        })?;
        let shared = Arc::new(ClientShared {
            io: Mutex::new(ClientIoState::new()),
            wake_tx,
            closed: AtomicBool::new(false),
            closing_local: AtomicBool::new(false),
            raw_socket,
        });
        let loop_shared = Arc::clone(&shared);
        let keepalive_interval = options.keepalive_interval;
        let keepalive_timeout = options.keepalive_timeout;
        let thread = thread::Builder::new()
            .name(format!("remote-ws-client-{}", host.id))
            .spawn(move || {
                run_client_loop(
                    ws,
                    wake_rx,
                    &loop_shared,
                    keepalive_interval,
                    keepalive_timeout,
                    &on_notice,
                );
            })
            .map_err(|error| {
                RemoteClientError::Transport(format!(
                    "Could not start remote client I/O thread: {error}"
                ))
            })?;

        Ok(Self {
            host,
            connected_address,
            request_timeout: options.request_timeout,
            next_request_id: AtomicU64::new(1),
            shared,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub const fn host_identity(&self) -> &DeviceIdentity {
        &self.host
    }

    pub fn connected_address(&self) -> &str {
        &self.connected_address
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    /// Returns why this client closed, if it has already disconnected.
    pub fn close_reason(&self) -> Option<RemoteDisconnect> {
        self.shared
            .io
            .lock()
            .ok()
            .and_then(|state| state.close_reason.clone())
    }

    /// Sends one correlated [`Request`] to the remote host using the default timeout.
    pub fn request(&self, request: Request) -> Result<Response, ApiError> {
        self.request_with_timeout(request, self.request_timeout)
    }

    /// Sends one correlated [`Request`] to the remote host, waiting up to `timeout`.
    pub fn request_with_timeout(
        &self,
        request: Request,
        timeout: Duration,
    ) -> Result<Response, ApiError> {
        let id = self.next_id();
        // Terminal input has its own messages, which the host runs in order.
        let message = if let Request::WriteTerminal { terminal_id, data } = request {
            ClientMessage::WriteTerminal {
                id,
                terminal_id,
                data,
            }
        } else if let Request::ResizeTerminal {
            terminal_id,
            rows,
            cols,
        } = request
        {
            ClientMessage::ResizeTerminal {
                id,
                terminal_id,
                rows,
                cols,
            }
        } else {
            ClientMessage::Request {
                id,
                request: Box::new(request),
            }
        };
        match self.call(id, message, None, timeout)? {
            Reply::Response(response) => Ok(*response),
            Reply::SessionAttached | Reply::TerminalAttached(_) => Err(unexpected_reply()),
        }
    }

    /// Streams a session's live events to `sink`. Returns the channel to pass
    /// to [`Self::detach_channel`].
    pub(crate) fn attach_session(
        &self,
        session_id: SessionId,
        sink: SessionSink,
    ) -> Result<u64, ApiError> {
        let id = self.next_id();
        let message = ClientMessage::AttachSession { id, session_id };
        match self.call(
            id,
            message,
            Some(ChannelSink::Session(sink)),
            self.request_timeout,
        )? {
            Reply::SessionAttached => Ok(id),
            Reply::Response(_) | Reply::TerminalAttached(_) => Err(unexpected_reply()),
        }
    }

    /// Streams a terminal to `sink`, like [`Core::attach_terminal_as`]. Returns
    /// the channel to pass to [`Self::detach_channel`], or `None` when the
    /// terminal has ended or another device kept it.
    pub(crate) fn attach_terminal(
        &self,
        terminal_id: TerminalId,
        resume: bool,
        sink: TerminalSink,
    ) -> Result<Option<u64>, ApiError> {
        let id = self.next_id();
        let message = ClientMessage::AttachTerminal {
            id,
            terminal_id,
            resume,
        };
        match self.call(
            id,
            message,
            Some(ChannelSink::Terminal(sink)),
            self.request_timeout,
        )? {
            Reply::TerminalAttached(attached) => Ok(attached.then_some(id)),
            Reply::Response(_) | Reply::SessionAttached => Err(unexpected_reply()),
        }
    }

    pub(crate) fn detach_channel(&self, channel_id: u64) {
        self.shared.detach_channel(channel_id);
    }

    fn next_id(&self) -> u64 {
        self.next_request_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Sends `message` and waits for the reply with its `id`. Events for
    /// `channel` start arriving before that reply does.
    fn call(
        &self,
        id: u64,
        message: ClientMessage,
        channel: Option<ChannelSink>,
        timeout: Duration,
    ) -> Result<Reply, ApiError> {
        let (tx, rx) = mpsc::channel();
        {
            let Ok(mut state) = self.shared.io.lock() else {
                return Err(ApiError::internal(
                    "Remote client state lock was poisoned.".to_owned(),
                ));
            };
            if state.closed {
                return Err(state
                    .close_reason
                    .as_ref()
                    .unwrap_or(&RemoteDisconnect::LocalClose)
                    .to_api_error());
            }
            let _prev = state.pending.insert(id, tx);
            if let Some(sink) = channel {
                let _prev = state.channels.insert(id, sink);
            }
            state.outbound.push_back(message);
        }
        self.shared.wake();

        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut state) = self.shared.io.lock() {
                    let _removed = state.pending.remove(&id);
                    state.outbound.retain(|queued| queued.id() != Some(id));
                }
                self.shared.detach_channel(id);
                Err(ApiError {
                    kind: ApiErrorKind::Tool,
                    message: format!("Request to {} timed out.", self.host.name),
                    detail: None,
                    existing_stream_id: None,
                    existing_repository_id: None,
                })
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let reason = self
                    .shared
                    .io
                    .lock()
                    .ok()
                    .and_then(|state| state.close_reason.clone())
                    .unwrap_or(RemoteDisconnect::LocalClose);
                Err(reason.to_api_error())
            }
        }
    }

    /// Signals the I/O thread to close cleanly and joins it if not called from
    /// within the I/O thread itself.
    pub fn close(&self) {
        self.shared.closing_local.store(true, Ordering::Release);
        let _ignored = self.shared.finish_close(RemoteDisconnect::LocalClose);
        self.shared.wake();
        let _shutdown = self.shared.raw_socket.shutdown(Shutdown::Both);
        let handle = self.thread.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = handle
            && handle.thread().id() != thread::current().id()
            && handle.join().is_err()
        {
            tracing::error!("remote WebSocket client thread panicked");
        }
    }
}

fn unexpected_reply() -> ApiError {
    ApiError::internal("The host sent an unexpected reply.".to_owned())
}

impl Drop for RemoteClient {
    fn drop(&mut self) {
        self.close();
    }
}

enum OutboundStep {
    Continue,
    Close(RemoteDisconnect),
}

fn drain_outbound(
    ws: &mut WebSocket<ClientStream>,
    shared: &ClientShared,
    need_write_flush: &mut bool,
) -> OutboundStep {
    while let Some(message) = shared.pop_outbound() {
        let Ok(text) = serde_json::to_string(&message) else {
            return OutboundStep::Close(RemoteDisconnect::Transport {
                reason: "Could not serialize outbound remote message.".to_owned(),
            });
        };
        match ws.write(Message::text(text)) {
            Ok(()) => {
                *need_write_flush = true;
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                *need_write_flush = true;
                break;
            }
            Err(error) => {
                return OutboundStep::Close(RemoteDisconnect::Transport {
                    reason: format!("Write failed: {error}"),
                });
            }
        }
    }

    if *need_write_flush {
        match ws.flush() {
            Ok(()) => *need_write_flush = false,
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => {
                return OutboundStep::Close(RemoteDisconnect::Transport {
                    reason: format!("Flush failed: {error}"),
                });
            }
        }
    }

    OutboundStep::Continue
}

enum InboundStep {
    Drained,
    Yield,
    Close(RemoteDisconnect),
}

fn handle_server_text(
    text: &str,
    shared: &ClientShared,
    on_notice: &RemoteNoticeSink,
) -> Option<RemoteDisconnect> {
    match serde_json::from_str::<ServerMessage>(text) {
        Ok(ServerMessage::Response { id, response }) => {
            shared.complete_request(id, Ok(Reply::Response(response)));
            None
        }
        Ok(ServerMessage::Error { id, error }) => {
            shared.end_channel(id);
            shared.complete_request(id, Err(error));
            None
        }
        Ok(ServerMessage::SessionAttached { id }) => {
            shared.complete_request(id, Ok(Reply::SessionAttached));
            None
        }
        Ok(ServerMessage::TerminalAttached { id, attached }) => {
            if !attached {
                shared.end_channel(id);
            }
            shared.complete_request(id, Ok(Reply::TerminalAttached(attached)));
            None
        }
        Ok(ServerMessage::SessionEvent { channel_id, event }) => {
            if let Some(ChannelSink::Session(sink)) = shared.channel(channel_id)
                && sink(*event).is_err()
            {
                shared.detach_channel(channel_id);
            }
            None
        }
        Ok(ServerMessage::TerminalEvent { channel_id, event }) => {
            if let Some(ChannelSink::Terminal(sink)) = shared.channel(channel_id) {
                if event.ends_view() {
                    shared.end_channel(channel_id);
                }
                sink(event);
            }
            None
        }
        Ok(ServerMessage::StateChanged) => {
            on_notice(RemoteClientNotice::StateChanged);
            None
        }
        Ok(ServerMessage::StreamGitChanged { stream_id }) => {
            on_notice(RemoteClientNotice::StreamGitChanged { stream_id });
            None
        }
        Ok(ServerMessage::Pong { .. }) => None,
        Ok(ServerMessage::Disconnected { code, message }) => {
            Some(RemoteDisconnect::Server { code, message })
        }
        Ok(ServerMessage::HelloOk { .. } | ServerMessage::HelloError { .. }) => {
            Some(RemoteDisconnect::Transport {
                reason: "Host sent an unexpected handshake frame after authentication.".to_owned(),
            })
        }
        Err(error) => Some(RemoteDisconnect::Transport {
            reason: format!("Host sent an unreadable protocol message: {error}"),
        }),
    }
}

fn drain_inbound(
    ws: &mut WebSocket<ClientStream>,
    shared: &ClientShared,
    on_notice: &RemoteNoticeSink,
    need_write_flush: &mut bool,
    last_activity: &mut Instant,
    awaiting_pong_since: &mut Option<Instant>,
) -> InboundStep {
    for _ in 0..MAX_INBOUND_FRAMES_PER_TURN {
        if shared.closing_local.load(Ordering::Acquire) {
            return InboundStep::Close(RemoteDisconnect::LocalClose);
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                *last_activity = Instant::now();
                *awaiting_pong_since = None;
                if let Some(disconnect) = handle_server_text(text.as_str(), shared, on_notice) {
                    return InboundStep::Close(disconnect);
                }
            }
            Ok(Message::Ping(_)) => {
                *last_activity = Instant::now();
                *awaiting_pong_since = None;
                *need_write_flush = true;
            }
            Ok(Message::Pong(_)) => {
                *last_activity = Instant::now();
                *awaiting_pong_since = None;
            }
            Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                return InboundStep::Close(RemoteDisconnect::Transport {
                    reason: "Host closed the remote connection.".to_owned(),
                });
            }
            Ok(Message::Binary(_) | Message::Frame(_)) => {
                return InboundStep::Close(RemoteDisconnect::Transport {
                    reason: "Host sent an unsupported binary frame.".to_owned(),
                });
            }
            Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                return InboundStep::Drained;
            }
            Err(error) => {
                return InboundStep::Close(RemoteDisconnect::Transport {
                    reason: format!("Remote connection ended: {error}"),
                });
            }
        }
    }
    InboundStep::Yield
}

fn duration_to_timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(1),
        tv_nsec: i64::from(duration.subsec_nanos()),
    }
}

enum KeepaliveStep {
    Wait(Duration),
    PingSent,
    Close(RemoteDisconnect),
}

fn check_keepalive(
    ws: &mut WebSocket<ClientStream>,
    last_activity: Instant,
    awaiting_pong_since: &mut Option<Instant>,
    ping_seq: &mut u64,
    keepalive_interval: Duration,
    keepalive_timeout: Duration,
    need_write_flush: &mut bool,
) -> KeepaliveStep {
    let now = Instant::now();
    if let Some(sent_at) = *awaiting_pong_since {
        let Some(remaining) = (sent_at + keepalive_timeout).checked_duration_since(now) else {
            return KeepaliveStep::Close(RemoteDisconnect::Transport {
                reason: "Host stopped responding to keepalive probes.".to_owned(),
            });
        };
        return KeepaliveStep::Wait(remaining.max(Duration::from_millis(1)));
    }
    if let Some(remaining) = (last_activity + keepalive_interval).checked_duration_since(now) {
        return KeepaliveStep::Wait(remaining.max(Duration::from_millis(1)));
    }
    *ping_seq = ping_seq.wrapping_add(1);
    let ping = ClientMessage::Ping {
        seq: Some(*ping_seq),
    };
    let Ok(text) = serde_json::to_string(&ping) else {
        return KeepaliveStep::Close(RemoteDisconnect::Transport {
            reason: "Could not encode keepalive ping.".to_owned(),
        });
    };
    match ws.write(Message::text(text)) {
        Ok(()) => {}
        Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
        Err(error) => {
            return KeepaliveStep::Close(RemoteDisconnect::Transport {
                reason: format!("Could not send keepalive ping: {error}"),
            });
        }
    }
    *need_write_flush = true;
    *awaiting_pong_since = Some(now);
    KeepaliveStep::PingSent
}

fn run_client_loop(
    mut ws: WebSocket<ClientStream>,
    mut wake_rx: UnixStream,
    shared: &ClientShared,
    keepalive_interval: Duration,
    keepalive_timeout: Duration,
    on_notice: &RemoteNoticeSink,
) {
    let mut need_write_flush = false;
    let mut last_activity = Instant::now();
    let mut awaiting_pong_since: Option<Instant> = None;
    let mut ping_seq: u64 = 0;

    let disconnect_reason = loop {
        if shared.closing_local.load(Ordering::Acquire) {
            break RemoteDisconnect::LocalClose;
        }
        if let OutboundStep::Close(reason) = drain_outbound(&mut ws, shared, &mut need_write_flush)
        {
            break reason;
        }
        match drain_inbound(
            &mut ws,
            shared,
            on_notice,
            &mut need_write_flush,
            &mut last_activity,
            &mut awaiting_pong_since,
        ) {
            InboundStep::Close(reason) => break reason,
            InboundStep::Yield => continue,
            InboundStep::Drained => {}
        }
        if shared.closing_local.load(Ordering::Acquire) {
            break RemoteDisconnect::LocalClose;
        }
        if shared.has_outbound() {
            continue;
        }
        if need_write_flush {
            match ws.flush() {
                Ok(()) => need_write_flush = false,
                Err(WsError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => {
                    break RemoteDisconnect::Transport {
                        reason: format!("Flush failed: {error}"),
                    };
                }
            }
        }
        let next_wait = match check_keepalive(
            &mut ws,
            last_activity,
            &mut awaiting_pong_since,
            &mut ping_seq,
            keepalive_interval,
            keepalive_timeout,
            &mut need_write_flush,
        ) {
            KeepaliveStep::Wait(wait) => wait,
            KeepaliveStep::PingSent => continue,
            KeepaliveStep::Close(reason) => break reason,
        };
        let tcp_flags = if need_write_flush {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        let mut fds = [
            PollFd::new(ws.get_ref(), tcp_flags),
            PollFd::new(&wake_rx, PollFlags::IN),
        ];
        let timeout = duration_to_timespec(next_wait);
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) => drain_wake_rx(&mut wake_rx),
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => {
                break RemoteDisconnect::Transport {
                    reason: format!("Socket poll failed: {error}"),
                };
            }
        }
    };

    if matches!(disconnect_reason, RemoteDisconnect::LocalClose) {
        ws.get_mut().prepare_close_write(CLOSE_FLUSH_TIMEOUT);
        let _closed = ws.close(None);
        let _flushed = ws.flush();
    }

    let final_reason = if shared.closing_local.load(Ordering::Acquire) {
        RemoteDisconnect::LocalClose
    } else {
        disconnect_reason
    };
    if let Some(reported) = shared.finish_close(final_reason) {
        on_notice(RemoteClientNotice::Disconnected(reported));
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, TcpListener};

    use super::*;

    #[test]
    fn timed_out_request_is_removed_from_outbound_queue_when_unsent() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let raw_socket = TcpStream::connect(addr).unwrap();
        let _accepted = listener.accept().unwrap();
        let (wake_tx, _wake_rx) = nonblocking_wake_pair().unwrap();

        let shared = Arc::new(ClientShared {
            io: Mutex::new(ClientIoState::new()),
            wake_tx,
            closed: AtomicBool::new(false),
            closing_local: AtomicBool::new(false),
            raw_socket,
        });
        // Construct a client with no running I/O thread so the queued request remains unsent.
        let client = RemoteClient {
            host: DeviceIdentity {
                id: DeviceId::generate(),
                name: "Studio".to_owned(),
            },
            connected_address: addr.to_string(),
            request_timeout: Duration::from_millis(10),
            next_request_id: AtomicU64::new(1),
            shared: Arc::clone(&shared),
            thread: Mutex::new(None),
        };

        let err = client
            .request_with_timeout(Request::ListStreams, Duration::from_millis(5))
            .unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::Tool);

        let state = shared.io.lock().unwrap();
        assert!(state.pending.is_empty());
        assert!(
            state.outbound.is_empty(),
            "unsent timed-out request must be removed from outbound queue"
        );
    }

    #[test]
    fn keepalive_ping_treats_would_block_as_non_fatal() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server_thread = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            tungstenite::accept(stream).unwrap()
        });

        let tcp = TcpStream::connect(addr).unwrap();
        let cancel = Arc::new(DialCancel::default());
        let stream = ClientStream::new(tcp, Instant::now() + Duration::from_secs(5), cancel);
        let mut config = ws_config();
        config.write_buffer_size = 0;
        let (mut client_ws, _resp) =
            tungstenite::client::client_with_config(format!("ws://{addr}/"), stream, Some(config))
                .unwrap();
        let _server_ws = server_thread.join().unwrap();
        client_ws.get_mut().finish_handshake().unwrap();

        // Fill the non-blocking socket's kernel send buffer so the next write hits WouldBlock.
        let payload = "x".repeat(64 * 1024);
        let mut hit_would_block = false;
        for _ in 0..256 {
            match client_ws.write(Message::text(payload.clone())) {
                Ok(()) => {}
                Err(WsError::Io(err)) if err.kind() == ErrorKind::WouldBlock => {
                    hit_would_block = true;
                    break;
                }
                Err(err) => panic!("unexpected write error while filling send buffer: {err}"),
            }
        }
        assert!(hit_would_block, "expected non-blocking send buffer to fill");

        let mut awaiting_pong_since = None;
        let mut ping_seq = 0;
        let mut need_write_flush = false;
        let step = check_keepalive(
            &mut client_ws,
            Instant::now().checked_sub(Duration::from_secs(60)).unwrap(),
            &mut awaiting_pong_since,
            &mut ping_seq,
            Duration::from_secs(1),
            Duration::from_secs(5),
            &mut need_write_flush,
        );
        assert!(matches!(step, KeepaliveStep::PingSent));
        assert!(need_write_flush);
        assert!(awaiting_pong_since.is_some());
    }

    #[test]
    fn dial_rejects_public_and_non_private_addresses_before_connecting() {
        use std::net::Ipv6Addr;

        // Allowed: loopback, Tailscale CGNAT/ULA, and RFC1918/ULA private VPN addresses.
        for allowed in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(100, 127, 255, 254)),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
            IpAddr::V4(Ipv4Addr::new(172, 16, 1, 2)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6("fd7a:115c:a1e0::1".parse().unwrap()),
            IpAddr::V6("::ffff:100.64.0.1".parse().unwrap()),
        ] {
            assert!(
                is_allowed_remote_dial_ip(allowed),
                "expected {allowed} to be allowed"
            );
        }

        // Rejected: public internet IPs, unspecified, multicast, link-local, mapped public.
        for rejected in [
            IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
            IpAddr::V4(Ipv4Addr::new(100, 63, 255, 255)),
            IpAddr::V4(Ipv4Addr::new(100, 128, 0, 1)),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
            IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
            IpAddr::V6("2606:4700:4700::1111".parse().unwrap()),
            IpAddr::V6("fe80::1".parse().unwrap()),
            IpAddr::V6("::ffff:1.1.1.1".parse().unwrap()),
        ] {
            assert!(
                !is_allowed_remote_dial_ip(rejected),
                "expected {rejected} to be rejected"
            );
        }

        let cancel = DialCancel::default();
        let err = dial_tcp("1.1.1.1:47323", Duration::from_secs(1), &cancel).unwrap_err();
        assert!(matches!(
            err,
            RemoteClientError::DisallowedAddress { ip, .. } if ip == IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))
        ));
    }
}
