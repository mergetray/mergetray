//! Multi-host remote access connection manager with reconnect grace period and
//! in-memory last-known stream/PR caching.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor};
use crate::error::{ApiError, ApiErrorKind, CoreError};
use crate::ids::{DeviceId, SessionId, StreamId, TerminalId};
use crate::pulls::PullRequest;
use crate::queries::StreamSummary;
use crate::remote::client::{
    ClientOptions, DialCancel, RemoteClient, RemoteClientError, RemoteClientIdentity,
    RemoteClientNotice, RemoteDisconnect, resolve_host_dial_address,
    resolve_tailscale_peer_address,
};
use crate::remote::hub::TERMINAL_RESET;
use crate::remote::protocol::{DisconnectCode, HelloErrorCode};
use crate::remote_access::{
    DEFAULT_REMOTE_ACCESS_PORT, RemoteHost, RemoteHostCredentials, hash_device_token,
    validate_host_port,
};
use crate::request::{Request, Response};
use crate::sessions::SessionSink;
use crate::terminals::{TerminalEvent, TerminalSink};
use crate::time::Timestamp;

/// Default grace period before transitioning a momentarily dropped connection
/// from `Reconnecting` to `Offline`.
const DEFAULT_RECONNECT_GRACE_PERIOD: Duration = Duration::from_secs(5);

/// Default retry cadence during the reconnect grace period.
const DEFAULT_GRACE_RETRY_INTERVAL: Duration = Duration::from_millis(250);

/// Initial retry delay once a host has transitioned to `Offline`.
const DEFAULT_INITIAL_RETRY_DELAY: Duration = Duration::from_secs(1);

/// Maximum retry delay while polling an offline host in the background.
const DEFAULT_MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Idle fallback wait for the saved-hosts reconciler thread.
const DEFAULT_RECONCILE_POLL_INTERVAL: Duration = Duration::from_secs(60);

/// Machine-readable category for a non-retryable remote connection error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RemoteConnectionErrorCode {
    VersionMismatch,
    ProtocolMismatch,
    AuthFailed,
    Revoked,
    HostDisabled,
    HostIdentityMismatch,
    ProtocolError,
}

/// Live connection state for one saved remote host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum RemoteConnectionState {
    /// Explicitly disconnected; automatic reconnect is paused.
    Disconnected,
    /// Establishing a connection to the host.
    Connecting,
    /// Authenticated and serving requests.
    Connected { address: String },
    /// Lost connection transiently; retrying within the brief reconnect grace period.
    Reconnecting { reason: String },
    /// Host is unreachable; retrying in the background with capped backoff.
    Offline { reason: String },
    /// Host rejected the connection (revoked, version mismatch, host disabled, etc.).
    Error {
        code: RemoteConnectionErrorCode,
        message: String,
    },
}

/// Live connection status and metadata for one saved remote host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteHostConnectionStatus {
    pub device_id: DeviceId,
    pub name: String,
    pub address: Option<String>,
    pub tailscale_node_id: Option<String>,
    pub state: RemoteConnectionState,
    pub last_connected_at: Option<Timestamp>,
    pub has_cached_streams: bool,
}

/// Target computer to dial when pairing with a one-time pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum RemotePairTarget {
    /// Resolve a Tailscale peer by its stable node ID and dial its IP.
    TailscalePeer {
        node_id: String,
        #[serde(default)]
        port: Option<u16>,
    },
    /// Dial an explicit `host:port` (for SSH tunnels, custom ports, or other VPNs).
    Address { address: String },
}

/// Webview/transport payload emitted when a remote host's live connection state
/// changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteConnectionChange {
    pub device_id: DeviceId,
    pub state: RemoteConnectionState,
}

/// Events emitted by [`RemoteClientManager`] to its transport host (e.g. Tauri shell).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteManagerEvent {
    StateChanged {
        device_id: DeviceId,
    },
    StreamGitChanged {
        device_id: DeviceId,
        stream_id: StreamId,
    },
    ConnectionStatusChanged {
        device_id: DeviceId,
        state: RemoteConnectionState,
    },
}

/// Callback receiving manager events for webview/UI forwarding.
pub type RemoteManagerEventSink = Arc<dyn Fn(RemoteManagerEvent) + Send + Sync>;

/// Tuning options for [`RemoteClientManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteManagerOptions {
    pub client: ClientOptions,
    pub default_tailscale_port: u16,
    pub reconnect_grace_period: Duration,
    pub grace_retry_interval: Duration,
    pub initial_retry_delay: Duration,
    pub max_retry_delay: Duration,
    pub reconcile_poll_interval: Duration,
}

impl Default for RemoteManagerOptions {
    fn default() -> Self {
        Self {
            client: ClientOptions::default(),
            default_tailscale_port: DEFAULT_REMOTE_ACCESS_PORT,
            reconnect_grace_period: DEFAULT_RECONNECT_GRACE_PERIOD,
            grace_retry_interval: DEFAULT_GRACE_RETRY_INTERVAL,
            initial_retry_delay: DEFAULT_INITIAL_RETRY_DELAY,
            max_retry_delay: DEFAULT_MAX_RETRY_DELAY,
            reconcile_poll_interval: DEFAULT_RECONCILE_POLL_INTERVAL,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CredentialFingerprint {
    address: Option<String>,
    tailscale_node_id: Option<String>,
    token_hash: String,
}

impl CredentialFingerprint {
    fn from_credentials(creds: &RemoteHostCredentials) -> Self {
        Self {
            address: creds.host.address.clone(),
            tailscale_node_id: creds.host.tailscale_node_id.clone(),
            token_hash: hash_device_token(&creds.token),
        }
    }
}

#[derive(Debug, Default, Clone)]
struct HostCache {
    streams: Option<Vec<StreamSummary>>,
    pull_requests: Option<Vec<PullRequest>>,
}

enum HostCommand {
    ConnectNow {
        reply: mpsc::Sender<Result<RemoteHostConnectionStatus, ApiError>>,
    },
    DisconnectNow {
        reply: mpsc::Sender<RemoteHostConnectionStatus>,
    },
    InstallPaired {
        conn_gen: u64,
        creds: RemoteHostCredentials,
        client: Arc<RemoteClient>,
        address: String,
        reply: mpsc::Sender<RemoteHostConnectionStatus>,
    },
    CredentialsChanged(RemoteHostCredentials),
    Stop,
}

struct HostSharedState {
    host: RemoteHost,
    /// The latest details sent to the supervisor, which may not have applied
    /// them yet.
    fingerprint: CredentialFingerprint,
    state: RemoteConnectionState,
    active: Option<(u64, Arc<RemoteClient>)>,
    cache: HostCache,
    focused_stream: Option<StreamId>,
    focus_seq: u64,
    commands: Vec<HostCommand>,
    disconnected_notice: Option<(u64, RemoteDisconnect)>,
    stopping: bool,
}

#[derive(Clone)]
enum LiveTarget {
    Session(SessionId, SessionSink),
    Terminal(TerminalId, TerminalSink),
}

/// A session or terminal the interface is watching on a remote host. It
/// outlives connections: each new one attaches it again.
struct LiveView {
    target: LiveTarget,
    /// The connection it was last attached on, or is attaching on.
    conn_gen: Option<u64>,
    /// Its channel there, once attached.
    channel: Option<u64>,
    /// Whether the viewer has been shown the terminal, so a later reconnect
    /// resumes politely rather than taking over. Set by the first output, as a
    /// connection can drop between that and the reply to the attach.
    shown: Arc<AtomicBool>,
}

impl LiveView {
    /// Claims the view for an attach on connection `conn_gen`. Returns false
    /// when that connection or a newer one already has it.
    fn claim(&mut self, conn_gen: u64) -> bool {
        if self.conn_gen.is_some_and(|current| current >= conn_gen) {
            return false;
        }
        self.conn_gen = Some(conn_gen);
        self.channel = None;
        true
    }
}

#[derive(Default)]
struct LiveViews {
    last_token: u64,
    by_token: HashMap<u64, LiveView>,
}

struct HostEntry {
    device_id: DeviceId,
    state: Mutex<HostSharedState>,
    /// Never held while `state` is locked or a client is called.
    live: Mutex<LiveViews>,
    /// Serializes `FocusStream` requests (live and reconnect replays) so an
    /// older refocus thread cannot overwrite a newer focus update on the host.
    /// Lock ordering: always `focus_sync` before `state`.
    focus_sync: Mutex<()>,
    wake: Condvar,
    cancel_dial: Arc<DialCancel>,
    next_conn_gen: AtomicU64,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn shutdown_api_error() -> ApiError {
    ApiError {
        kind: ApiErrorKind::Tool,
        message: "Remote access manager is shutting down.".to_owned(),
        detail: None,
        existing_stream_id: None,
        existing_repository_id: None,
    }
}

fn settle_stopped_commands(commands: Vec<HostCommand>) {
    for command in commands {
        match command {
            HostCommand::ConnectNow { reply } => {
                let _sent = reply.send(Err(shutdown_api_error()));
            }
            HostCommand::InstallPaired { client, reply, .. } => {
                client.close();
                drop(reply);
            }
            HostCommand::DisconnectNow { reply } => {
                drop(reply);
            }
            HostCommand::CredentialsChanged(_) | HostCommand::Stop => {}
        }
    }
}

impl HostEntry {
    fn status_from(locked: &HostSharedState) -> RemoteHostConnectionStatus {
        RemoteHostConnectionStatus {
            device_id: locked.host.device_id,
            name: locked.host.name.clone(),
            address: locked.host.address.clone(),
            tailscale_node_id: locked.host.tailscale_node_id.clone(),
            state: locked.state.clone(),
            last_connected_at: locked.host.last_connected_at,
            has_cached_streams: locked.cache.streams.is_some(),
        }
    }

    fn status(&self) -> Result<RemoteHostConnectionStatus, ApiError> {
        let locked = self
            .state
            .lock()
            .map_err(|_poison| ApiError::internal("Remote host lock was poisoned.".to_owned()))?;
        Ok(Self::status_from(&locked))
    }

    fn active_client(&self) -> Option<(u64, Arc<RemoteClient>)> {
        self.state.lock().ok()?.active.clone()
    }

    fn remove_live(&self, token: u64) -> Option<LiveView> {
        self.live.lock().ok()?.by_token.remove(&token)
    }

    /// Ends a live view on behalf of connection `conn_gen`. Returns whether it's
    /// still live, because a newer connection has it.
    fn end_live(&self, token: u64, conn_gen: u64) -> bool {
        let Ok(mut live) = self.live.lock() else {
            return false;
        };
        let Some(view) = live.by_token.get(&token) else {
            return false;
        };
        if view.conn_gen.is_some_and(|current| current > conn_gen) {
            return true;
        }
        let _ended = live.by_token.remove(&token);
        false
    }

    /// Stops a live view for good.
    fn detach_live(&self, token: u64) {
        if let Some(LiveView {
            conn_gen: Some(conn_gen),
            channel: Some(channel),
            ..
        }) = self.remove_live(token)
            && let Some((active_gen, client)) = self.active_client()
            && active_gen == conn_gen
        {
            client.detach_channel(channel);
        }
    }

    fn send_command(&self, command: HostCommand) {
        let (client_to_close, rejected_commands) = if let Ok(mut locked) = self.state.lock() {
            if matches!(command, HostCommand::Stop) {
                locked.stopping = true;
                self.cancel_dial.cancel();
                let client = locked.active.take().map(|(_, client)| client);
                let queued = std::mem::take(&mut locked.commands);
                locked.commands.push(command);
                self.wake.notify_all();
                (client, queued)
            } else if locked.stopping {
                (None, vec![command])
            } else {
                locked.commands.push(command);
                self.wake.notify_all();
                (None, Vec::new())
            }
        } else {
            (None, vec![command])
        };
        settle_stopped_commands(rejected_commands);
        if let Some(client) = client_to_close {
            client.close();
        }
    }

    fn stop_and_join(&self) {
        self.send_command(HostCommand::Stop);
        let handle = self.thread.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = handle
            && handle.thread().id() != thread::current().id()
            && handle.join().is_err()
        {
            tracing::error!(device_id = %self.device_id, "remote host supervisor thread panicked");
        }
    }
}

type LateNoticeTarget = Arc<Mutex<Option<(Arc<HostEntry>, u64)>>>;

struct ResolvedPairTarget {
    dial_address: String,
    saved_address: Option<String>,
    saved_tailscale_node_id: Option<String>,
}

fn resolve_pair_target(
    core: &Core,
    target: RemotePairTarget,
    default_tailscale_port: u16,
) -> Result<ResolvedPairTarget, ApiError> {
    match target {
        RemotePairTarget::Address { address } => {
            let normalized = validate_host_port(&address).map_err(ApiError::from)?;
            Ok(ResolvedPairTarget {
                dial_address: normalized.clone(),
                saved_address: Some(normalized),
                saved_tailscale_node_id: None,
            })
        }
        RemotePairTarget::TailscalePeer { node_id, port } => {
            let trimmed = node_id.trim().to_owned();
            let dial_port = port.unwrap_or(default_tailscale_port);
            let resolved = resolve_tailscale_peer_address(core, &trimmed, dial_port)
                .map_err(ApiError::from)?;
            let explicit_addr = port
                .filter(|chosen| *chosen != default_tailscale_port)
                .map(|_| resolved.clone());
            Ok(ResolvedPairTarget {
                dial_address: resolved,
                saved_address: explicit_addr,
                saved_tailscale_node_id: Some(trimmed),
            })
        }
    }
}

struct InitialConnection {
    client: Arc<RemoteClient>,
    address: String,
    conn_gen: u64,
}

struct ManagerInner {
    core: Arc<Core>,
    options: RemoteManagerOptions,
    on_event: RemoteManagerEventSink,
    hosts: Mutex<HashMap<DeviceId, Arc<HostEntry>>>,
    /// Serializes `pair_host` and `reconcile_saved_hosts` so a freshly paired
    /// live client is installed before reconciliation runs for that device.
    reconcile_lock: Mutex<()>,
    stopping: Arc<AtomicBool>,
    cancel_pair: Arc<DialCancel>,
}

/// Ensures any host supervisors started during [`RemoteClientManager::start`]
/// are stopped and joined if a later startup step returns an error.
struct StartupGuard(Option<Arc<ManagerInner>>);

impl StartupGuard {
    fn disarm(&mut self) {
        let _disarmed = self.0.take();
    }
}

impl Drop for StartupGuard {
    fn drop(&mut self) {
        if let Some(inner) = self.0.take() {
            inner.shutdown_all_hosts();
        }
    }
}

/// Manages outbound WebSocket connections to all saved remote hosts, handling
/// pairing, Tailscale/host:port dialing, reconnect grace periods, in-memory
/// stream/PR caching, and server-pushed change notices.
pub struct RemoteClientManager {
    inner: Arc<ManagerInner>,
    reconciler: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for RemoteClientManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host_count = self.inner.hosts.lock().map_or(0, |map| map.len());
        f.debug_struct("RemoteClientManager")
            .field("host_count", &host_count)
            .field("stopping", &self.inner.stopping.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl RemoteClientManager {
    /// Starts managing connections for all saved remote hosts in `core`.
    pub fn start(
        core: Arc<Core>,
        options: RemoteManagerOptions,
        on_event: RemoteManagerEventSink,
    ) -> Result<Self, CoreError> {
        let inner = Arc::new(ManagerInner {
            core,
            options,
            on_event,
            hosts: Mutex::new(HashMap::new()),
            reconcile_lock: Mutex::new(()),
            stopping: Arc::new(AtomicBool::new(false)),
            cancel_pair: Arc::new(DialCancel::default()),
        });
        let mut startup_guard = StartupGuard(Some(Arc::clone(&inner)));
        inner.reconcile_saved_hosts()?;

        let worker_inner = Arc::clone(&inner);
        let reconciler = thread::Builder::new()
            .name("remote-client-reconciler".to_owned())
            .spawn(move || {
                while !worker_inner.stopping.load(Ordering::Acquire)
                    && !worker_inner.core.is_stopping()
                {
                    worker_inner
                        .core
                        .remote_hub
                        .wait_for_remote_hosts_change(worker_inner.options.reconcile_poll_interval);
                    if worker_inner.stopping.load(Ordering::Acquire)
                        || worker_inner.core.is_stopping()
                    {
                        break;
                    }
                    if let Err(error) = worker_inner.reconcile_saved_hosts() {
                        tracing::warn!(%error, "could not reconcile saved remote hosts");
                    }
                }
            })
            .map_err(|error| {
                CoreError::Invalid(format!("Could not start remote client reconciler: {error}"))
            })?;

        startup_guard.disarm();
        Ok(Self {
            inner,
            reconciler: Mutex::new(Some(reconciler)),
        })
    }

    /// Live connection statuses for every saved remote host, ordered to match
    /// [`Core::list_remote_hosts`].
    pub fn connections(&self) -> Result<Vec<RemoteHostConnectionStatus>, ApiError> {
        let saved = self
            .inner
            .core
            .list_remote_hosts()
            .map_err(ApiError::from)?;
        let entries: Vec<(RemoteHost, Option<Arc<HostEntry>>)> = {
            let map =
                self.inner.hosts.lock().map_err(|_poison| {
                    ApiError::internal("Remote hosts lock poisoned.".to_owned())
                })?;
            saved
                .into_iter()
                .map(|host| {
                    let entry = map.get(&host.device_id).cloned();
                    (host, entry)
                })
                .collect()
        };
        let mut statuses = Vec::with_capacity(entries.len());
        for (host, entry) in entries {
            if let Some(entry) = entry {
                statuses.push(entry.status()?);
            } else {
                statuses.push(RemoteHostConnectionStatus {
                    device_id: host.device_id,
                    name: host.name,
                    address: host.address,
                    tailscale_node_id: host.tailscale_node_id,
                    state: RemoteConnectionState::Connecting,
                    last_connected_at: host.last_connected_at,
                    has_cached_streams: false,
                });
            }
        }
        Ok(statuses)
    }

    /// Live connection status for one saved remote host, if saved.
    pub fn connection_status(
        &self,
        device_id: DeviceId,
    ) -> Result<Option<RemoteHostConnectionStatus>, ApiError> {
        let entry = self
            .inner
            .hosts
            .lock()
            .map_err(|_poison| ApiError::internal("Remote hosts lock poisoned.".to_owned()))?
            .get(&device_id)
            .cloned();
        entry.map(|entry| entry.status()).transpose()
    }

    /// Pairs with a remote host over Tailscale or explicit `host:port`, saves it
    /// via `Action::SaveRemoteHost`, and keeps the authenticated connection live.
    pub fn pair_host(
        &self,
        target: RemotePairTarget,
        code: &str,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        if code.trim().is_empty() {
            return Err(ApiError::from(CoreError::Invalid(
                "Enter the pairing code shown on the host computer.".to_owned(),
            )));
        }
        let resolved = resolve_pair_target(
            &self.inner.core,
            target,
            self.inner.options.default_tailscale_port,
        )?;
        let identity = local_client_identity(&self.inner.core).map_err(ApiError::from)?;
        let notice_target: LateNoticeTarget = Arc::new(Mutex::new(None));
        let callback_target = Arc::clone(&notice_target);
        let callback_inner = Arc::clone(&self.inner);
        let on_notice = Arc::new(move |notice: RemoteClientNotice| {
            let bound = callback_target.lock().ok().and_then(|slot| slot.clone());
            if let Some((entry, conn_gen)) = bound {
                handle_client_notice(&callback_inner, &entry, conn_gen, notice);
            }
        });

        let (client, paired) = RemoteClient::pair_with_cancel(
            &resolved.dial_address,
            &identity,
            code,
            self.inner.options.client,
            on_notice,
            &self.inner.cancel_pair,
        )
        .map_err(|error| error.to_api_error())?;

        self.install_paired_connection(
            &Arc::new(client),
            paired,
            resolved.saved_address,
            resolved.saved_tailscale_node_id,
            &notice_target,
        )
    }

    fn bind_paired_notice(
        &self,
        notice_target: &LateNoticeTarget,
        entry: &Arc<HostEntry>,
        client: &RemoteClient,
        conn_gen: u64,
    ) {
        if let Ok(mut bound) = notice_target.lock() {
            *bound = Some((Arc::clone(entry), conn_gen));
        }
        if let Some(reason) = client.close_reason() {
            handle_client_notice(
                &self.inner,
                entry,
                conn_gen,
                RemoteClientNotice::Disconnected(reason),
            );
        }
    }

    fn install_paired_connection(
        &self,
        client: &Arc<RemoteClient>,
        paired: crate::remote::client::PairedHostInfo,
        saved_address: Option<String>,
        saved_tailscale_node_id: Option<String>,
        notice_target: &LateNoticeTarget,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        let host_id = paired.host.id;
        // Serialize with `reconcile_saved_hosts` so dispatching `SaveRemoteHost`
        // cannot spawn a duplicate connection before we install `client`.
        let reconcile_guard = self.inner.reconcile_lock.lock().map_err(|_poison| {
            client.close();
            ApiError::internal("Remote reconcile lock was poisoned.".to_owned())
        })?;

        let saved_outcome = self
            .inner
            .core
            .dispatch(
                Actor::Human,
                Action::SaveRemoteHost {
                    device_id: host_id,
                    name: paired.host.name.clone(),
                    address: saved_address,
                    tailscale_node_id: saved_tailscale_node_id,
                    token: Some(paired.issued_token.clone()),
                },
            )
            .map_err(|error| {
                client.close();
                ApiError::from(error)
            })?;
        let ActionOutcome::RemoteHostSaved { host: saved_host } = saved_outcome else {
            client.close();
            return Err(ApiError::internal(format!(
                "Unexpected outcome while saving remote host: {saved_outcome:?}"
            )));
        };
        let connected_host = self
            .inner
            .core
            .record_remote_host_connected(host_id, Some(&paired.host.name))
            .ok()
            .flatten()
            .unwrap_or(saved_host);
        let creds = RemoteHostCredentials {
            host: connected_host,
            token: paired.issued_token,
        };

        let existing = self
            .inner
            .hosts
            .lock()
            .map_err(|_poison| {
                client.close();
                ApiError::internal("Remote hosts lock was poisoned.".to_owned())
            })?
            .get(&host_id)
            .cloned();

        if let Some(entry) = existing {
            let new_gen = entry.next_conn_gen.fetch_add(1, Ordering::Relaxed) + 1;
            let (reply_tx, reply_rx) = mpsc::channel();
            if let Ok(mut locked) = entry.state.lock() {
                locked.fingerprint = CredentialFingerprint::from_credentials(&creds);
            }
            entry.send_command(HostCommand::InstallPaired {
                conn_gen: new_gen,
                creds,
                client: Arc::clone(client),
                address: paired.connected_address,
                reply: reply_tx,
            });
            self.bind_paired_notice(notice_target, &entry, client, new_gen);
            drop(reconcile_guard);
            return reply_rx.recv().map_err(|_closed| {
                ApiError::internal("Remote host supervisor stopped while pairing.".to_owned())
            });
        }

        let provisional_gen = 1_u64;
        let entry = self.inner.spawn_host_entry(
            creds,
            Some(InitialConnection {
                client: Arc::clone(client),
                address: paired.connected_address,
                conn_gen: provisional_gen,
            }),
        )?;
        self.bind_paired_notice(notice_target, &entry, client, provisional_gen);
        if let Ok(mut map) = self.inner.hosts.lock() {
            let _prev = map.insert(host_id, Arc::clone(&entry));
        }
        let status = entry.status()?;
        (self.inner.on_event)(RemoteManagerEvent::ConnectionStatusChanged {
            device_id: host_id,
            state: status.state.clone(),
        });
        (self.inner.on_event)(RemoteManagerEvent::StateChanged { device_id: host_id });
        drop(reconcile_guard);
        Ok(status)
    }

    /// Connects (or retries) a saved remote host immediately, returning its
    /// updated status once the connection attempt completes.
    pub fn connect_host(
        &self,
        device_id: DeviceId,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        let entry = self.require_host_entry(device_id)?;
        let (reply_tx, reply_rx) = mpsc::channel();
        entry.send_command(HostCommand::ConnectNow { reply: reply_tx });
        reply_rx.recv().map_err(|_closed| {
            ApiError::internal("Remote host supervisor stopped while connecting.".to_owned())
        })?
    }

    /// Explicitly disconnects a saved remote host and pauses automatic reconnects.
    pub fn disconnect_host(
        &self,
        device_id: DeviceId,
    ) -> Result<RemoteHostConnectionStatus, ApiError> {
        let entry = self.require_host_entry(device_id)?;
        let (reply_tx, reply_rx) = mpsc::channel();
        entry.send_command(HostCommand::DisconnectNow { reply: reply_tx });
        reply_rx.recv().map_err(|_closed| {
            ApiError::internal("Remote host supervisor stopped while disconnecting.".to_owned())
        })
    }

    /// Routes one [`Request`] to the saved remote host `device_id`.
    ///
    /// - When connected, forwards over the live WebSocket and refreshes the
    ///   in-memory cache for `ListStreams` and `ListPullRequests`.
    /// - When reconnecting or offline, serves cached `ListStreams` /
    ///   `ListPullRequests` if available, while all other requests fail with a
    ///   plain offline/error [`ApiError`].
    pub fn request(&self, device_id: DeviceId, request: Request) -> Result<Response, ApiError> {
        let entry = self.require_host_entry(device_id)?;

        // Live views have this manager's tokens, not the host's.
        if let Request::DetachSession { token, .. } | Request::DetachTerminal { token, .. } =
            &request
        {
            entry.detach_live(*token);
            return Ok(Response::Unit);
        }

        // Serialize `FocusStream` requests with reconnect focus replays so a
        // delayed replay cannot overwrite a newer focus update on the host.
        let _focus_guard = if matches!(request, Request::FocusStream { .. }) {
            Some(entry.focus_sync.lock().map_err(|_poison| {
                ApiError::internal("Remote focus lock was poisoned.".to_owned())
            })?)
        } else {
            None
        };

        let (active_client, host_name, state_snapshot, cached_fallback) = {
            let mut locked = entry.state.lock().map_err(|_poison| {
                ApiError::internal("Remote host lock was poisoned.".to_owned())
            })?;
            if let Request::FocusStream { stream_id } = &request {
                locked.focused_stream = *stream_id;
                locked.focus_seq = locked.focus_seq.wrapping_add(1);
            }
            let fallback = cached_response_for(&request, &locked.cache);
            (
                locked.active.as_ref().map(|(_, client)| Arc::clone(client)),
                locked.host.name.clone(),
                locked.state.clone(),
                fallback,
            )
        };

        if let Some(client) = active_client {
            match client.request(request) {
                Ok(response) => {
                    update_cache_from_response(&entry, &response);
                    return Ok(response);
                }
                Err(error) => {
                    if client.is_closed()
                        && let Some(cached) = cached_fallback
                    {
                        return Ok(cached);
                    }
                    return Err(error);
                }
            }
        }

        if matches!(
            state_snapshot,
            RemoteConnectionState::Reconnecting { .. }
                | RemoteConnectionState::Offline { .. }
                | RemoteConnectionState::Connecting
        ) && let Some(cached) = cached_fallback
        {
            return Ok(cached);
        }

        Err(unavailable_api_error(&host_name, &state_snapshot))
    }

    /// Streams a session on a remote host to `sink`, across reconnects. Returns
    /// the token that [`Request::DetachSession`] takes for this device.
    pub fn attach_session(
        &self,
        device_id: DeviceId,
        session_id: SessionId,
        sink: SessionSink,
    ) -> Result<u64, ApiError> {
        let (token, _live) = self.attach_live(device_id, LiveTarget::Session(session_id, sink))?;
        Ok(token)
    }

    /// Streams a terminal on a remote host to `sink`, across reconnects, until
    /// it exits or another device takes it. Returns the token that
    /// [`Request::DetachTerminal`] takes for this device, or `None` if the
    /// terminal has already ended.
    pub fn attach_terminal(
        &self,
        device_id: DeviceId,
        terminal_id: TerminalId,
        sink: TerminalSink,
    ) -> Result<Option<u64>, ApiError> {
        let (token, live) = self.attach_live(device_id, LiveTarget::Terminal(terminal_id, sink))?;
        Ok(live.then_some(token))
    }

    /// Registers a live view and attaches it, now or once the host is back.
    /// Returns its token and whether it's still live.
    fn attach_live(
        &self,
        device_id: DeviceId,
        target: LiveTarget,
    ) -> Result<(u64, bool), ApiError> {
        let entry = self.require_host_entry(device_id)?;
        let token = {
            let mut live = entry
                .live
                .lock()
                .map_err(|_poison| ApiError::from(CoreError::LockPoisoned))?;
            live.last_token += 1;
            let token = live.last_token;
            let _previous = live.by_token.insert(
                token,
                LiveView {
                    target,
                    conn_gen: None,
                    channel: None,
                    shown: Arc::default(),
                },
            );
            token
        };
        // Registered first, so a connection made meanwhile attaches it.
        if let Some((conn_gen, client)) = entry.active_client() {
            return attach_live_view(&entry, token, &client, conn_gen).map(|live| (token, live));
        }
        let status = entry.status()?;
        match status.state {
            RemoteConnectionState::Connected { .. }
            | RemoteConnectionState::Connecting
            | RemoteConnectionState::Reconnecting { .. }
            | RemoteConnectionState::Offline { .. } => Ok((token, true)),
            RemoteConnectionState::Disconnected | RemoteConnectionState::Error { .. } => {
                let _removed = entry.remove_live(token);
                Err(unavailable_api_error(&status.name, &status.state))
            }
        }
    }

    /// Last-known in-memory streams for `device_id`, if fetched this run.
    pub fn cached_streams(&self, device_id: DeviceId) -> Option<Vec<StreamSummary>> {
        let entry = self.inner.hosts.lock().ok()?.get(&device_id).cloned()?;
        entry.state.lock().ok()?.cache.streams.clone()
    }

    /// Last-known in-memory pull requests for `device_id`, if fetched this run.
    pub fn cached_pull_requests(&self, device_id: DeviceId) -> Option<Vec<PullRequest>> {
        let entry = self.inner.hosts.lock().ok()?.get(&device_id).cloned()?;
        entry.state.lock().ok()?.cache.pull_requests.clone()
    }

    /// Stops all remote connections, wakes background supervisors, and joins all threads.
    pub fn shutdown(&self) {
        self.inner.shutdown_all_hosts();

        let reconciler = self.reconciler.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = reconciler
            && handle.thread().id() != thread::current().id()
            && handle.join().is_err()
        {
            tracing::error!("remote client reconciler thread panicked");
        }
    }

    fn require_host_entry(&self, device_id: DeviceId) -> Result<Arc<HostEntry>, ApiError> {
        let found = self
            .inner
            .hosts
            .lock()
            .map_err(|_poison| ApiError::internal("Remote hosts lock was poisoned.".to_owned()))?
            .get(&device_id)
            .cloned();
        found.ok_or_else(|| ApiError::from(CoreError::not_found("Remote host", &device_id)))
    }
}

impl Drop for RemoteClientManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl ManagerInner {
    fn shutdown_all_hosts(&self) {
        self.stopping.store(true, Ordering::Release);
        self.cancel_pair.cancel();
        self.core.remote_hub.notify_remote_hosts_changed();

        let entries: Vec<Arc<HostEntry>> = self
            .hosts
            .lock()
            .map_or_default(|mut map| map.drain().map(|(_, entry)| entry).collect());
        for entry in &entries {
            entry.send_command(HostCommand::Stop);
        }
        for entry in entries {
            entry.stop_and_join();
        }
    }

    fn reconcile_saved_hosts(self: &Arc<Self>) -> Result<(), CoreError> {
        let _guard = self
            .reconcile_lock
            .lock()
            .map_err(|_poison| CoreError::LockPoisoned)?;
        let saved = self.core.list_remote_host_credentials()?;
        let saved_ids: HashSet<DeviceId> = saved.iter().map(|creds| creds.host.device_id).collect();

        let removed: Vec<(DeviceId, Arc<HostEntry>)> = {
            let mut map = self
                .hosts
                .lock()
                .map_err(|_poison| CoreError::LockPoisoned)?;
            let to_remove: Vec<DeviceId> = map
                .keys()
                .copied()
                .filter(|id| !saved_ids.contains(id))
                .collect();
            to_remove
                .into_iter()
                .filter_map(|id| map.remove(&id).map(|entry| (id, entry)))
                .collect()
        };

        for (device_id, entry) in removed {
            entry.stop_and_join();
            (self.on_event)(RemoteManagerEvent::StateChanged { device_id });
        }

        for creds in saved {
            let device_id = creds.host.device_id;
            let existing = self
                .hosts
                .lock()
                .map_err(|_poison| CoreError::LockPoisoned)?
                .get(&device_id)
                .cloned();
            if let Some(entry) = existing {
                let needs_update = entry.state.lock().is_ok_and(|mut locked| {
                    let next_fp = CredentialFingerprint::from_credentials(&creds);
                    let changed =
                        locked.fingerprint != next_fp || locked.host.name != creds.host.name;
                    locked.fingerprint = next_fp;
                    changed
                });
                if needs_update {
                    entry.send_command(HostCommand::CredentialsChanged(creds));
                }
            } else {
                let entry = self
                    .spawn_host_entry(creds, None)
                    .map_err(|error| CoreError::Invalid(error.message))?;
                if let Ok(mut map) = self.hosts.lock() {
                    let _prev = map.insert(device_id, entry);
                }
            }
        }
        Ok(())
    }

    fn spawn_host_entry(
        self: &Arc<Self>,
        creds: RemoteHostCredentials,
        initial: Option<InitialConnection>,
    ) -> Result<Arc<HostEntry>, ApiError> {
        let device_id = creds.host.device_id;
        let fingerprint = CredentialFingerprint::from_credentials(&creds);
        let (initial_state, active, initial_gen) = match initial {
            Some(conn) => (
                RemoteConnectionState::Connected {
                    address: conn.address,
                },
                Some((conn.conn_gen, conn.client)),
                conn.conn_gen,
            ),
            None => (RemoteConnectionState::Connecting, None, 0),
        };
        let entry = Arc::new(HostEntry {
            device_id,
            state: Mutex::new(HostSharedState {
                host: creds.host.clone(),
                fingerprint,
                state: initial_state,
                active,
                cache: HostCache::default(),
                focused_stream: None,
                focus_seq: 0,
                commands: Vec::new(),
                disconnected_notice: None,
                stopping: false,
            }),
            live: Mutex::default(),
            focus_sync: Mutex::new(()),
            wake: Condvar::new(),
            cancel_dial: Arc::new(DialCancel::default()),
            next_conn_gen: AtomicU64::new(initial_gen),
            thread: Mutex::new(None),
        });

        let worker_inner = Arc::clone(self);
        let worker_entry = Arc::clone(&entry);
        let handle = thread::Builder::new()
            .name(format!("remote-host-sup-{device_id}"))
            .spawn(move || {
                run_host_supervisor(&worker_inner, &worker_entry, creds);
            })
            .map_err(|error| {
                ApiError::internal(format!("Could not start remote host supervisor: {error}"))
            })?;
        if let Ok(mut slot) = entry.thread.lock() {
            *slot = Some(handle);
        }
        Ok(entry)
    }
}

fn local_client_identity(core: &Core) -> Result<RemoteClientIdentity, CoreError> {
    let identity = core.device_identity()?;
    Ok(RemoteClientIdentity {
        device_id: identity.id,
        device_name: identity.name,
        app_version: core.app_version().to_owned(),
    })
}

fn cached_response_for(request: &Request, cache: &HostCache) -> Option<Response> {
    match request {
        Request::ListStreams => cache.streams.clone().map(Response::Streams),
        Request::ListPullRequests => cache.pull_requests.clone().map(Response::PullRequests),
        Request::Dispatch { .. }
        | Request::Settings
        | Request::DeviceIdentity
        | Request::RemoteAccessState
        | Request::UpdateStatus
        | Request::ListRepositories
        | Request::ListMergeMethods { .. }
        | Request::DraftPullRequest { .. }
        | Request::ListReviewers { .. }
        | Request::OracleStream
        | Request::OracleChats { .. }
        | Request::DingusPrompt
        | Request::DingusSkins
        | Request::GenerateDingusSkin { .. }
        | Request::ExportDingusSkin { .. }
        | Request::StreamCode { .. }
        | Request::StreamDetail { .. }
        | Request::StreamDetailCached { .. }
        | Request::StreamSessions { .. }
        | Request::ContextHistory { .. }
        | Request::ListTriggers
        | Request::TriggerDeliveries { .. }
        | Request::SharedNodes
        | Request::AttachedWorkflows
        | Request::ListWorkflows
        | Request::StreamWorkflowRuns { .. }
        | Request::Workflow { .. }
        | Request::ValidateWorkflow { .. }
        | Request::ActionLog { .. }
        | Request::Metrics { .. }
        | Request::InspectRepository { .. }
        | Request::ResolveSource { .. }
        | Request::InspectEnvironment { .. }
        | Request::StreamPreviews { .. }
        | Request::DetachTerminal { .. }
        | Request::WriteTerminal { .. }
        | Request::ResizeTerminal { .. }
        | Request::SessionImage { .. }
        | Request::PullRequestAvatar { .. }
        | Request::CommentImage { .. }
        | Request::AttachedImage { .. }
        | Request::SessionFilePath { .. }
        | Request::ContextImage { .. }
        | Request::SessionDetail { .. }
        | Request::DetachSession { .. }
        | Request::FocusStream { .. }
        | Request::ObservationTools
        | Request::ListModels { .. }
        | Request::PromptCommands { .. }
        | Request::SearchPromptFiles { .. }
        | Request::Diagnostics
        | Request::AgentTools
        | Request::SetupStatus
        | Request::RunningSetupTerminals
        | Request::Worktrees
        | Request::RunningTerminals => None,
    }
}

fn update_cache_from_response(entry: &HostEntry, response: &Response) {
    match response {
        Response::Streams(streams) => {
            if let Ok(mut locked) = entry.state.lock() {
                locked.cache.streams = Some(streams.clone());
            }
        }
        Response::PullRequests(prs) => {
            if let Ok(mut locked) = entry.state.lock() {
                locked.cache.pull_requests = Some(prs.clone());
            }
        }
        Response::ActionOutcome(_)
        | Response::Settings(_)
        | Response::DeviceIdentity(_)
        | Response::RemoteAccessState(_)
        | Response::UpdateStatus(_)
        | Response::Repositories(_)
        | Response::MergeMethods(_)
        | Response::PullRequestDraft(_)
        | Response::Reviewers(_)
        | Response::OracleStream(_)
        | Response::OracleChats(_)
        | Response::DingusPrompt(_)
        | Response::DingusSkins(_)
        | Response::DingusSkinDraft(_)
        | Response::DingusSkinFile(_)
        | Response::StreamCode(_)
        | Response::StreamDetail(_)
        | Response::StreamSessions(_)
        | Response::ContextHistory(_)
        | Response::Triggers(_)
        | Response::TriggerDeliveries(_)
        | Response::SharedNodes(_)
        | Response::AttachedWorkflows(_)
        | Response::Workflows(_)
        | Response::StreamWorkflowRuns(_)
        | Response::Workflow(_)
        | Response::WorkflowProblems(_)
        | Response::ActionLog(_)
        | Response::Metrics(_)
        | Response::RepositoryInspection(_)
        | Response::SourceResolution(_)
        | Response::EnvironmentInspection(_)
        | Response::StreamPreviews(_)
        | Response::SessionImage(_)
        | Response::PullRequestAvatar(_)
        | Response::CommentImage(_)
        | Response::AttachedImage(_)
        | Response::SessionFilePath(_)
        | Response::ContextImage(_)
        | Response::SessionDetail(_)
        | Response::ObservationTools(_)
        | Response::Models(_)
        | Response::PromptCommands(_)
        | Response::PromptFiles(_)
        | Response::Diagnostics(_)
        | Response::AgentTools(_)
        | Response::SetupStatus(_)
        | Response::RunningSetupTerminals(_)
        | Response::Worktrees(_)
        | Response::RunningTerminals(_)
        | Response::Unit => {}
    }
}

fn unavailable_api_error(host_name: &str, state: &RemoteConnectionState) -> ApiError {
    match state {
        RemoteConnectionState::Offline { reason } => ApiError {
            kind: ApiErrorKind::Tool,
            message: format!("{host_name} is offline."),
            detail: (!reason.is_empty()).then(|| reason.clone()),
            existing_stream_id: None,
            existing_repository_id: None,
        },
        RemoteConnectionState::Reconnecting { reason } => ApiError {
            kind: ApiErrorKind::Tool,
            message: format!("{host_name} is reconnecting."),
            detail: (!reason.is_empty()).then(|| reason.clone()),
            existing_stream_id: None,
            existing_repository_id: None,
        },
        RemoteConnectionState::Connecting => ApiError {
            kind: ApiErrorKind::Tool,
            message: format!("Connecting to {host_name}…"),
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        },
        RemoteConnectionState::Disconnected => ApiError {
            kind: ApiErrorKind::Tool,
            message: format!("{host_name} is disconnected."),
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        },
        RemoteConnectionState::Error { message, .. } => ApiError {
            kind: ApiErrorKind::Invalid,
            message: message.clone(),
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        },
        RemoteConnectionState::Connected { .. } => ApiError {
            kind: ApiErrorKind::Tool,
            message: format!("{host_name} is unavailable."),
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        },
    }
}

fn handle_client_notice(
    inner: &Arc<ManagerInner>,
    entry: &Arc<HostEntry>,
    conn_gen: u64,
    notice: RemoteClientNotice,
) {
    match notice {
        RemoteClientNotice::StateChanged => {
            let is_current = entry.state.lock().is_ok_and(|locked| {
                locked
                    .active
                    .as_ref()
                    .is_some_and(|(generation, _)| *generation == conn_gen)
            });
            if is_current {
                (inner.on_event)(RemoteManagerEvent::StateChanged {
                    device_id: entry.device_id,
                });
            }
        }
        RemoteClientNotice::StreamGitChanged { stream_id } => {
            let is_current = entry.state.lock().is_ok_and(|locked| {
                locked
                    .active
                    .as_ref()
                    .is_some_and(|(generation, _)| *generation == conn_gen)
            });
            if is_current {
                (inner.on_event)(RemoteManagerEvent::StreamGitChanged {
                    device_id: entry.device_id,
                    stream_id,
                });
            }
        }
        RemoteClientNotice::Disconnected(reason) => {
            if let Ok(mut locked) = entry.state.lock()
                && locked
                    .active
                    .as_ref()
                    .is_some_and(|(generation, _)| *generation == conn_gen)
            {
                locked.disconnected_notice = Some((conn_gen, reason));
                entry.wake.notify_all();
            }
        }
    }
}

enum DialOutcome {
    Connected {
        client: Arc<RemoteClient>,
        address: String,
        observed_name: String,
        conn_gen: u64,
    },
    Terminal {
        code: RemoteConnectionErrorCode,
        message: String,
    },
    Transient {
        reason: String,
    },
}

fn classify_hello_error(code: HelloErrorCode) -> RemoteConnectionErrorCode {
    match code {
        HelloErrorCode::VersionMismatch => RemoteConnectionErrorCode::VersionMismatch,
        HelloErrorCode::ProtocolMismatch => RemoteConnectionErrorCode::ProtocolMismatch,
        HelloErrorCode::AuthFailed | HelloErrorCode::PairingFailed => {
            RemoteConnectionErrorCode::AuthFailed
        }
        HelloErrorCode::ProtocolError => RemoteConnectionErrorCode::ProtocolError,
    }
}

fn dial_saved_host(
    inner: &Arc<ManagerInner>,
    entry: &Arc<HostEntry>,
    creds: &RemoteHostCredentials,
) -> DialOutcome {
    let address = match resolve_host_dial_address(
        &inner.core,
        creds.host.address.as_deref(),
        creds.host.tailscale_node_id.as_deref(),
        inner.options.default_tailscale_port,
    ) {
        Ok(addr) => addr,
        Err(error) => {
            return DialOutcome::Transient {
                reason: error.to_string(),
            };
        }
    };

    let identity = match local_client_identity(&inner.core) {
        Ok(id) => id,
        Err(error) => {
            return DialOutcome::Transient {
                reason: error.to_string(),
            };
        }
    };

    let conn_gen = entry.next_conn_gen.fetch_add(1, Ordering::Relaxed) + 1;
    let notice_inner = Arc::clone(inner);
    let notice_entry = Arc::clone(entry);
    let on_notice = Arc::new(move |notice: RemoteClientNotice| {
        handle_client_notice(&notice_inner, &notice_entry, conn_gen, notice);
    });

    match RemoteClient::connect_with_token_cancel(
        &address,
        &identity,
        Some(creds.host.device_id),
        &creds.token,
        inner.options.client,
        on_notice,
        &entry.cancel_dial,
    ) {
        Ok((client, host_identity, connected_address)) => DialOutcome::Connected {
            client: Arc::new(client),
            address: connected_address,
            observed_name: host_identity.name,
            conn_gen,
        },
        Err(RemoteClientError::HelloRejected { code, message, .. }) => DialOutcome::Terminal {
            code: classify_hello_error(code),
            message,
        },
        Err(RemoteClientError::UnexpectedHostIdentity { expected, actual }) => {
            DialOutcome::Terminal {
                code: RemoteConnectionErrorCode::HostIdentityMismatch,
                message: format!(
                    "Connected to unexpected device {actual} instead of expected host {expected}."
                ),
            }
        }
        Err(RemoteClientError::SelfConnection) => DialOutcome::Terminal {
            code: RemoteConnectionErrorCode::HostIdentityMismatch,
            message: "A device cannot connect to itself.".to_owned(),
        },
        Err(error @ RemoteClientError::DisallowedAddress { .. }) => DialOutcome::Terminal {
            code: RemoteConnectionErrorCode::ProtocolError,
            message: error.to_string(),
        },
        Err(RemoteClientError::Protocol(reason) | RemoteClientError::Transport(reason)) => {
            DialOutcome::Transient { reason }
        }
    }
}

fn set_host_state(
    inner: &ManagerInner,
    entry: &HostEntry,
    new_state: RemoteConnectionState,
    emit_state_changed: bool,
) {
    let changed = entry.state.lock().is_ok_and(|mut locked| {
        if locked.state == new_state {
            false
        } else {
            locked.state = new_state.clone();
            true
        }
    });
    if changed {
        (inner.on_event)(RemoteManagerEvent::ConnectionStatusChanged {
            device_id: entry.device_id,
            state: new_state,
        });
        if emit_state_changed {
            (inner.on_event)(RemoteManagerEvent::StateChanged {
                device_id: entry.device_id,
            });
        }
    }
}

fn reapply_focus_if_needed(entry: &Arc<HostEntry>, client: &Arc<RemoteClient>, conn_gen: u64) {
    let snapshot = entry.state.lock().ok().and_then(|locked| {
        locked
            .focused_stream
            .map(|stream_id| (locked.focus_seq, stream_id))
    });
    if let Some((expected_seq, stream_id)) = snapshot {
        let entry = Arc::clone(entry);
        let client = Arc::clone(client);
        let _spawned = thread::Builder::new()
            .name(format!("remote-refocus-{}", entry.device_id))
            .spawn(move || {
                let Ok(_focus_guard) = entry.focus_sync.lock() else {
                    return;
                };
                let still_current = entry.state.lock().is_ok_and(|locked| {
                    locked.focus_seq == expected_seq
                        && locked.focused_stream == Some(stream_id)
                        && locked
                            .active
                            .as_ref()
                            .is_some_and(|(generation, _)| *generation == conn_gen)
                });
                if !still_current {
                    return;
                }
                let _ignored = client.request(Request::FocusStream {
                    stream_id: Some(stream_id),
                });
            });
    }
}

/// Attaches a live view on one connection. Views that have already attached on
/// an earlier connection resume politely rather than taking over. Returns
/// whether the view is still live; a view whose connection drops meanwhile is.
fn attach_live_view(
    entry: &Arc<HostEntry>,
    token: u64,
    client: &RemoteClient,
    conn_gen: u64,
) -> Result<bool, ApiError> {
    let (target, shown) = {
        let mut live = entry
            .live
            .lock()
            .map_err(|_poison| ApiError::from(CoreError::LockPoisoned))?;
        let Some(view) = live.by_token.get_mut(&token) else {
            return Ok(false);
        };
        if !view.claim(conn_gen) {
            return Ok(true);
        }
        (view.target.clone(), Arc::clone(&view.shown))
    };
    let attached = match target {
        LiveTarget::Session(session_id, sink) => {
            let view = Arc::downgrade(entry);
            let sink: SessionSink = Arc::new(move |event| {
                let result = sink(event);
                if result.is_err()
                    && let Some(entry) = view.upgrade()
                {
                    let _elsewhere = entry.end_live(token, conn_gen);
                }
                result
            });
            client.attach_session(session_id, sink).map(Some)
        }
        LiveTarget::Terminal(terminal_id, sink) => {
            let resume = shown.load(Ordering::Acquire);
            let sink = terminal_view_sink(entry, token, conn_gen, shown, sink);
            client.attach_terminal(terminal_id, resume, sink)
        }
    };
    match attached {
        Ok(Some(channel)) => {
            let live = entry.live.lock().is_ok_and(|mut live| {
                let Some(view) = live.by_token.get_mut(&token) else {
                    return false;
                };
                if view.conn_gen == Some(conn_gen) {
                    view.channel = Some(channel);
                }
                true
            });
            if !live {
                client.detach_channel(channel);
            }
            Ok(live)
        }
        Ok(None) => Ok(entry.end_live(token, conn_gen)),
        Err(_lost) if client.is_closed() => Ok(true),
        Err(error) => {
            if entry.end_live(token, conn_gen) {
                Ok(true)
            } else {
                Err(error)
            }
        }
    }
}

/// Passes a terminal's events on connection `conn_gen` to its viewer.
fn terminal_view_sink(
    entry: &Arc<HostEntry>,
    token: u64,
    conn_gen: u64,
    shown: Arc<AtomicBool>,
    sink: TerminalSink,
) -> TerminalSink {
    let view = Arc::downgrade(entry);
    let starts_over = AtomicBool::new(shown.load(Ordering::Acquire));
    Arc::new(move |event| {
        if event.ends_view() {
            if view
                .upgrade()
                .is_some_and(|entry| entry.end_live(token, conn_gen))
            {
                return;
            }
        } else {
            shown.store(true, Ordering::Release);
            if starts_over.swap(false, Ordering::Relaxed) {
                // The scrollback that follows replaces what the viewer has.
                sink(TerminalEvent::output(TERMINAL_RESET));
            }
        }
        sink(event);
    })
}

/// Attaches the host's live views again on a new connection.
fn reattach_live_views(entry: &Arc<HostEntry>, client: &Arc<RemoteClient>, conn_gen: u64) {
    let tokens: Vec<u64> = entry
        .live
        .lock()
        .map_or_default(|live| live.by_token.keys().copied().collect());
    if tokens.is_empty() {
        return;
    }
    let worker_entry = Arc::clone(entry);
    let client = Arc::clone(client);
    let spawned = thread::Builder::new()
        .name(format!("remote-reattach-{}", entry.device_id))
        .spawn(move || {
            for token in tokens {
                if let Err(error) = attach_live_view(&worker_entry, token, &client, conn_gen) {
                    tracing::warn!(?error, "could not reattach a remote live view");
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not reattach remote live views");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SupervisorMode {
    ConnectNow,
    Connected,
    GraceReconnect {
        deadline: Instant,
        next_attempt: Instant,
    },
    OfflineBackoff {
        next_attempt: Instant,
        backoff: Duration,
    },
    /// The person disconnected this host; only an explicit connect resumes it.
    Disconnected,
    /// Stopped on an error that retrying can't fix; corrected details resume it.
    Failed,
}

fn is_stopping(inner: &ManagerInner, entry: &HostEntry) -> bool {
    inner.stopping.load(Ordering::Acquire)
        || inner.core.is_stopping()
        || entry.state.lock().is_ok_and(|locked| locked.stopping)
}

#[expect(
    clippy::too_many_lines,
    reason = "single state machine loop governing connect, grace period, backoff, and command handling"
)]
fn run_host_supervisor(
    inner: &Arc<ManagerInner>,
    entry: &Arc<HostEntry>,
    mut creds: RemoteHostCredentials,
) {
    let mut mode = if entry
        .state
        .lock()
        .is_ok_and(|locked| locked.active.is_some())
    {
        SupervisorMode::Connected
    } else {
        SupervisorMode::ConnectNow
    };
    let mut applied = CredentialFingerprint::from_credentials(&creds);
    let mut pending_connect_replies: Vec<
        mpsc::Sender<Result<RemoteHostConnectionStatus, ApiError>>,
    > = Vec::new();

    loop {
        if is_stopping(inner, entry) {
            break;
        }

        // Drain commands and disconnect notices first.
        let (commands, disconnect_notice) = {
            let Ok(mut locked) = entry.state.lock() else {
                break;
            };
            let cmds: Vec<HostCommand> = std::mem::take(&mut locked.commands);
            let notice = locked.disconnected_notice.take();
            (cmds, notice)
        };

        let mut should_stop = false;
        for command in commands {
            match command {
                HostCommand::Stop => {
                    should_stop = true;
                }
                HostCommand::DisconnectNow { reply } => {
                    if let Ok(mut locked) = entry.state.lock()
                        && let Some((_, client)) = locked.active.take()
                    {
                        drop(locked);
                        client.close();
                    }
                    mode = SupervisorMode::Disconnected;
                    set_host_state(inner, entry, RemoteConnectionState::Disconnected, true);
                    for waiter in pending_connect_replies.drain(..) {
                        let _sent = waiter.send(Err(ApiError {
                            kind: ApiErrorKind::Tool,
                            message: format!("{} was disconnected.", creds.host.name),
                            detail: None,
                            existing_stream_id: None,
                            existing_repository_id: None,
                        }));
                    }
                    if let Ok(status) = entry.status() {
                        let _sent = reply.send(status);
                    }
                }
                HostCommand::ConnectNow { reply } => {
                    let already_connected = entry.state.lock().is_ok_and(|locked| {
                        locked.active.as_ref().is_some_and(|(_, c)| !c.is_closed())
                            && matches!(locked.state, RemoteConnectionState::Connected { .. })
                    });
                    if already_connected {
                        if let Ok(status) = entry.status() {
                            let _sent = reply.send(Ok(status));
                        }
                    } else {
                        pending_connect_replies.push(reply);
                        mode = SupervisorMode::ConnectNow;
                        set_host_state(inner, entry, RemoteConnectionState::Connecting, false);
                    }
                }
                HostCommand::InstallPaired {
                    conn_gen,
                    creds: new_creds,
                    client,
                    address,
                    reply,
                } => {
                    applied = CredentialFingerprint::from_credentials(&new_creds);
                    let old_client = if let Ok(mut locked) = entry.state.lock() {
                        locked.host = new_creds.host.clone();
                        let prev = locked.active.replace((conn_gen, Arc::clone(&client)));
                        locked.disconnected_notice =
                            client.close_reason().map(|reason| (conn_gen, reason));
                        prev.map(|(_, old)| old)
                    } else {
                        None
                    };
                    if let Some(old) = old_client {
                        old.close();
                    }
                    creds = new_creds;
                    mode = SupervisorMode::Connected;
                    set_host_state(
                        inner,
                        entry,
                        RemoteConnectionState::Connected { address },
                        true,
                    );
                    reapply_focus_if_needed(entry, &client, conn_gen);
                    reattach_live_views(entry, &client, conn_gen);
                    if let Ok(status) = entry.status() {
                        for waiter in pending_connect_replies.drain(..) {
                            let _sent = waiter.send(Ok(status.clone()));
                        }
                        let _sent = reply.send(status);
                    }
                }
                HostCommand::CredentialsChanged(new_creds) => {
                    let next_fp = CredentialFingerprint::from_credentials(&new_creds);
                    let target_changed = applied != next_fp;
                    applied = next_fp;
                    if let Ok(mut locked) = entry.state.lock() {
                        locked.host = new_creds.host.clone();
                    }
                    creds = new_creds;
                    if target_changed {
                        let old_client = entry
                            .state
                            .lock()
                            .ok()
                            .and_then(|mut locked| locked.active.take())
                            .map(|(_, c)| c);
                        if let Some(old) = old_client {
                            old.close();
                        }
                        if mode != SupervisorMode::Disconnected {
                            mode = SupervisorMode::ConnectNow;
                            set_host_state(inner, entry, RemoteConnectionState::Connecting, false);
                        }
                    }
                }
            }
        }
        if should_stop || is_stopping(inner, entry) {
            break;
        }

        if let Some((notice_gen, disconnect)) = disconnect_notice {
            let removed_current = entry.state.lock().is_ok_and(|mut locked| {
                if locked
                    .active
                    .as_ref()
                    .is_some_and(|(generation, _)| *generation == notice_gen)
                {
                    let _removed = locked.active.take();
                    true
                } else {
                    false
                }
            });
            if removed_current && mode == SupervisorMode::Connected {
                match disconnect {
                    RemoteDisconnect::Server {
                        code: DisconnectCode::Revoked,
                        message,
                    } => {
                        mode = SupervisorMode::Failed;
                        set_host_state(
                            inner,
                            entry,
                            RemoteConnectionState::Error {
                                code: RemoteConnectionErrorCode::Revoked,
                                message,
                            },
                            true,
                        );
                    }
                    RemoteDisconnect::Server {
                        code: DisconnectCode::HostDisabled,
                        message,
                    } => {
                        mode = SupervisorMode::Failed;
                        set_host_state(
                            inner,
                            entry,
                            RemoteConnectionState::Error {
                                code: RemoteConnectionErrorCode::HostDisabled,
                                message,
                            },
                            true,
                        );
                    }
                    RemoteDisconnect::LocalClose => {}
                    RemoteDisconnect::Server {
                        code:
                            DisconnectCode::HostShuttingDown
                            | DisconnectCode::SlowClient
                            | DisconnectCode::ProtocolError,
                        message,
                    } => {
                        let now = Instant::now();
                        let deadline = now + inner.options.reconnect_grace_period;
                        mode = SupervisorMode::GraceReconnect {
                            deadline,
                            next_attempt: now,
                        };
                        set_host_state(
                            inner,
                            entry,
                            RemoteConnectionState::Reconnecting { reason: message },
                            false,
                        );
                    }
                    RemoteDisconnect::Transport { reason } => {
                        let now = Instant::now();
                        let deadline = now + inner.options.reconnect_grace_period;
                        mode = SupervisorMode::GraceReconnect {
                            deadline,
                            next_attempt: now,
                        };
                        set_host_state(
                            inner,
                            entry,
                            RemoteConnectionState::Reconnecting { reason },
                            false,
                        );
                    }
                }
            }
        }

        let now = Instant::now();
        let should_dial = match mode {
            SupervisorMode::ConnectNow => true,
            SupervisorMode::GraceReconnect {
                deadline,
                next_attempt,
            } => {
                if now >= deadline {
                    let reason = entry
                        .state
                        .lock()
                        .ok()
                        .and_then(|locked| match &locked.state {
                            RemoteConnectionState::Reconnecting { reason } => Some(reason.clone()),
                            RemoteConnectionState::Disconnected
                            | RemoteConnectionState::Connecting
                            | RemoteConnectionState::Connected { .. }
                            | RemoteConnectionState::Offline { .. }
                            | RemoteConnectionState::Error { .. } => None,
                        })
                        .unwrap_or_else(|| "Connection lost.".to_owned());
                    mode = SupervisorMode::OfflineBackoff {
                        next_attempt: now + inner.options.initial_retry_delay,
                        backoff: inner.options.initial_retry_delay,
                    };
                    set_host_state(
                        inner,
                        entry,
                        RemoteConnectionState::Offline { reason },
                        true,
                    );
                    false
                } else {
                    now >= next_attempt
                }
            }
            SupervisorMode::OfflineBackoff { next_attempt, .. } => now >= next_attempt,
            SupervisorMode::Connected | SupervisorMode::Disconnected | SupervisorMode::Failed => {
                false
            }
        };

        if should_dial {
            match dial_saved_host(inner, entry, &creds) {
                DialOutcome::Connected {
                    client,
                    address,
                    observed_name,
                    conn_gen,
                } => {
                    if let Ok(Some(updated)) = inner
                        .core
                        .record_remote_host_connected(creds.host.device_id, Some(&observed_name))
                    {
                        creds.host = updated;
                    } else if creds.host.name != observed_name {
                        creds.host.name = observed_name;
                    }
                    if let Ok(mut locked) = entry.state.lock() {
                        locked.host = creds.host.clone();
                        let _prev = locked.active.replace((conn_gen, Arc::clone(&client)));
                        locked.disconnected_notice =
                            client.close_reason().map(|reason| (conn_gen, reason));
                    }
                    mode = SupervisorMode::Connected;
                    set_host_state(
                        inner,
                        entry,
                        RemoteConnectionState::Connected { address },
                        true,
                    );
                    reapply_focus_if_needed(entry, &client, conn_gen);
                    reattach_live_views(entry, &client, conn_gen);
                    if let Ok(status) = entry.status() {
                        for waiter in pending_connect_replies.drain(..) {
                            let _sent = waiter.send(Ok(status.clone()));
                        }
                    }
                    continue;
                }
                DialOutcome::Terminal { code, message } => {
                    let error = ApiError {
                        kind: ApiErrorKind::Invalid,
                        message: message.clone(),
                        detail: None,
                        existing_stream_id: None,
                        existing_repository_id: None,
                    };
                    mode = SupervisorMode::Failed;
                    set_host_state(
                        inner,
                        entry,
                        RemoteConnectionState::Error { code, message },
                        true,
                    );
                    for waiter in pending_connect_replies.drain(..) {
                        let _sent = waiter.send(Err(error.clone()));
                    }
                    continue;
                }
                DialOutcome::Transient { reason } => {
                    let after_dial = Instant::now();
                    match mode {
                        SupervisorMode::GraceReconnect { deadline, .. } => {
                            if after_dial >= deadline {
                                mode = SupervisorMode::OfflineBackoff {
                                    next_attempt: after_dial + inner.options.initial_retry_delay,
                                    backoff: inner.options.initial_retry_delay,
                                };
                                set_host_state(
                                    inner,
                                    entry,
                                    RemoteConnectionState::Offline {
                                        reason: reason.clone(),
                                    },
                                    true,
                                );
                            } else {
                                let next_attempt =
                                    (after_dial + inner.options.grace_retry_interval).min(deadline);
                                mode = SupervisorMode::GraceReconnect {
                                    deadline,
                                    next_attempt,
                                };
                                set_host_state(
                                    inner,
                                    entry,
                                    RemoteConnectionState::Reconnecting {
                                        reason: reason.clone(),
                                    },
                                    false,
                                );
                            }
                        }
                        SupervisorMode::OfflineBackoff { backoff, .. } => {
                            let next_backoff =
                                (backoff.saturating_mul(2)).min(inner.options.max_retry_delay);
                            mode = SupervisorMode::OfflineBackoff {
                                next_attempt: after_dial + next_backoff,
                                backoff: next_backoff,
                            };
                            set_host_state(
                                inner,
                                entry,
                                RemoteConnectionState::Offline {
                                    reason: reason.clone(),
                                },
                                false,
                            );
                        }
                        SupervisorMode::ConnectNow
                        | SupervisorMode::Connected
                        | SupervisorMode::Disconnected
                        | SupervisorMode::Failed => {
                            mode = SupervisorMode::OfflineBackoff {
                                next_attempt: after_dial + inner.options.initial_retry_delay,
                                backoff: inner.options.initial_retry_delay,
                            };
                            set_host_state(
                                inner,
                                entry,
                                RemoteConnectionState::Offline {
                                    reason: reason.clone(),
                                },
                                true,
                            );
                            let error = ApiError {
                                kind: ApiErrorKind::Tool,
                                message: format!("{} is offline.", creds.host.name),
                                detail: Some(reason),
                                existing_stream_id: None,
                                existing_repository_id: None,
                            };
                            for waiter in pending_connect_replies.drain(..) {
                                let _sent = waiter.send(Err(error.clone()));
                            }
                        }
                    }
                    continue;
                }
            }
        }

        // Wait on Condvar until a command/notice arrives or the next scheduled deadline.
        let wait_until = match mode {
            SupervisorMode::GraceReconnect {
                deadline,
                next_attempt,
            } => Some(next_attempt.min(deadline)),
            SupervisorMode::OfflineBackoff { next_attempt, .. } => Some(next_attempt),
            SupervisorMode::Connected | SupervisorMode::Disconnected | SupervisorMode::Failed => {
                None
            }
            SupervisorMode::ConnectNow => continue,
        };
        let Ok(locked) = entry.state.lock() else {
            break;
        };
        if !locked.commands.is_empty()
            || locked.disconnected_notice.is_some()
            || locked.stopping
            || inner.stopping.load(Ordering::Acquire)
        {
            continue;
        }
        if let Some(target_instant) = wait_until {
            let Some(wait) = target_instant.checked_duration_since(Instant::now()) else {
                continue;
            };
            let _wait = entry.wake.wait_timeout(locked, wait);
        } else {
            let _wait = entry.wake.wait(locked);
        }
    }

    // Cleanup on exit.
    let (active, queued) = entry
        .state
        .lock()
        .ok()
        .map_or((None, Vec::new()), |mut locked| {
            locked.stopping = true;
            let active = locked.active.take().map(|(_, c)| c);
            let queued = std::mem::take(&mut locked.commands);
            (active, queued)
        });
    settle_stopped_commands(queued);
    if let Some(client) = active {
        client.close();
    }
    for waiter in pending_connect_replies.drain(..) {
        let _sent = waiter.send(Err(shutdown_api_error()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_connection_types_serialize_camel_case_with_snake_case_tags() {
        let connected = RemoteConnectionState::Connected {
            address: "100.64.0.1:47323".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&connected).unwrap(),
            serde_json::json!({
                "state": "connected",
                "address": "100.64.0.1:47323"
            })
        );

        let err = RemoteConnectionState::Error {
            code: RemoteConnectionErrorCode::VersionMismatch,
            message: "Versions don't match".to_owned(),
        };
        assert_eq!(
            serde_json::to_value(&err).unwrap(),
            serde_json::json!({
                "state": "error",
                "code": "version_mismatch",
                "message": "Versions don't match"
            })
        );

        let peer = RemotePairTarget::TailscalePeer {
            node_id: "node-123".to_owned(),
            port: Some(47323),
        };
        assert_eq!(
            serde_json::to_value(&peer).unwrap(),
            serde_json::json!({
                "kind": "tailscale_peer",
                "nodeId": "node-123",
                "port": 47323
            })
        );
    }

    fn dummy_host_credentials() -> RemoteHostCredentials {
        let now = Timestamp::from_millis(10_000);
        RemoteHostCredentials {
            host: RemoteHost {
                device_id: DeviceId::generate(),
                name: "Studio".to_owned(),
                address: Some("127.0.0.1:47323".to_owned()),
                tailscale_node_id: None,
                paired_at: now,
                last_connected_at: None,
                updated_at: now,
            },
            token: "token-value-long-enough-1234".to_owned(),
        }
    }

    fn test_entry(creds: &RemoteHostCredentials) -> HostEntry {
        HostEntry {
            device_id: creds.host.device_id,
            state: Mutex::new(HostSharedState {
                host: creds.host.clone(),
                fingerprint: CredentialFingerprint::from_credentials(creds),
                state: RemoteConnectionState::Connecting,
                active: None,
                cache: HostCache::default(),
                focused_stream: None,
                focus_seq: 0,
                commands: Vec::new(),
                disconnected_notice: None,
                stopping: false,
            }),
            live: Mutex::default(),
            focus_sync: Mutex::new(()),
            wake: Condvar::new(),
            cancel_dial: Arc::new(DialCancel::default()),
            next_conn_gen: AtomicU64::new(0),
            thread: Mutex::new(None),
        }
    }

    #[test]
    fn send_command_settles_queued_and_post_stop_replies() {
        let creds = dummy_host_credentials();
        let entry = test_entry(&creds);

        let (connect_tx, connect_rx) = mpsc::channel();
        let (disconnect_tx, disconnect_rx) = mpsc::channel();
        entry.send_command(HostCommand::ConnectNow { reply: connect_tx });
        entry.send_command(HostCommand::DisconnectNow {
            reply: disconnect_tx,
        });

        // Stop settles every already-queued command immediately.
        entry.send_command(HostCommand::Stop);
        assert!(connect_rx.try_recv().unwrap().is_err());
        assert!(matches!(
            disconnect_rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));

        // Commands sent after Stop are rejected and settled immediately without queueing.
        let (late_connect_tx, late_connect_rx) = mpsc::channel();
        let (late_disconnect_tx, late_disconnect_rx) = mpsc::channel();
        entry.send_command(HostCommand::ConnectNow {
            reply: late_connect_tx,
        });
        entry.send_command(HostCommand::DisconnectNow {
            reply: late_disconnect_tx,
        });
        assert!(late_connect_rx.try_recv().unwrap().is_err());
        assert!(matches!(
            late_disconnect_rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn a_superseded_connection_cannot_claim_a_live_view() {
        let mut view = LiveView {
            target: LiveTarget::Terminal(TerminalId::generate(), Arc::new(|_event| {})),
            conn_gen: None,
            channel: None,
            shown: Arc::default(),
        };
        assert!(view.claim(1));
        assert!(view.claim(2));
        view.channel = Some(7);

        // A reattach worker from the first connection runs late.
        assert!(!view.claim(1));
        assert!(!view.claim(2));
        assert_eq!((view.conn_gen, view.channel), (Some(2), Some(7)));
    }

    /// An entry with a live terminal view, attached on connection 2 as token 1,
    /// and what the viewer has received.
    fn entry_with_terminal_view() -> (Arc<HostEntry>, TerminalSink, Arc<Mutex<Vec<TerminalEvent>>>)
    {
        let entry = Arc::new(test_entry(&dummy_host_credentials()));
        let received = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::clone(&received);
        let sink: TerminalSink = Arc::new(move |event| events.lock().unwrap().push(event));
        let view = LiveView {
            target: LiveTarget::Terminal(TerminalId::generate(), Arc::clone(&sink)),
            conn_gen: Some(2),
            channel: Some(7),
            shown: Arc::default(),
        };
        let _previous = entry.live.lock().unwrap().by_token.insert(1, view);
        (entry, sink, received)
    }

    #[test]
    fn an_attach_on_an_older_connection_cannot_end_the_newer_view() {
        let (entry, sink, received) = entry_with_terminal_view();
        let is_live = || entry.live.lock().unwrap().by_token.contains_key(&1);
        let exited = TerminalEvent::Exited { code: Some(0) };

        assert!(entry.end_live(1, 1));
        let older = terminal_view_sink(&entry, 1, 1, Arc::default(), Arc::clone(&sink));
        older(exited.clone());
        assert!(is_live());
        assert!(received.lock().unwrap().is_empty());

        let current = terminal_view_sink(&entry, 1, 2, Arc::default(), sink);
        current(exited.clone());
        assert!(!is_live());
        assert_eq!(*received.lock().unwrap(), vec![exited]);
        assert!(!entry.end_live(1, 2));
    }

    #[test]
    fn a_terminal_shown_before_its_attach_reply_starts_over_on_the_next_connection() {
        let (entry, sink, received) = entry_with_terminal_view();
        let shown: Arc<AtomicBool> = Arc::default();
        let output = TerminalEvent::output(b"scrollback");

        // The connection drops after this, so no reply ever comes.
        terminal_view_sink(&entry, 1, 2, Arc::clone(&shown), Arc::clone(&sink))(output.clone());
        assert!(shown.load(Ordering::Acquire));

        terminal_view_sink(&entry, 1, 3, shown, sink)(output.clone());
        assert_eq!(
            *received.lock().unwrap(),
            vec![
                output.clone(),
                TerminalEvent::output(TERMINAL_RESET),
                output
            ]
        );
    }

    #[test]
    fn startup_guard_stops_created_supervisors_and_releases_core_on_drop() {
        let dir = tempfile::tempdir().unwrap();
        let tools = crate::tools::env::ToolPaths::from_path_env(
            "/usr/bin:/bin",
            crate::tools::env::PathSource::Fallback,
            None,
        );
        let mut deps = crate::CoreDeps::system(tools, dir.path().to_path_buf());
        deps.default_device_name = Some("Laptop".to_owned());
        let core = Arc::new(Core::open_in_memory(deps).unwrap());
        let unused = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let closed_addr = unused.local_addr().unwrap();
        drop(unused);
        let _saved = core
            .dispatch(
                Actor::Human,
                Action::SaveRemoteHost {
                    device_id: DeviceId::generate(),
                    name: "Studio".to_owned(),
                    address: Some(closed_addr.to_string()),
                    tailscale_node_id: None,
                    token: Some("token-value-long-enough-1234".to_owned()),
                },
            )
            .unwrap();

        {
            let inner = Arc::new(ManagerInner {
                core: Arc::clone(&core),
                options: RemoteManagerOptions::default(),
                on_event: Arc::new(|_| {}),
                hosts: Mutex::new(HashMap::new()),
                reconcile_lock: Mutex::new(()),
                stopping: Arc::new(AtomicBool::new(false)),
                cancel_pair: Arc::new(DialCancel::default()),
            });
            let _guard = StartupGuard(Some(Arc::clone(&inner)));
            inner.reconcile_saved_hosts().unwrap();
            assert_eq!(inner.hosts.lock().unwrap().len(), 1);
            // Simulate a startup error after reconciliation: `_guard` drops without `disarm()`.
        }

        // All supervisor threads must have stopped and dropped their `Arc<Core>` handles.
        assert_eq!(Arc::strong_count(&core), 1);
        core.shutdown();
    }
}
