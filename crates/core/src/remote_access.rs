//! Core persistence, pairing logic, actions, and queries for remote access.
//!
//! Host state (Computer A):
//! - `remote_access_config`: enabled toggle (off by default) and listen port.
//! - `remote_pairing_codes`: at most one active hashed one-time pairing code.
//! - `remote_paired_devices`: paired client devices with hashed per-device
//!   bearer tokens and revocation support.
//!
//! Client state (Computer B):
//! - `remote_hosts`: saved remote hosts with their bearer tokens (kept inside
//!   the core and never serialized to the UI) and optional typed `host:port`.

use std::fmt::{self, Write as _};
use std::io::Read as _;
use std::net::{Ipv4Addr, Ipv6Addr};

use base64::Engine as _;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::device::validate_device_name;
use crate::error::CoreError;
use crate::ids::{ActionId, DeviceId};
use crate::time::Timestamp;
use crate::tools::process::ToolError;
use crate::tools::tailscale::TailscaleBackendState;

/// Default TCP port for the remote access WebSocket listener.
pub const DEFAULT_REMOTE_ACCESS_PORT: u16 = 47_323;

/// How long a generated one-time pairing code stays valid (5 minutes).
pub const PAIRING_CODE_TTL_MS: i64 = 5 * 60 * 1000;

/// Wrong pairing guesses before the active code is invalidated.
pub const MAX_PAIRING_ATTEMPTS: u32 = 5;

const MAX_HOST_PORT_CHARS: usize = 260;
const MIN_BEARER_TOKEN_CHARS: usize = 16;
const MAX_BEARER_TOKEN_CHARS: usize = 512;
const MAX_TAILSCALE_NODE_ID_CHARS: usize = 128;

/// 32-character unambiguous uppercase alphabet (no `0`, `1`, `I`, or `O`).
const PAIRING_ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const PAIRING_CODE_HASH_DOMAIN: &[u8] = b"mergetray-pairing-code-v1:";
const DEVICE_TOKEN_HASH_DOMAIN: &[u8] = b"mergetray-device-token-v1:";

const INVALID_PAIRING_CODE: &str = "The pairing code is invalid or has expired.";
const INVALID_REMOTE_AUTH: &str = "This device is not paired or has been revoked.";

/// Host-side remote access configuration (off by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteAccessConfig {
    pub enabled: bool,
    pub port: u16,
    pub updated_at: Timestamp,
}

/// Metadata for the host's currently active one-time pairing code.
///
/// The plaintext code is shown once in [`ActionOutcome::PairingCodeCreated`]
/// and stored only as a hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActivePairingCode {
    pub created_at: Timestamp,
    pub expires_at: Timestamp,
}

/// A client device paired with this host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PairedDevice {
    pub device_id: DeviceId,
    pub name: String,
    pub paired_at: Timestamp,
    pub last_seen_at: Option<Timestamp>,
}

/// A saved remote host this machine can connect to.
///
/// The host's bearer token stays inside the core and is never serialized here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteHost {
    pub device_id: DeviceId,
    pub name: String,
    /// Optional typed `host:port` (for SSH tunnels, custom ports, or non-Tailscale VPNs).
    pub address: Option<String>,
    /// Optional Tailscale stable node ID when discovered on the tailnet.
    pub tailscale_node_id: Option<String>,
    pub paired_at: Timestamp,
    pub last_connected_at: Option<Timestamp>,
    pub updated_at: Timestamp,
}

/// Live status of this machine's host-side remote access WebSocket listener.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum RemoteHostStatus {
    /// Remote access is turned off (the default) or no host listener is active.
    #[default]
    Disabled,
    /// Accepting authenticated WebSocket connections on this machine's Tailscale address.
    Listening { address: String },
    /// Remote access is enabled, but the host listener could not bind or start.
    Error { message: String },
}

/// Snapshot of this machine's host and client remote-access state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteAccessState {
    pub config: RemoteAccessConfig,
    pub host_status: RemoteHostStatus,
    pub active_pairing_code: Option<ActivePairingCode>,
    pub paired_devices: Vec<PairedDevice>,
    pub remote_hosts: Vec<RemoteHost>,
}

/// A Tailscale peer discovered on this machine's tailnet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DiscoveredTailscalePeer {
    pub node_id: String,
    pub name: String,
    pub host_name: String,
    pub dns_name: Option<String>,
    pub os: Option<String>,
    pub ip: Option<String>,
    pub online: bool,
    pub active: bool,
    pub last_seen: Option<String>,
}

/// Live Tailscale availability and tailnet peer discovery snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum TailscaleDiscovery {
    /// `tailscale` CLI is not installed or not on PATH.
    NotInstalled,
    /// `tailscale` is installed, but its backend is not running (stopped, logged out, etc.).
    NotRunning {
        backend_state: String,
        message: String,
    },
    /// `tailscale status --json` failed or returned unusable output.
    Error { message: String },
    /// Tailscale is running and reachable on the tailnet.
    Running {
        tailnet_name: Option<String>,
        self_name: Option<String>,
        self_ip: Option<String>,
        health: Vec<String>,
        peers: Vec<DiscoveredTailscalePeer>,
    },
}

/// Returned once to the pairing client over the host transport when a one-time
/// pairing code is redeemed.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingGrant {
    pub device: PairedDevice,
    pub token: String,
}

impl fmt::Debug for PairingGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PairingGrant")
            .field("device", &self.device)
            .field("token", &"[redacted]")
            .finish()
    }
}

/// Core-only record pairing a [`RemoteHost`] with its stored bearer token for
/// outbound connections.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteHostCredentials {
    pub host: RemoteHost,
    pub token: String,
}

impl fmt::Debug for RemoteHostCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteHostCredentials")
            .field("host", &self.host)
            .field("token", &"[redacted]")
            .finish()
    }
}

fn random_bytes<const N: usize>() -> Result<[u8; N], CoreError> {
    let mut buf = [0_u8; N];
    let mut file = std::fs::File::open("/dev/urandom")?;
    file.read_exact(&mut buf)?;
    Ok(buf)
}

fn generate_pairing_code() -> Result<String, CoreError> {
    let bytes = random_bytes::<8>()?;
    let mut out = String::with_capacity(9);
    for (index, byte) in bytes.into_iter().enumerate() {
        if index == 4 {
            out.push('-');
        }
        let ch = PAIRING_ALPHABET
            .get(usize::from(byte & 0x1F))
            .copied()
            .ok_or_else(|| CoreError::invalid("Could not generate pairing code."))?;
        out.push(char::from(ch));
    }
    Ok(out)
}

fn generate_bearer_token() -> Result<String, CoreError> {
    let bytes = random_bytes::<32>()?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

fn normalize_pairing_code(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '-')
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

fn hash_secret(domain: &[u8], secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _written = write!(hex, "{byte:02x}");
    }
    hex
}

fn hash_pairing_code(normalized: &str) -> String {
    hash_secret(PAIRING_CODE_HASH_DOMAIN, normalized)
}

pub(crate) fn hash_device_token(token: &str) -> String {
    hash_secret(DEVICE_TOKEN_HASH_DOMAIN, token.trim())
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    bool::from(subtle::ConstantTimeEq::ct_eq(
        left.as_bytes(),
        right.as_bytes(),
    ))
}

fn validate_port(port: u16) -> Result<u16, CoreError> {
    if port == 0 {
        return Err(CoreError::invalid("Port must be between 1 and 65535."));
    }
    Ok(port)
}

fn parse_port(raw: &str) -> Result<u16, CoreError> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(CoreError::invalid("Port must be a number from 1 to 65535."));
    }
    let port = raw
        .parse::<u16>()
        .map_err(|_parse| CoreError::invalid("Port must be between 1 and 65535."))?;
    validate_port(port)
}

fn is_valid_hostname(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}

/// Validates and normalizes an explicit `host:port` target.
pub(crate) fn validate_host_port(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid("Host address cannot be blank."));
    }
    if trimmed.chars().count() > MAX_HOST_PORT_CHARS {
        return Err(CoreError::invalid(format!(
            "Host address is limited to {MAX_HOST_PORT_CHARS} characters."
        )));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(CoreError::invalid(
            "Host address must be a single host:port without spaces.",
        ));
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
    {
        return Err(CoreError::invalid(
            "Enter host:port without a scheme, path, or credentials.",
        ));
    }

    if let Some(rest) = trimmed.strip_prefix('[') {
        let Some((ip_str, port_str)) = rest.split_once("]:") else {
            return Err(CoreError::invalid(
                "IPv6 addresses must be formatted as [address]:port.",
            ));
        };
        let ip = ip_str.parse::<Ipv6Addr>().map_err(|_parse| {
            CoreError::invalid("Enter a valid IPv6 address in [address]:port.")
        })?;
        let port = parse_port(port_str)?;
        return Ok(format!("[{ip}]:{port}"));
    }

    let Some((host, port_str)) = trimmed.rsplit_once(':') else {
        return Err(CoreError::invalid(
            "Enter the address as host:port (for example, 100.64.0.1:47323).",
        ));
    };
    if host.is_empty() || host.contains(':') || host.contains('[') || host.contains(']') {
        return Err(CoreError::invalid(
            "Enter a valid host:port (wrap IPv6 addresses in brackets).",
        ));
    }
    if host.parse::<Ipv4Addr>().is_err() && !is_valid_hostname(host) {
        return Err(CoreError::invalid("Enter a valid hostname or IP address."));
    }
    let port = parse_port(port_str)?;
    Ok(format!("{host}:{port}"))
}

fn validate_bearer_token(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if !(MIN_BEARER_TOKEN_CHARS..=MAX_BEARER_TOKEN_CHARS).contains(&count) {
        return Err(CoreError::invalid(format!(
            "The bearer token must be between {MIN_BEARER_TOKEN_CHARS} and {MAX_BEARER_TOKEN_CHARS} characters."
        )));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(CoreError::invalid(
            "The bearer token cannot contain whitespace or control characters.",
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_tailscale_node_id(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid("Tailscale node ID cannot be blank."));
    }
    if trimmed.chars().count() > MAX_TAILSCALE_NODE_ID_CHARS {
        return Err(CoreError::invalid(format!(
            "Tailscale node ID is limited to {MAX_TAILSCALE_NODE_ID_CHARS} characters."
        )));
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(CoreError::invalid(
            "Tailscale node ID cannot contain whitespace or control characters.",
        ));
    }
    Ok(trimmed.to_owned())
}

fn load_config(conn: &Connection) -> Result<RemoteAccessConfig, CoreError> {
    Ok(conn.query_row(
        "SELECT enabled, port, updated_at FROM remote_access_config WHERE id = 1",
        [],
        |row| {
            Ok(RemoteAccessConfig {
                enabled: row.get(0)?,
                port: row.get(1)?,
                updated_at: row.get(2)?,
            })
        },
    )?)
}

struct StoredPairingCode {
    code_hash: String,
    created_at: Timestamp,
    expires_at: Timestamp,
    failed_attempts: u32,
}

fn load_stored_pairing_code(conn: &Connection) -> Result<Option<StoredPairingCode>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT code_hash, created_at, expires_at, failed_attempts
             FROM remote_pairing_codes WHERE id = 1",
            [],
            |row| {
                Ok(StoredPairingCode {
                    code_hash: row.get(0)?,
                    created_at: row.get(1)?,
                    expires_at: row.get(2)?,
                    failed_attempts: row.get(3)?,
                })
            },
        )
        .optional()?)
}

fn load_active_pairing_code(
    conn: &Connection,
    now: Timestamp,
) -> Result<Option<ActivePairingCode>, CoreError> {
    let Some(stored) = load_stored_pairing_code(conn)? else {
        return Ok(None);
    };
    if stored.expires_at <= now {
        return Ok(None);
    }
    Ok(Some(ActivePairingCode {
        created_at: stored.created_at,
        expires_at: stored.expires_at,
    }))
}

fn paired_device_from_row(row: &Row<'_>) -> rusqlite::Result<PairedDevice> {
    Ok(PairedDevice {
        device_id: row.get(0)?,
        name: row.get(1)?,
        paired_at: row.get(2)?,
        last_seen_at: row.get(3)?,
    })
}

pub(crate) fn list_active_paired_devices(
    conn: &Connection,
) -> Result<Vec<PairedDevice>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT device_id, name, paired_at, last_seen_at
         FROM remote_paired_devices
         WHERE revoked_at IS NULL
         ORDER BY paired_at DESC, device_id ASC",
    )?;
    let rows = stmt.query_map([], paired_device_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
}

fn remote_host_from_row(row: &Row<'_>) -> rusqlite::Result<RemoteHost> {
    Ok(RemoteHost {
        device_id: row.get(0)?,
        name: row.get(1)?,
        address: row.get(2)?,
        tailscale_node_id: row.get(3)?,
        paired_at: row.get(4)?,
        last_connected_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn load_remote_host(
    conn: &Connection,
    device_id: DeviceId,
) -> Result<Option<RemoteHost>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT device_id, name, address, tailscale_node_id, paired_at, last_connected_at, updated_at
             FROM remote_hosts
             WHERE device_id = ?1",
            [device_id],
            remote_host_from_row,
        )
        .optional()?)
}

fn list_saved_remote_hosts(conn: &Connection) -> Result<Vec<RemoteHost>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT device_id, name, address, tailscale_node_id, paired_at, last_connected_at, updated_at
         FROM remote_hosts
         ORDER BY paired_at DESC, device_id ASC",
    )?;
    let rows = stmt.query_map([], remote_host_from_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
}

fn remote_host_credentials_from_row(row: &Row<'_>) -> rusqlite::Result<RemoteHostCredentials> {
    Ok(RemoteHostCredentials {
        host: remote_host_from_row(row)?,
        token: row.get(7)?,
    })
}

/// Probes live Tailscale availability and tailnet peers using `tools`, without
/// requiring an open [`Core`] database.
pub fn tailscale_discovery_for_tools(tools: &crate::tools::env::ToolPaths) -> TailscaleDiscovery {
    let tailscale = match tools.tailscale() {
        Ok(tailscale) => tailscale,
        Err(ToolError::Missing { .. }) => return TailscaleDiscovery::NotInstalled,
        Err(error) => {
            return TailscaleDiscovery::Error {
                message: format!("Tailscale is unavailable: {error}"),
            };
        }
    };
    let status = match tailscale.status() {
        Ok(status) => status,
        Err(ToolError::Missing { .. }) => return TailscaleDiscovery::NotInstalled,
        Err(ToolError::Output { detail, .. }) => {
            return TailscaleDiscovery::Error {
                message: format!("Tailscale did not return a usable status: {detail}"),
            };
        }
        Err(error) => {
            return TailscaleDiscovery::Error {
                message: format!("Tailscale is unavailable: {error}"),
            };
        }
    };
    if !status.is_running() {
        let (backend_state, message) = match status.backend_state {
            TailscaleBackendState::NeedsLogin => (
                "NeedsLogin".to_owned(),
                "Tailscale is installed, but you need to sign in.".to_owned(),
            ),
            TailscaleBackendState::NeedsMachineAuth => (
                "NeedsMachineAuth".to_owned(),
                "This computer needs approval in your Tailscale admin console.".to_owned(),
            ),
            TailscaleBackendState::Stopped => (
                "Stopped".to_owned(),
                "Tailscale is stopped. Start Tailscale to use tailnet discovery and hosting."
                    .to_owned(),
            ),
            TailscaleBackendState::Starting => (
                "Starting".to_owned(),
                "Tailscale is starting up.".to_owned(),
            ),
            TailscaleBackendState::NoState => (
                "NoState".to_owned(),
                "Tailscale is not connected yet.".to_owned(),
            ),
            TailscaleBackendState::Running => {
                ("Running".to_owned(), "Tailscale is running.".to_owned())
            }
            TailscaleBackendState::Other { state } => {
                let message = format!("Tailscale is not running ({state}).");
                (state, message)
            }
        };
        return TailscaleDiscovery::NotRunning {
            backend_state,
            message,
        };
    }

    let tailnet_name = status
        .tailnet
        .as_ref()
        .map(|tailnet| tailnet.name.trim())
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned);
    let self_name = status
        .self_node
        .as_ref()
        .map(|node| node.short_name().to_owned())
        .filter(|name| !name.is_empty());
    let self_ip = status.self_bind_ip().map(|ip| ip.to_string());
    let peers = status
        .peers
        .into_iter()
        .filter(|peer| !peer.id.trim().is_empty())
        .map(|peer| {
            let name = peer.short_name().to_owned();
            let ip = peer.preferred_ip().map(|addr| addr.to_string());
            DiscoveredTailscalePeer {
                node_id: peer.id,
                name,
                host_name: peer.host_name,
                dns_name: peer.dns_name,
                os: peer.os,
                ip,
                online: peer.online,
                active: peer.active,
                last_seen: peer.last_seen,
            }
        })
        .collect();

    TailscaleDiscovery::Running {
        tailnet_name,
        self_name,
        self_ip,
        health: status.health,
        peers,
    }
}

pub(crate) fn load_remote_access_state(
    conn: &Connection,
    now: Timestamp,
    host_status: RemoteHostStatus,
) -> Result<RemoteAccessState, CoreError> {
    Ok(RemoteAccessState {
        config: load_config(conn)?,
        host_status,
        active_pairing_code: load_active_pairing_code(conn, now)?,
        paired_devices: list_active_paired_devices(conn)?,
        remote_hosts: list_saved_remote_hosts(conn)?,
    })
}

impl Core {
    /// Combined snapshot of host config, live listener status, active pairing
    /// code metadata, paired client devices, and client-side saved remote hosts.
    pub fn remote_access_state(&self) -> Result<RemoteAccessState, CoreError> {
        let now = self.now();
        let host_status = self.remote_host_status();
        let conn = self.lock()?;
        load_remote_access_state(&conn, now, host_status)
    }

    /// Live status of this machine's host-side remote access WebSocket listener.
    pub fn remote_host_status(&self) -> RemoteHostStatus {
        self.remote_host_status
            .lock()
            .map_or_default(|status| status.clone())
    }

    /// Monotonic configuration version bumped whenever `SetRemoteAccessConfig`
    /// commits, used with [`Core::wait_for_remote_host_reconcile`].
    pub fn remote_host_config_version(&self) -> u64 {
        self.remote_hub.config_version()
    }

    /// Waits up to `timeout` for the running [`crate::remote::RemoteHostManager`]
    /// to finish reconciling `expected_version`. Returns immediately if no host
    /// manager is active.
    pub fn wait_for_remote_host_reconcile(
        &self,
        expected_version: u64,
        timeout: std::time::Duration,
    ) -> bool {
        self.remote_hub
            .wait_for_reconcile(expected_version, timeout)
    }

    /// Live Tailscale availability and discovered peers on this machine's tailnet.
    pub fn tailscale_discovery(&self) -> TailscaleDiscovery {
        tailscale_discovery_for_tools(&self.deps.tools)
    }

    /// Updates the live host listener status, returning whether it changed.
    pub(crate) fn set_remote_host_status(&self, status: RemoteHostStatus) -> bool {
        let Ok(mut current) = self.remote_host_status.lock() else {
            return false;
        };
        if *current == status {
            return false;
        }
        *current = status;
        true
    }

    /// Checks that host remote access is still enabled and `device_id` is still
    /// actively paired with the exact credential `token_hash` (not revoked or
    /// superseded by a concurrent re-pairing). Used after connection
    /// registration to close the race between handshake auth and concurrent
    /// revocation, token rotation, or disable.
    pub(crate) fn is_remote_device_authorized(
        &self,
        device_id: DeviceId,
        token_hash: &str,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        if !load_config(&conn)?.enabled {
            return Ok(false);
        }
        let stored_hash: Option<String> = conn
            .query_row(
                "SELECT token_hash
                 FROM remote_paired_devices
                 WHERE device_id = ?1 AND revoked_at IS NULL AND token_hash IS NOT NULL",
                [device_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(stored_hash.is_some_and(|stored| constant_time_eq(&stored, token_hash)))
    }

    /// Host-side remote access configuration (off by default).
    pub fn remote_access_config(&self) -> Result<RemoteAccessConfig, CoreError> {
        let conn = self.lock()?;
        load_config(&conn)
    }

    /// Metadata for the currently active (non-expired) one-time pairing code.
    pub fn active_pairing_code(&self) -> Result<Option<ActivePairingCode>, CoreError> {
        let now = self.now();
        let conn = self.lock()?;
        load_active_pairing_code(&conn, now)
    }

    /// Active (non-revoked) client devices paired with this host.
    pub fn list_paired_devices(&self) -> Result<Vec<PairedDevice>, CoreError> {
        let conn = self.lock()?;
        list_active_paired_devices(&conn)
    }

    /// Saved remote hosts this machine can connect to (without bearer tokens).
    pub fn list_remote_hosts(&self) -> Result<Vec<RemoteHost>, CoreError> {
        let conn = self.lock()?;
        list_saved_remote_hosts(&conn)
    }

    /// Core-only lookup of a saved remote host with its bearer token.
    pub fn remote_host_credentials(
        &self,
        device_id: DeviceId,
    ) -> Result<Option<RemoteHostCredentials>, CoreError> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT device_id, name, address, tailscale_node_id, paired_at, last_connected_at, updated_at, token
                 FROM remote_hosts
                 WHERE device_id = ?1",
                [device_id],
                remote_host_credentials_from_row,
            )
            .optional()?)
    }

    /// Core-only list of all saved remote hosts with their bearer tokens.
    pub fn list_remote_host_credentials(&self) -> Result<Vec<RemoteHostCredentials>, CoreError> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT device_id, name, address, tailscale_node_id, paired_at, last_connected_at, updated_at, token
             FROM remote_hosts
             ORDER BY paired_at DESC, device_id ASC",
        )?;
        let rows = stmt.query_map([], remote_host_credentials_from_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Redeems the host's active one-time pairing code for a connecting client
    /// device, minting and storing a hashed per-device bearer token.
    pub fn redeem_pairing_code(
        &self,
        code: &str,
        device_id: DeviceId,
        device_name: &str,
    ) -> Result<PairingGrant, CoreError> {
        if device_id == self.device_id {
            return Err(CoreError::invalid("A device cannot pair with itself."));
        }
        let name = validate_device_name(device_name)?;
        let normalized = normalize_pairing_code(code);
        let now = self.now();

        let result = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            if !load_config(&tx)?.enabled {
                return Err(CoreError::invalid(
                    "Remote access is turned off on this machine.",
                ));
            }
            let Some(stored) = load_stored_pairing_code(&tx)? else {
                return Err(CoreError::invalid(INVALID_PAIRING_CODE));
            };
            if stored.expires_at <= now {
                let _rows = tx.execute("DELETE FROM remote_pairing_codes WHERE id = 1", [])?;
                tx.commit()?;
                Err((CoreError::invalid(INVALID_PAIRING_CODE), true))
            } else {
                let matched = !normalized.is_empty()
                    && constant_time_eq(&hash_pairing_code(&normalized), &stored.code_hash);
                if matched {
                    let token = generate_bearer_token()?;
                    let token_hash = hash_device_token(&token);
                    let _rows = tx.execute("DELETE FROM remote_pairing_codes WHERE id = 1", [])?;
                    let _rows = tx.execute(
                        "INSERT INTO remote_paired_devices (device_id, name, token_hash, paired_at, last_seen_at, revoked_at)
                         VALUES (?1, ?2, ?3, ?4, ?4, NULL)
                         ON CONFLICT(device_id) DO UPDATE SET
                             name = excluded.name,
                             token_hash = excluded.token_hash,
                             paired_at = excluded.paired_at,
                             last_seen_at = excluded.last_seen_at,
                             revoked_at = NULL",
                        params![device_id, name, token_hash, now],
                    )?;
                    let device = PairedDevice {
                        device_id,
                        name,
                        paired_at: now,
                        last_seen_at: Some(now),
                    };
                    tx.commit()?;
                    Ok((PairingGrant { device, token }, token_hash))
                } else {
                    let attempts = stored.failed_attempts.saturating_add(1);
                    let burned = attempts >= MAX_PAIRING_ATTEMPTS;
                    if burned {
                        let _rows =
                            tx.execute("DELETE FROM remote_pairing_codes WHERE id = 1", [])?;
                    } else {
                        let _rows = tx.execute(
                            "UPDATE remote_pairing_codes SET failed_attempts = ?1 WHERE id = 1",
                            [attempts],
                        )?;
                    }
                    tx.commit()?;
                    Err((CoreError::invalid(INVALID_PAIRING_CODE), burned))
                }
            }
        };
        match result {
            Ok((grant, token_hash)) => {
                // Disconnect any older live session for this device authenticated
                // under a superseded credential without touching connections that
                // already hold the new token hash.
                self.remote_hub.disconnect_superseded_device(
                    grant.device.device_id,
                    &token_hash,
                    crate::remote::DisconnectCode::Revoked,
                    "This device was re-paired with a new token.",
                );
                self.notify_change();
                Ok(grant)
            }
            Err((error, changed)) => {
                if changed {
                    self.notify_change();
                }
                Err(error)
            }
        }
    }

    /// Verifies a paired client's bearer token and records its `last_seen_at`
    /// timestamp (and updated display name, if valid and changed).
    pub fn authenticate_remote_device(
        &self,
        device_id: DeviceId,
        token: &str,
        observed_name: Option<&str>,
    ) -> Result<PairedDevice, CoreError> {
        let now = self.now();
        let trimmed_token = token.trim();
        let presented_hash = hash_device_token(trimmed_token);
        let validated_observed = observed_name.and_then(|raw| validate_device_name(raw).ok());

        let (device, name_changed) = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            if !load_config(&tx)?.enabled {
                return Err(CoreError::invalid(
                    "Remote access is turned off on this machine.",
                ));
            }
            let row: Option<(String, String, Timestamp)> = tx
                .query_row(
                    "SELECT name, token_hash, paired_at
                     FROM remote_paired_devices
                     WHERE device_id = ?1 AND revoked_at IS NULL AND token_hash IS NOT NULL",
                    [device_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((current_name, stored_hash, paired_at)) = row else {
                return Err(CoreError::invalid(INVALID_REMOTE_AUTH));
            };
            if trimmed_token.is_empty() || !constant_time_eq(&presented_hash, &stored_hash) {
                return Err(CoreError::invalid(INVALID_REMOTE_AUTH));
            }
            let (name, name_changed) = match validated_observed {
                Some(observed) if observed != current_name => (observed, true),
                _ => (current_name, false),
            };
            let _rows = tx.execute(
                "UPDATE remote_paired_devices SET name = ?2, last_seen_at = ?3 WHERE device_id = ?1",
                params![device_id, name, now],
            )?;
            tx.commit()?;
            (
                PairedDevice {
                    device_id,
                    name,
                    paired_at,
                    last_seen_at: Some(now),
                },
                name_changed,
            )
        };
        if name_changed {
            self.notify_change();
        }
        Ok(device)
    }

    /// Records an observed connection to a saved remote host, updating
    /// `last_connected_at` (and the host's display name if changed).
    pub fn record_remote_host_connected(
        &self,
        device_id: DeviceId,
        observed_name: Option<&str>,
    ) -> Result<Option<RemoteHost>, CoreError> {
        let now = self.now();
        let validated_observed = observed_name.and_then(|raw| validate_device_name(raw).ok());

        let (updated, name_changed) = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let Some(existing) = load_remote_host(&tx, device_id)? else {
                return Ok(None);
            };
            let (name, name_changed) = match validated_observed {
                Some(observed) if observed != existing.name => (observed, true),
                _ => (existing.name, false),
            };
            let _rows = tx.execute(
                "UPDATE remote_hosts
                 SET name = ?2, last_connected_at = ?3, updated_at = CASE WHEN ?4 THEN ?3 ELSE updated_at END
                 WHERE device_id = ?1",
                params![device_id, name, now, name_changed],
            )?;
            let host = load_remote_host(&tx, device_id)?;
            tx.commit()?;
            (host, name_changed)
        };
        if name_changed {
            self.notify_change();
        }
        Ok(updated)
    }

    pub(crate) fn set_remote_access_config(
        &self,
        action_id: ActionId,
        enabled: bool,
        port: Option<u16>,
    ) -> Result<ActionOutcome, CoreError> {
        let port = port.map(validate_port).transpose()?;
        self.commit(action_id, |tx| {
            let now = self.now();
            let current = load_config(tx)?;
            let next_port = port.unwrap_or(current.port);
            let _rows = tx.execute(
                "UPDATE remote_access_config SET enabled = ?1, port = ?2, updated_at = ?3 WHERE id = 1",
                params![enabled, next_port, now],
            )?;
            if !enabled {
                let _rows = tx.execute("DELETE FROM remote_pairing_codes WHERE id = 1", [])?;
            }
            let config = load_config(tx)?;
            Ok(ActionOutcome::RemoteAccessConfigSaved { config })
        })
    }

    pub(crate) fn create_pairing_code(
        &self,
        action_id: ActionId,
    ) -> Result<ActionOutcome, CoreError> {
        let code = generate_pairing_code()?;
        let normalized = normalize_pairing_code(&code);
        let code_hash = hash_pairing_code(&normalized);
        self.commit(action_id, |tx| {
            if !load_config(tx)?.enabled {
                return Err(CoreError::invalid(
                    "Turn on remote access before generating a pairing code.",
                ));
            }
            let created_at = self.now();
            let expires_at =
                Timestamp::from_millis(created_at.as_millis().saturating_add(PAIRING_CODE_TTL_MS));
            let _rows = tx.execute(
                "INSERT INTO remote_pairing_codes (id, code_hash, created_at, expires_at, failed_attempts)
                 VALUES (1, ?1, ?2, ?3, 0)
                 ON CONFLICT(id) DO UPDATE SET
                     code_hash = excluded.code_hash,
                     created_at = excluded.created_at,
                     expires_at = excluded.expires_at,
                     failed_attempts = 0",
                params![code_hash, created_at, expires_at],
            )?;
            Ok(ActionOutcome::PairingCodeCreated {
                code: code.clone(),
                created_at,
                expires_at,
            })
        })
    }

    pub(crate) fn cancel_pairing_code(
        &self,
        action_id: ActionId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(action_id, |tx| {
            let _rows = tx.execute("DELETE FROM remote_pairing_codes WHERE id = 1", [])?;
            Ok(ActionOutcome::PairingCodeCancelled)
        })
    }

    pub(crate) fn revoke_paired_device(
        &self,
        action_id: ActionId,
        device_id: DeviceId,
    ) -> Result<ActionOutcome, CoreError> {
        let mut revoked_token_hash: Option<String> = None;
        let outcome = self.commit(action_id, |tx| {
            let existing: Option<(PairedDevice, Option<Timestamp>, Option<String>)> = tx
                .query_row(
                    "SELECT device_id, name, paired_at, last_seen_at, revoked_at, token_hash
                     FROM remote_paired_devices
                     WHERE device_id = ?1",
                    [device_id],
                    |row| Ok((paired_device_from_row(row)?, row.get(4)?, row.get(5)?)),
                )
                .optional()?;
            let Some((device, revoked_at, token_hash)) = existing else {
                return Err(CoreError::not_found("Paired device", &device_id));
            };
            if revoked_at.is_some() {
                return Err(CoreError::invalid("This device has already been revoked."));
            }
            revoked_token_hash = token_hash;
            let now = self.now();
            let _rows = tx.execute(
                "UPDATE remote_paired_devices SET revoked_at = ?2, token_hash = NULL WHERE device_id = ?1",
                params![device_id, now],
            )?;
            Ok(ActionOutcome::PairedDeviceRevoked { device })
        })?;
        self.remote_hub.disconnect_device_token(
            device_id,
            revoked_token_hash.as_deref(),
            crate::remote::DisconnectCode::Revoked,
            "This device was revoked on the host.",
        );
        Ok(outcome)
    }

    pub(crate) fn save_remote_host(
        &self,
        action_id: ActionId,
        device_id: DeviceId,
        name: &str,
        address: Option<&str>,
        tailscale_node_id: Option<&str>,
        token: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        if device_id == self.device_id {
            return Err(CoreError::invalid(
                "This device cannot be saved as a remote host.",
            ));
        }
        let name = validate_device_name(name)?;
        let address = address.map(validate_host_port).transpose()?;
        let tailscale_node_id = tailscale_node_id
            .map(validate_tailscale_node_id)
            .transpose()?;
        let token = token.map(validate_bearer_token).transpose()?;

        self.commit(action_id, |tx| {
            let now = self.now();
            let existing = load_remote_host(tx, device_id)?;
            match (existing, token.as_deref()) {
                (None, None) => {
                    return Err(CoreError::invalid(
                        "A bearer token is required when saving a new remote host.",
                    ));
                }
                (None, Some(token)) => {
                    let _rows = tx.execute(
                        "INSERT INTO remote_hosts (device_id, name, address, tailscale_node_id, token, paired_at, last_connected_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?6)",
                        params![device_id, name, address, tailscale_node_id, token, now],
                    )?;
                }
                (Some(_), None) => {
                    let _rows = tx.execute(
                        "UPDATE remote_hosts
                         SET name = ?2, address = ?3, tailscale_node_id = ?4, updated_at = ?5
                         WHERE device_id = ?1",
                        params![device_id, name, address, tailscale_node_id, now],
                    )?;
                }
                (Some(_), Some(token)) => {
                    let _rows = tx.execute(
                        "UPDATE remote_hosts
                         SET name = ?2, address = ?3, tailscale_node_id = ?4, token = ?5, paired_at = ?6, updated_at = ?6
                         WHERE device_id = ?1",
                        params![device_id, name, address, tailscale_node_id, token, now],
                    )?;
                }
            }
            let host = load_remote_host(tx, device_id)?
                .ok_or_else(|| CoreError::not_found("Remote host", &device_id))?;
            Ok(ActionOutcome::RemoteHostSaved { host })
        })
    }

    pub(crate) fn remove_remote_host(
        &self,
        action_id: ActionId,
        device_id: DeviceId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(action_id, |tx| {
            let rows = tx.execute("DELETE FROM remote_hosts WHERE device_id = ?1", [device_id])?;
            if rows == 0 {
                return Err(CoreError::not_found("Remote host", &device_id));
            }
            Ok(ActionOutcome::RemoteHostRemoved { device_id })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreDeps;
    use crate::actions::{Action, Actor};
    use crate::tools::env::ToolPaths;

    #[test]
    fn is_remote_device_authorized_rejects_superseded_token_hash_after_re_pairing() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open_in_memory(CoreDeps::system(
            ToolPaths::resolve(),
            dir.path().to_path_buf(),
        ))
        .unwrap();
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
        let ActionOutcome::PairingCodeCreated { code: code_1, .. } = core
            .dispatch(Actor::Human, Action::CreatePairingCode)
            .unwrap()
        else {
            panic!("expected PairingCodeCreated");
        };
        let grant_1 = core
            .redeem_pairing_code(&code_1, client_id, "Laptop")
            .unwrap();
        let hash_1 = hash_device_token(&grant_1.token);
        assert!(
            core.is_remote_device_authorized(client_id, &hash_1)
                .unwrap()
        );

        let ActionOutcome::PairingCodeCreated { code: code_2, .. } = core
            .dispatch(Actor::Human, Action::CreatePairingCode)
            .unwrap()
        else {
            panic!("expected PairingCodeCreated");
        };
        let grant_2 = core
            .redeem_pairing_code(&code_2, client_id, "Laptop")
            .unwrap();
        let hash_2 = hash_device_token(&grant_2.token);
        assert_ne!(hash_1, hash_2);
        assert!(
            !core
                .is_remote_device_authorized(client_id, &hash_1)
                .unwrap()
        );
        assert!(
            core.is_remote_device_authorized(client_id, &hash_2)
                .unwrap()
        );
        core.shutdown();
    }

    #[test]
    fn tailscale_discovery_for_tools_reports_not_installed_when_missing() {
        let tools = ToolPaths::from_path_env("", crate::tools::env::PathSource::Fallback, None);
        assert_eq!(
            tailscale_discovery_for_tools(&tools),
            TailscaleDiscovery::NotInstalled
        );
    }
}
