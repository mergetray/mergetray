//! Local CLI management and dedicated admin Unix socket for headless remote
//! access (`mergetray-headless --data-dir DIR remote …`).
//!
//! Uses a dedicated `0600` Unix socket (`<db>.admin.sock`) owned exclusively by
//! `mergetray-headless` and never exposed to agent sessions via
//! `MERGETRAY_CONTROL_SOCKET`, preserving `control.sock`'s agent permission
//! boundary.

use std::fmt::Write as _;
use std::fs::TryLockError;
use std::io::{self, ErrorKind, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};
use rustix::event::{PollFd, PollFlags, poll};
use serde::{Deserialize, Serialize};

use crate::actions::{Action, ActionOutcome, Actor};
use crate::device::DeviceIdentity;
use crate::error::CoreError;
use crate::ids::DeviceId;
use crate::local_socket::{
    BoundUnixListener, ConnectionLimiter, SocketGuard, reject_busy, verify_same_user,
};
use crate::remote_access::{
    DEFAULT_REMOTE_ACCESS_PORT, PairedDevice, RemoteAccessConfig, RemoteAccessState,
    RemoteHostStatus, TailscaleDiscovery, list_active_paired_devices, load_remote_access_state,
    tailscale_discovery_for_tools,
};
use crate::time::{Clock, SystemClock, Timestamp};
use crate::tools::env::ToolPaths;
use crate::{Core, CoreDeps};

const MAX_ADMIN_REQUEST_BYTES: usize = 16 * 1024;
const MAX_CONCURRENT_CONNECTIONS: usize = 16;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
/// Wait for [`crate::remote::RemoteHostManager`] to finish binding or failing
/// after `enable`/`disable` (`tailscale ip` has a 10 s command timeout).
const RECONCILE_TIMEOUT: Duration = Duration::from_secs(12);
/// How long to retry `admin.sock` when `.mergetray-engine.lock` is already held
/// by a starting engine before reporting that the directory is busy/starting.
const STARTUP_WAIT: Duration = Duration::from_secs(2);
const STARTUP_RETRY: Duration = Duration::from_millis(50);
const BUSY_REPLY: &[u8] =
    br#"{"status":"error","message":"MergeTray is busy handling other admin requests. Try again."}"#;

/// Help text for `mergetray-headless --data-dir DIR remote …`.
pub const REMOTE_USAGE: &str = "Usage:
  mergetray-headless --data-dir DIR remote status
  mergetray-headless --data-dir DIR remote enable [--port <port>]
  mergetray-headless --data-dir DIR remote disable
  mergetray-headless --data-dir DIR remote pair [--cancel]
  mergetray-headless --data-dir DIR remote devices
  mergetray-headless --data-dir DIR remote revoke <device-id>";

/// Path of the headless admin Unix socket next to `database`.
pub fn admin_socket_path(database: &Path) -> PathBuf {
    database.with_extension("admin.sock")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "command",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum AdminRequest {
    Status,
    Enable { port: Option<u16> },
    Disable,
    Pair,
    CancelPair,
    Devices,
    Revoke { device_id: DeviceId },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum AdminResponse {
    Ok { result: AdminResult },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum AdminResult {
    Status {
        device: DeviceIdentity,
        app_version: String,
        state: Box<RemoteAccessState>,
        tailscale: TailscaleDiscovery,
    },
    Enabled {
        config: RemoteAccessConfig,
        host_status: RemoteHostStatus,
        reconciled: bool,
    },
    Disabled {
        reconciled: bool,
    },
    PairingCodeCreated {
        code: String,
        expires_at: Timestamp,
        device: DeviceIdentity,
        host_status: RemoteHostStatus,
    },
    PairingCodeCancelled,
    Devices {
        devices: Vec<PairedDevice>,
    },
    DeviceRevoked {
        device: PairedDevice,
    },
}

enum ParsedCommand {
    Help,
    Request(AdminRequest),
}

/// Dedicated `0600` local Unix socket server for headless `remote` management
/// subcommands. Dropping it stops accepting connections, joins workers, and
/// removes the socket file if still owned by this instance.
#[derive(Debug)]
pub struct AdminServer {
    guard: SocketGuard,
    stopping: Arc<AtomicBool>,
    stop_wake: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl AdminServer {
    pub fn start(core: Arc<Core>, socket: PathBuf) -> io::Result<Self> {
        let listener = BoundUnixListener::bind(socket)?;
        listener.set_nonblocking(true)?;
        let guard = listener.socket_guard();
        let (stop_wake, mut stop_rx) = UnixStream::pair()?;
        stop_wake.set_nonblocking(true)?;
        stop_rx.set_nonblocking(true)?;
        let stopping = Arc::new(AtomicBool::new(false));
        let limiter = ConnectionLimiter::new(MAX_CONCURRENT_CONNECTIONS);
        let worker_stopping = Arc::clone(&stopping);
        let thread = thread::Builder::new()
            .name("headless-admin".to_owned())
            .spawn(move || {
                let mut workers: Vec<(UnixStream, JoinHandle<()>)> = Vec::new();
                while !worker_stopping.load(Ordering::Acquire) {
                    let mut fds = [
                        PollFd::new(&listener, PollFlags::IN),
                        PollFd::new(&stop_rx, PollFlags::IN),
                    ];
                    match poll(&mut fds, None) {
                        Ok(_) => {}
                        Err(rustix::io::Errno::INTR) => continue,
                        Err(error) => {
                            tracing::error!(%error, "admin socket poll failed");
                            break;
                        }
                    }
                    let mut drain = [0_u8; 64];
                    while stop_rx.read(&mut drain).is_ok_and(|read| read > 0) {}
                    if worker_stopping.load(Ordering::Acquire) {
                        break;
                    }
                    loop {
                        match listener.accept() {
                            Ok(stream) => {
                                // Accepted sockets on macOS inherit O_NONBLOCK from the listener.
                                if let Err(error) = stream.set_nonblocking(false) {
                                    tracing::warn!(%error, "could not switch admin socket to blocking");
                                    continue;
                                }
                                if let Err(error) = verify_same_user(&stream) {
                                    tracing::warn!(%error, "rejected unauthorized admin socket peer");
                                    continue;
                                }
                                workers.retain(|(_, worker)| !worker.is_finished());
                                let Some(permit) = limiter.try_acquire() else {
                                    tracing::warn!(
                                        limit = MAX_CONCURRENT_CONNECTIONS,
                                        "rejected admin socket connection: too many concurrent requests"
                                    );
                                    reject_busy(stream, BUSY_REPLY);
                                    continue;
                                };
                                let core = Arc::clone(&core);
                                let spawned = stream.try_clone().and_then(|handle| {
                                    thread::Builder::new()
                                        .name("headless-admin-request".to_owned())
                                        .spawn(move || {
                                            let _permit = permit;
                                            serve_connection(stream, &core);
                                        })
                                        .map(|worker| (handle, worker))
                                });
                                match spawned {
                                    Ok(worker) => workers.push(worker),
                                    Err(error) => {
                                        tracing::error!(%error, "could not start admin request worker");
                                    }
                                }
                            }
                            Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                            Err(error) if error.kind() == ErrorKind::Interrupted => {}
                            Err(error) => {
                                tracing::warn!(%error, "admin socket accept failed");
                                break;
                            }
                        }
                    }
                }
                for (connection, worker) in workers {
                    let _closed = connection.shutdown(Shutdown::Both);
                    let _joined = worker.join();
                }
            })?;
        Ok(Self {
            guard,
            stopping,
            stop_wake,
            thread: Some(thread),
        })
    }
}

impl Drop for AdminServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let mut wake = &self.stop_wake;
        let _woken = wake.write(&[1_u8]);
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
        self.guard.remove_if_owned();
    }
}

fn serve_connection(mut stream: UnixStream, core: &Core) {
    let _timeout = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let _timeout = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    let mut body = Vec::new();
    let limit = u64::try_from(MAX_ADMIN_REQUEST_BYTES).unwrap_or(u64::MAX) + 1;
    let reply = match Read::by_ref(&mut stream).take(limit).read_to_end(&mut body) {
        Ok(_) if body.len() > MAX_ADMIN_REQUEST_BYTES => AdminResponse::Error {
            message: format!(
                "The request is larger than {} KB.",
                MAX_ADMIN_REQUEST_BYTES / 1024
            ),
        },
        Ok(_) => match serde_json::from_slice::<AdminRequest>(&body) {
            Ok(request) => match handle_live_request(core, request) {
                Ok(result) => AdminResponse::Ok { result },
                Err(error) => AdminResponse::Error {
                    message: error.to_string(),
                },
            },
            Err(error) => AdminResponse::Error {
                message: format!("Invalid admin request: {error}"),
            },
        },
        Err(error) => AdminResponse::Error {
            message: format!("Could not read admin request: {error}"),
        },
    };
    if let Ok(bytes) = serde_json::to_vec(&reply) {
        let _written = stream.write_all(&bytes);
    }
    let _closed = stream.shutdown(Shutdown::Write);
}

fn handle_live_request(core: &Core, request: AdminRequest) -> Result<AdminResult, CoreError> {
    match request {
        AdminRequest::Status => {
            let device = core.device_identity()?;
            let app_version = core.app_version().to_owned();
            let state = core.remote_access_state()?;
            let tailscale = core.tailscale_discovery();
            Ok(AdminResult::Status {
                device,
                app_version,
                state: Box::new(state),
                tailscale,
            })
        }
        AdminRequest::Enable { port } => {
            let outcome = core.dispatch(
                Actor::Human,
                Action::SetRemoteAccessConfig {
                    enabled: true,
                    port,
                },
            )?;
            let ActionOutcome::RemoteAccessConfigSaved { config } = outcome else {
                return Err(CoreError::invalid(
                    "Unexpected result while enabling remote access.",
                ));
            };
            let version = core.remote_host_config_version();
            let reconciled = core.wait_for_remote_host_reconcile(version, RECONCILE_TIMEOUT);
            let host_status = core.remote_host_status();
            Ok(AdminResult::Enabled {
                config,
                host_status,
                reconciled,
            })
        }
        AdminRequest::Disable => {
            let _outcome = core.dispatch(
                Actor::Human,
                Action::SetRemoteAccessConfig {
                    enabled: false,
                    port: None,
                },
            )?;
            let version = core.remote_host_config_version();
            let reconciled = core.wait_for_remote_host_reconcile(version, RECONCILE_TIMEOUT);
            Ok(AdminResult::Disabled { reconciled })
        }
        AdminRequest::Pair => {
            let outcome = core.dispatch(Actor::Human, Action::CreatePairingCode)?;
            let ActionOutcome::PairingCodeCreated {
                code, expires_at, ..
            } = outcome
            else {
                return Err(CoreError::invalid(
                    "Unexpected result while creating pairing code.",
                ));
            };
            let device = core.device_identity()?;
            let host_status = core.remote_host_status();
            Ok(AdminResult::PairingCodeCreated {
                code,
                expires_at,
                device,
                host_status,
            })
        }
        AdminRequest::CancelPair => {
            let _outcome = core.dispatch(Actor::Human, Action::CancelPairingCode)?;
            Ok(AdminResult::PairingCodeCancelled)
        }
        AdminRequest::Devices => {
            let devices = core.list_paired_devices()?;
            Ok(AdminResult::Devices { devices })
        }
        AdminRequest::Revoke { device_id } => {
            let outcome = core.dispatch(Actor::Human, Action::RevokePairedDevice { device_id })?;
            let ActionOutcome::PairedDeviceRevoked { device } = outcome else {
                return Err(CoreError::invalid(
                    "Unexpected result while revoking paired device.",
                ));
            };
            Ok(AdminResult::DeviceRevoked { device })
        }
    }
}

/// Runs a `remote …` subcommand (with `args` starting after `"remote"`),
/// talking to the running engine over `admin.sock` when alive or falling back
/// to the data directory offline when stopped.
pub fn run_command(args: &[String], directory: &Path, database: &Path) -> Result<String, String> {
    run_command_inner(args, directory, database, ToolPaths::resolve)
}

/// Same as [`run_command`] with caller-supplied [`ToolPaths`] for tests.
pub fn run_command_with_tools(
    args: &[String],
    directory: &Path,
    database: &Path,
    tools: ToolPaths,
) -> Result<String, String> {
    run_command_inner(args, directory, database, move || tools)
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Only NotFound/ConnectionRefused indicate a stopped engine; other I/O errors surface directly."
)]
fn run_command_inner(
    args: &[String],
    directory: &Path,
    database: &Path,
    resolve_tools: impl FnOnce() -> ToolPaths,
) -> Result<String, String> {
    let request = match parse_args(args)? {
        ParsedCommand::Help => return Ok(REMOTE_USAGE.to_owned()),
        ParsedCommand::Request(request) => request,
    };

    let socket = admin_socket_path(database);
    let started = Instant::now();
    loop {
        match call_admin_socket(&socket, &request) {
            Ok(AdminResponse::Ok { result }) => return Ok(format_live_result(&result)),
            Ok(AdminResponse::Error { message }) => return Err(message),
            Err(error) => match error.kind() {
                ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
                    if !is_engine_lock_held(database) {
                        return run_offline(request, directory, database, resolve_tools)
                            .map_err(|error| error.to_string());
                    }
                    let remaining = STARTUP_WAIT.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return Err(format!(
                            "An engine in {} is starting up or owned by another MergeTray instance (admin socket is not ready). Try again in a moment.",
                            directory.display()
                        ));
                    }
                    thread::sleep(remaining.min(STARTUP_RETRY));
                }
                _ => return Err(format!("Could not reach the running engine: {error}")),
            },
        }
    }
}

/// Checks whether another process currently holds `.mergetray-engine.lock` or
/// the database lock file without creating any files.
fn is_engine_lock_held(database: &Path) -> bool {
    let candidates = [
        database.with_file_name(".mergetray-engine.lock"),
        database.with_extension("lock"),
    ];
    candidates.iter().any(|path| {
        let Ok(file) = crate::fs_security::open_nofollow_read(path) else {
            return false;
        };
        matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
    })
}

fn call_admin_socket(socket: &Path, request: &AdminRequest) -> io::Result<AdminResponse> {
    let mut stream = UnixStream::connect(socket)?;
    verify_same_user(&stream)?;
    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;
    let payload = serde_json::to_vec(request).map_err(io::Error::other)?;
    stream.write_all(&payload)?;
    stream.shutdown(Shutdown::Write)?;
    serde_json::from_reader(stream).map_err(io::Error::other)
}

// Opening a Core claims engine ownership and runs startup recovery. Queries
// need only a consistent snapshot, closed before probing Tailscale.
fn read_offline<T>(
    database: &Path,
    read: impl FnOnce(&Connection) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let mut conn = Connection::open_with_flags(
        crate::fs_security::normalize_system_prefix(database),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let snapshot = conn.transaction()?;
    read(&snapshot)
}

fn run_offline(
    request: AdminRequest,
    directory: &Path,
    database: &Path,
    resolve_tools: impl FnOnce() -> ToolPaths,
) -> Result<String, CoreError> {
    let dispatch = |tools, action| {
        let deps = CoreDeps::system(tools, directory.join("worktrees"));
        Core::open_in_data_dir(database, deps)?.dispatch(Actor::Human, action)
    };
    match request {
        AdminRequest::Pair => Err(CoreError::invalid(format!(
            "The headless engine is not running in {}. Start it first (for example, `mergetray-headless --data-dir {} serve`), then run `remote pair`.",
            directory.display(),
            directory.display()
        ))),
        AdminRequest::Status => {
            if !database.try_exists()? {
                let tailscale = tailscale_discovery_for_tools(&resolve_tools());
                return Ok(format!(
                    "Engine: stopped (not initialized)\nRemote access: disabled (port {DEFAULT_REMOTE_ACCESS_PORT})\nTailscale: {}",
                    format_tailscale_discovery(&tailscale)
                ));
            }
            let (device, state) = read_offline(database, |conn| {
                let device = crate::device::require_identity(conn)?;
                let state =
                    load_remote_access_state(conn, SystemClock.now(), RemoteHostStatus::Disabled)?;
                Ok((device, state))
            })?;
            let tailscale = tailscale_discovery_for_tools(&resolve_tools());
            Ok(format_status(false, &device, None, &state, &tailscale))
        }
        AdminRequest::Enable { port } => {
            let tools = resolve_tools();
            let outcome = dispatch(
                tools.clone(),
                Action::SetRemoteAccessConfig {
                    enabled: true,
                    port,
                },
            )?;
            let ActionOutcome::RemoteAccessConfigSaved { config } = outcome else {
                return Err(CoreError::invalid(
                    "Unexpected result while enabling remote access.",
                ));
            };
            let tailscale = tailscale_discovery_for_tools(&tools);
            Ok(format!(
                "Remote access enabled (port {}).\nEngine is stopped. Start it with `mergetray-headless --data-dir {} serve` to accept remote connections.\nTailscale: {}",
                config.port,
                directory.display(),
                format_tailscale_discovery(&tailscale)
            ))
        }
        AdminRequest::Disable => {
            if !database.try_exists()? {
                return Ok(
                    "Remote access is disabled (data directory is not initialized).".to_owned(),
                );
            }
            let _outcome = dispatch(
                resolve_tools(),
                Action::SetRemoteAccessConfig {
                    enabled: false,
                    port: None,
                },
            )?;
            Ok("Remote access disabled.".to_owned())
        }
        AdminRequest::CancelPair => {
            if !database.try_exists()? {
                return Ok("No active pairing code.".to_owned());
            }
            let _outcome = dispatch(resolve_tools(), Action::CancelPairingCode)?;
            Ok("Pairing code cancelled.".to_owned())
        }
        AdminRequest::Devices => {
            if !database.try_exists()? {
                return Ok("No paired devices.".to_owned());
            }
            let devices = read_offline(database, list_active_paired_devices)?;
            Ok(format_devices(&devices))
        }
        AdminRequest::Revoke { device_id } => {
            if !database.try_exists()? {
                return Err(CoreError::invalid(format!(
                    "Paired device {device_id} not found."
                )));
            }
            let outcome = dispatch(resolve_tools(), Action::RevokePairedDevice { device_id })?;
            let ActionOutcome::PairedDeviceRevoked { device } = outcome else {
                return Err(CoreError::invalid(
                    "Unexpected result while revoking paired device.",
                ));
            };
            Ok(format_device_revoked(&device))
        }
    }
}

fn parse_args(args: &[String]) -> Result<ParsedCommand, String> {
    let Some((first, rest)) = args.split_first() else {
        return Err(REMOTE_USAGE.to_owned());
    };
    match first.as_str() {
        "--help" | "-h" | "help" => Ok(ParsedCommand::Help),
        "status" => {
            ensure_no_extra_args("status", rest)?;
            Ok(ParsedCommand::Request(AdminRequest::Status))
        }
        "enable" => parse_enable_args(rest).map(ParsedCommand::Request),
        "disable" => {
            ensure_no_extra_args("disable", rest)?;
            Ok(ParsedCommand::Request(AdminRequest::Disable))
        }
        "pair" => parse_pair_args(rest).map(ParsedCommand::Request),
        "devices" => {
            ensure_no_extra_args("devices", rest)?;
            Ok(ParsedCommand::Request(AdminRequest::Devices))
        }
        "revoke" => parse_revoke_args(rest).map(ParsedCommand::Request),
        other => Err(format!("Unknown remote command: {other}\n\n{REMOTE_USAGE}")),
    }
}

fn ensure_no_extra_args(command: &str, rest: &[String]) -> Result<(), String> {
    if let Some(extra) = rest.first() {
        return Err(format!(
            "Unexpected argument for `remote {command}`: {extra}"
        ));
    }
    Ok(())
}

fn parse_enable_args(rest: &[String]) -> Result<AdminRequest, String> {
    let mut port = None;
    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--port" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--port requires a port number from 1 to 65535.".to_owned())?;
                if port.is_some() {
                    return Err("Give --port once.".to_owned());
                }
                port = Some(parse_port_arg(raw)?);
            }
            other => {
                if let Some(raw) = other.strip_prefix("--port=") {
                    if port.is_some() {
                        return Err("Give --port once.".to_owned());
                    }
                    port = Some(parse_port_arg(raw)?);
                } else {
                    return Err(format!("Unknown option for `remote enable`: {other}"));
                }
            }
        }
    }
    Ok(AdminRequest::Enable { port })
}

fn parse_port_arg(raw: &str) -> Result<u16, String> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("Port must be a number from 1 to 65535.".to_owned());
    }
    let parsed = raw
        .parse::<u16>()
        .map_err(|_parse| "Port must be between 1 and 65535.".to_owned())?;
    if parsed == 0 {
        return Err("Port must be between 1 and 65535.".to_owned());
    }
    Ok(parsed)
}

fn parse_pair_args(rest: &[String]) -> Result<AdminRequest, String> {
    match rest {
        [] => Ok(AdminRequest::Pair),
        [flag] if flag == "--cancel" => Ok(AdminRequest::CancelPair),
        [other, ..] => Err(format!("Unknown option for `remote pair`: {other}")),
    }
}

fn parse_revoke_args(rest: &[String]) -> Result<AdminRequest, String> {
    let [raw_id] = rest else {
        return Err(
            "Usage: mergetray-headless --data-dir DIR remote revoke <device-id>".to_owned(),
        );
    };
    let device_id = DeviceId::parse(raw_id.trim())
        .map_err(|_parse| format!("Not a valid device ID: {raw_id}"))?;
    Ok(AdminRequest::Revoke { device_id })
}

fn format_live_result(result: &AdminResult) -> String {
    match result {
        AdminResult::Status {
            device,
            app_version,
            state,
            tailscale,
        } => format_status(true, device, Some(app_version.as_str()), state, tailscale),
        AdminResult::Enabled {
            config,
            host_status,
            reconciled,
        } => {
            if !reconciled {
                return format!(
                    "Remote access enabled (port {}), but the listener update is still pending.\nRun `remote status` shortly to confirm the listening address.",
                    config.port
                );
            }
            match host_status {
                RemoteHostStatus::Listening { address } => {
                    format!("Remote access enabled.\nHost listener: listening on {address}")
                }
                RemoteHostStatus::Error { message } => format!(
                    "Remote access enabled (port {}), but the host listener could not start:\n{message}\nThe engine will keep retrying until Tailscale is available.",
                    config.port
                ),
                RemoteHostStatus::Disabled => {
                    format!("Remote access enabled (port {}).", config.port)
                }
            }
        }
        AdminResult::Disabled { reconciled } => {
            if *reconciled {
                "Remote access disabled.".to_owned()
            } else {
                "Remote access saved as disabled, but stopping the listener is still pending.\nRun `remote status` shortly to confirm it stopped.".to_owned()
            }
        }
        AdminResult::PairingCodeCreated {
            code,
            expires_at,
            device,
            host_status,
        } => {
            let mut out = String::new();
            let _written = writeln!(out, "Pairing code: {code}");
            let _written = writeln!(
                out,
                "Expires: {} (valid for 5 minutes)",
                format_timestamp(*expires_at)
            );
            let _written = writeln!(out, "Device: {} ({})", device.name, device.id);
            match host_status {
                RemoteHostStatus::Listening { address } => {
                    let _written = write!(out, "Host listener: listening on {address}");
                }
                RemoteHostStatus::Error { message } => {
                    let _written = write!(out, "Warning: host listener error: {message}");
                }
                RemoteHostStatus::Disabled => {
                    let _written = write!(out, "Host listener: disabled");
                }
            }
            out
        }
        AdminResult::PairingCodeCancelled => "Pairing code cancelled.".to_owned(),
        AdminResult::Devices { devices } => format_devices(devices),
        AdminResult::DeviceRevoked { device } => format_device_revoked(device),
    }
}

fn format_status(
    engine_running: bool,
    device: &DeviceIdentity,
    app_version: Option<&str>,
    state: &RemoteAccessState,
    tailscale: &TailscaleDiscovery,
) -> String {
    let mut out = String::new();
    let _written = writeln!(
        out,
        "Engine: {}",
        if engine_running { "running" } else { "stopped" }
    );
    if let Some(version) = app_version {
        let _written = writeln!(out, "Version: {version}");
    }
    let _written = writeln!(out, "Device: {} ({})", device.name, device.id);
    let _written = writeln!(
        out,
        "Remote access: {} (port {})",
        if state.config.enabled {
            "enabled"
        } else {
            "disabled"
        },
        state.config.port
    );
    let listener = if engine_running {
        format_host_status(&state.host_status)
    } else if state.config.enabled {
        "stopped (start the engine to listen)".to_owned()
    } else {
        "disabled".to_owned()
    };
    let _written = writeln!(out, "Host listener: {listener}");
    let _written = writeln!(out, "Tailscale: {}", format_tailscale_discovery(tailscale));
    match &state.active_pairing_code {
        Some(active) => {
            let _written = writeln!(
                out,
                "Pairing code: active (expires {})",
                format_timestamp(active.expires_at)
            );
        }
        None => {
            let _written = writeln!(out, "Pairing code: none");
        }
    }
    let _written = write!(out, "Paired devices: {}", state.paired_devices.len());
    out
}

fn format_host_status(status: &RemoteHostStatus) -> String {
    match status {
        RemoteHostStatus::Disabled => "disabled".to_owned(),
        RemoteHostStatus::Listening { address } => format!("listening on {address}"),
        RemoteHostStatus::Error { message } => format!("error: {message}"),
    }
}

fn format_tailscale_discovery(discovery: &TailscaleDiscovery) -> String {
    match discovery {
        TailscaleDiscovery::NotInstalled => {
            "not installed (install and sign in to Tailscale to host remote access)".to_owned()
        }
        TailscaleDiscovery::NotRunning {
            backend_state,
            message,
        } => format!("not running ({backend_state}): {message}"),
        TailscaleDiscovery::Error { message } => format!("error: {message}"),
        TailscaleDiscovery::Running {
            tailnet_name,
            self_name,
            self_ip,
            health,
            ..
        } => {
            let mut details = Vec::new();
            match self_ip {
                Some(ip) => details.push(ip.clone()),
                None => details.push("no Tailscale IP assigned".to_owned()),
            }
            if let Some(name) = self_name {
                details.push(name.clone());
            }
            if let Some(tailnet) = tailnet_name {
                details.push(tailnet.clone());
            }
            let mut line = format!("running ({})", details.join(", "));
            if !health.is_empty() {
                let _written = write!(line, " [health: {}]", health.join("; "));
            }
            line
        }
    }
}

fn format_devices(devices: &[PairedDevice]) -> String {
    if devices.is_empty() {
        return "No paired devices.".to_owned();
    }
    let mut out = String::new();
    for (index, device) in devices.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let last_seen = device
            .last_seen_at
            .map_or_else(|| "never".to_owned(), format_timestamp);
        let _written = write!(
            out,
            "{}  {}  paired {}  last seen {}",
            device.device_id,
            device.name,
            format_timestamp(device.paired_at),
            last_seen
        );
    }
    out
}

fn format_device_revoked(device: &PairedDevice) -> String {
    format!(
        "Revoked paired device {} ({}).",
        device.name, device.device_id
    )
}

fn format_timestamp(timestamp: Timestamp) -> String {
    jiff::Timestamp::from_millisecond(timestamp.as_millis()).map_or_else(
        |_error| format!("{} ms", timestamp.as_millis()),
        |instant| {
            instant
                .round(jiff::Unit::Second)
                .map_or_else(|_round| instant.to_string(), |rounded| rounded.to_string())
        },
    )
}
