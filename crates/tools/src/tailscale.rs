//! Thin wrappers around the installed `tailscale` CLI.
//!
//! Shelling out through [`Invocation`] reuses the user's running `tailscaled`
//! without bundling Tailscale into MergeTray.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};

use super::process::{Invocation, ToolError};

/// Default timeout for local `tailscaled` CLI queries.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Go's zero `time.Time` serialized as RFC 3339, used by Tailscale when a
/// timestamp is unset.
const GO_ZERO_TIME: &str = "0001-01-01T00:00:00Z";

/// A `tailscale` executable bound to the resolved `PATH`.
#[derive(Debug, Clone, Copy)]
pub struct Tailscale<'a> {
    exe: &'a Path,
    path_env: &'a str,
    timeout: Duration,
}

impl<'a> Tailscale<'a> {
    pub const fn new(exe: &'a Path, path_env: &'a str) -> Self {
        Self {
            exe,
            path_env,
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Overrides the per-command timeout.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    fn invocation(&self) -> Invocation {
        Invocation::new(self.exe, self.path_env).timeout(self.timeout)
    }

    /// All Tailscale IP addresses assigned to this machine (`tailscale ip`).
    pub fn ips(&self) -> Result<Vec<IpAddr>, ToolError> {
        let invocation = self.invocation().arg("ip");
        let output = invocation.run()?;
        let program = invocation.display();
        let mut ips = Vec::new();
        for line in output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            let ip = line.parse::<IpAddr>().map_err(|error| ToolError::Output {
                program: program.clone(),
                detail: format!("invalid IP address `{line}`: {error}"),
            })?;
            ips.push(ip);
        }
        if ips.is_empty() {
            return Err(ToolError::Output {
                program,
                detail: "no Tailscale IP addresses returned".to_owned(),
            });
        }
        Ok(ips)
    }

    /// This machine's IPv4 Tailscale address (`tailscale ip -4`).
    pub fn ipv4(&self) -> Result<Ipv4Addr, ToolError> {
        let invocation = self.invocation().args(["ip", "-4"]);
        let output = invocation.run()?;
        let program = invocation.display();
        let lines: Vec<&str> = output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        let [line] = lines.as_slice() else {
            return Err(ToolError::Output {
                program,
                detail: format!("expected one IPv4 address, got {} lines", lines.len()),
            });
        };
        line.parse::<Ipv4Addr>().map_err(|error| ToolError::Output {
            program,
            detail: format!("invalid IPv4 address `{line}`: {error}"),
        })
    }

    /// Resolves this machine's bind address for the remote listener (`tailscale ip`).
    ///
    /// Prefers IPv4 when present, falls back to IPv6, and refuses unspecified
    /// (`0.0.0.0`, `::`), loopback, or multicast addresses.
    pub fn bind_ip(&self) -> Result<IpAddr, ToolError> {
        let ips = self.ips()?;
        select_bind_ip(&ips).ok_or_else(|| ToolError::Output {
            program: self.invocation().arg("ip").display(),
            detail: format!(
                "refusing to bind to non-Tailscale address(es): {}",
                ips.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
    }

    /// Local daemon status and tailnet peer list (`tailscale status --json`).
    pub fn status(&self) -> Result<TailscaleStatus, ToolError> {
        let invocation = self.invocation().args(["status", "--json"]);
        let output = invocation.run()?;
        let program = invocation.display();
        let raw: RawStatus =
            serde_json::from_str(&output.stdout).map_err(|error| ToolError::Output {
                program: program.clone(),
                detail: format!("invalid JSON from `tailscale status --json`: {error}"),
            })?;
        convert_status(raw, &program)
    }

    /// Identifies the Tailscale node and user for a peer IP (`tailscale whois --json <ip>`).
    pub fn whois(&self, ip: IpAddr) -> Result<TailscaleWhoIs, ToolError> {
        self.whois_target(&ip.to_string())
    }

    /// Identifies the Tailscale node and user for a peer socket address
    /// (`tailscale whois --json <ip:port>`).
    pub fn whois_socket(&self, addr: SocketAddr) -> Result<TailscaleWhoIs, ToolError> {
        self.whois_target(&addr.to_string())
    }

    fn whois_target(&self, target: &str) -> Result<TailscaleWhoIs, ToolError> {
        let invocation = self.invocation().args(["whois", "--json", target]);
        let output = invocation.run()?;
        let program = invocation.display();
        let raw: RawWhoIs =
            serde_json::from_str(&output.stdout).map_err(|error| ToolError::Output {
                program: program.clone(),
                detail: format!("invalid JSON from `tailscale whois --json`: {error}"),
            })?;
        convert_whois(raw, &program)
    }
}

/// Reported state of the local `tailscaled` backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum TailscaleBackendState {
    NoState,
    NeedsLogin,
    NeedsMachineAuth,
    Stopped,
    Starting,
    Running,
    Other { state: String },
}

impl TailscaleBackendState {
    /// Parses a Tailscale `BackendState` string.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "NoState" => Self::NoState,
            "NeedsLogin" => Self::NeedsLogin,
            "NeedsMachineAuth" => Self::NeedsMachineAuth,
            "Stopped" => Self::Stopped,
            "Starting" => Self::Starting,
            "Running" => Self::Running,
            other => Self::Other {
                state: other.to_owned(),
            },
        }
    }

    pub const fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// Metadata about the active tailnet from `tailscale status --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleTailnet {
    pub name: String,
    pub magic_dns_suffix: Option<String>,
    pub magic_dns_enabled: bool,
}

/// A Tailscale user profile resolved from `status --json` or `whois --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleUser {
    pub id: i64,
    pub login_name: Option<String>,
    pub display_name: Option<String>,
}

/// A node (self or peer) reported by `tailscale status --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscalePeer {
    pub id: String,
    pub public_key: String,
    pub host_name: String,
    pub dns_name: Option<String>,
    pub os: Option<String>,
    pub tailscale_ips: Vec<IpAddr>,
    pub online: bool,
    pub active: bool,
    pub last_seen: Option<String>,
    pub tags: Vec<String>,
    pub user: Option<TailscaleUser>,
}

impl TailscalePeer {
    /// The first IPv4 Tailscale address assigned to this peer, if any.
    pub fn ipv4(&self) -> Option<Ipv4Addr> {
        self.tailscale_ips.iter().find_map(|ip| match ip {
            IpAddr::V4(v4) => Some(*v4),
            IpAddr::V6(_) => None,
        })
    }

    /// Preferred Tailscale address for connecting to this peer (IPv4 first, else IPv6).
    pub fn preferred_ip(&self) -> Option<IpAddr> {
        self.ipv4()
            .map(IpAddr::V4)
            .or_else(|| self.tailscale_ips.first().copied())
    }

    /// Short machine name: first DNS label when available, otherwise `host_name`.
    pub fn short_name(&self) -> &str {
        self.dns_name
            .as_deref()
            .and_then(|dns| dns.split('.').next())
            .filter(|label| !label.is_empty())
            .unwrap_or(&self.host_name)
    }
}

/// Parsed snapshot from `tailscale status --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleStatus {
    pub version: Option<String>,
    pub backend_state: TailscaleBackendState,
    pub health: Vec<String>,
    pub tailscale_ips: Vec<IpAddr>,
    pub magic_dns_suffix: Option<String>,
    pub tailnet: Option<TailscaleTailnet>,
    pub self_node: Option<TailscalePeer>,
    pub peers: Vec<TailscalePeer>,
}

impl TailscaleStatus {
    pub const fn is_running(&self) -> bool {
        self.backend_state.is_running()
    }

    /// Preferred safe bind address for this machine from the status snapshot.
    pub fn self_bind_ip(&self) -> Option<IpAddr> {
        select_bind_ip(&self.tailscale_ips).or_else(|| {
            self.self_node
                .as_ref()
                .and_then(|node| select_bind_ip(&node.tailscale_ips))
        })
    }

    /// Online peers in deterministic display order.
    pub fn online_peers(&self) -> impl Iterator<Item = &TailscalePeer> {
        self.peers.iter().filter(|peer| peer.online)
    }
}

/// Identity information returned by `tailscale whois --json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TailscaleWhoIs {
    pub node_id: String,
    pub name: Option<String>,
    pub computed_name: Option<String>,
    pub hostname: Option<String>,
    pub os: Option<String>,
    pub addresses: Vec<IpAddr>,
    pub tags: Vec<String>,
    pub machine_authorized: bool,
    pub user: Option<TailscaleUser>,
}

impl TailscaleWhoIs {
    /// Human-readable machine label: `computed_name`, first DNS label of `name`, or `hostname`.
    pub fn display_name(&self) -> Option<&str> {
        self.computed_name
            .as_deref()
            .or_else(|| {
                self.name
                    .as_deref()
                    .and_then(|name| name.split('.').next())
                    .filter(|label| !label.is_empty())
            })
            .or(self.hostname.as_deref())
    }
}

fn is_bindable_tailscale_ip(ip: IpAddr) -> bool {
    !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast()
}

fn select_bind_ip(ips: &[IpAddr]) -> Option<IpAddr> {
    ips.iter()
        .copied()
        .find(|ip| ip.is_ipv4() && is_bindable_tailscale_ip(*ip))
        .or_else(|| ips.iter().copied().find(|ip| is_bindable_tailscale_ip(*ip)))
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn normalize_dns_name(value: &str) -> Option<String> {
    let trimmed = value.trim().trim_end_matches('.');
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn normalize_timestamp(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed == GO_ZERO_TIME {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn parse_ips(raw: &[String], program: &str) -> Result<Vec<IpAddr>, ToolError> {
    raw.iter()
        .map(|entry| {
            let trimmed = entry.trim();
            trimmed
                .parse::<IpAddr>()
                .map_err(|error| ToolError::Output {
                    program: program.to_owned(),
                    detail: format!("invalid Tailscale IP `{trimmed}`: {error}"),
                })
        })
        .collect()
}

fn parse_cidr_or_ip(entry: &str, program: &str) -> Result<IpAddr, ToolError> {
    let trimmed = entry.trim();
    let host = trimmed
        .split_once('/')
        .map_or(trimmed, |(address, _prefix)| address);
    host.parse::<IpAddr>().map_err(|error| ToolError::Output {
        program: program.to_owned(),
        detail: format!("invalid Tailscale address `{trimmed}`: {error}"),
    })
}

fn convert_user(raw: &RawUserProfile) -> Option<TailscaleUser> {
    let login_name = non_empty(&raw.login_name);
    let display_name = non_empty(&raw.display_name);
    if raw.id == 0 && login_name.is_none() && display_name.is_none() {
        return None;
    }
    Some(TailscaleUser {
        id: raw.id,
        login_name,
        display_name,
    })
}

fn convert_peer(
    raw: RawPeerStatus,
    key_fallback: Option<String>,
    users: &HashMap<i64, TailscaleUser>,
    program: &str,
) -> Result<TailscalePeer, ToolError> {
    let public_key = non_empty(&raw.public_key)
        .or(key_fallback)
        .unwrap_or_default();
    let user = (raw.user_id != 0)
        .then(|| users.get(&raw.user_id).cloned())
        .flatten();
    Ok(TailscalePeer {
        id: raw.id,
        public_key,
        host_name: raw.host_name,
        dns_name: normalize_dns_name(&raw.dns_name),
        os: non_empty(&raw.os),
        tailscale_ips: parse_ips(&raw.tailscale_ips, program)?,
        online: raw.online,
        active: raw.active,
        last_seen: normalize_timestamp(&raw.last_seen),
        tags: raw.tags,
        user,
    })
}

fn convert_status(raw: RawStatus, program: &str) -> Result<TailscaleStatus, ToolError> {
    let users: HashMap<i64, TailscaleUser> = raw
        .user
        .values()
        .filter_map(convert_user)
        .map(|user| (user.id, user))
        .collect();

    let self_node = raw
        .self_node
        .map(|node| convert_peer(node, None, &users, program))
        .transpose()?;

    let mut peers = Vec::with_capacity(raw.peer.len());
    for (key, node) in raw.peer {
        peers.push(convert_peer(node, Some(key), &users, program)?);
    }
    peers.sort_by(|left, right| {
        right
            .online
            .cmp(&left.online)
            .then_with(|| {
                left.short_name()
                    .to_ascii_lowercase()
                    .cmp(&right.short_name().to_ascii_lowercase())
            })
            .then_with(|| left.id.cmp(&right.id))
            .then_with(|| left.public_key.cmp(&right.public_key))
    });

    let tailnet = raw.current_tailnet.map(|tailnet| TailscaleTailnet {
        name: tailnet.name,
        magic_dns_suffix: normalize_dns_name(&tailnet.magic_dns_suffix),
        magic_dns_enabled: tailnet.magic_dns_enabled,
    });

    Ok(TailscaleStatus {
        version: non_empty(&raw.version),
        backend_state: TailscaleBackendState::parse(raw.backend_state.trim()),
        health: raw.health,
        tailscale_ips: parse_ips(&raw.tailscale_ips, program)?,
        magic_dns_suffix: normalize_dns_name(&raw.magic_dns_suffix),
        tailnet,
        self_node,
        peers,
    })
}

fn convert_whois(raw: RawWhoIs, program: &str) -> Result<TailscaleWhoIs, ToolError> {
    let Some(node) = raw.node else {
        return Err(ToolError::Output {
            program: program.to_owned(),
            detail: "missing `Node` in `tailscale whois --json` response".to_owned(),
        });
    };

    let node_id = non_empty(&node.stable_id).unwrap_or_else(|| node.id.to_string());
    let addresses = node
        .addresses
        .iter()
        .map(|entry| parse_cidr_or_ip(entry, program))
        .collect::<Result<Vec<_>, _>>()?;

    let (hostname, os) = match node.hostinfo {
        Some(info) => (non_empty(&info.hostname), non_empty(&info.os)),
        None => (None, None),
    };

    Ok(TailscaleWhoIs {
        node_id,
        name: normalize_dns_name(&node.name),
        computed_name: non_empty(&node.computed_name),
        hostname,
        os,
        addresses,
        tags: node.tags,
        machine_authorized: node.machine_authorized,
        user: raw.user_profile.as_ref().and_then(convert_user),
    })
}

/// Deserializes Go's JSON `null` values (nil slices, maps, or strings) as `T::default()`.
fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawStatus {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    backend_state: String,
    #[serde(
        rename = "TailscaleIPs",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    tailscale_ips: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    health: Vec<String>,
    #[serde(
        rename = "MagicDNSSuffix",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    magic_dns_suffix: String,
    #[serde(default)]
    current_tailnet: Option<RawTailnetStatus>,
    #[serde(rename = "Self", default)]
    self_node: Option<RawPeerStatus>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    peer: HashMap<String, RawPeerStatus>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    user: HashMap<String, RawUserProfile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawTailnetStatus {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(
        rename = "MagicDNSSuffix",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    magic_dns_suffix: String,
    #[serde(
        rename = "MagicDNSEnabled",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    magic_dns_enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawPeerStatus {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_null_default")]
    id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    public_key: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    host_name: String,
    #[serde(
        rename = "DNSName",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    dns_name: String,
    #[serde(rename = "OS", default, deserialize_with = "deserialize_null_default")]
    os: String,
    #[serde(
        rename = "UserID",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    user_id: i64,
    #[serde(
        rename = "TailscaleIPs",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    tailscale_ips: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    online: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    active: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    last_seen: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawUserProfile {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_null_default")]
    id: i64,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    login_name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWhoIs {
    #[serde(default)]
    node: Option<RawWhoIsNode>,
    #[serde(default)]
    user_profile: Option<RawUserProfile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWhoIsNode {
    #[serde(rename = "ID", default, deserialize_with = "deserialize_null_default")]
    id: i64,
    #[serde(
        rename = "StableID",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    stable_id: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    addresses: Vec<String>,
    #[serde(default)]
    hostinfo: Option<RawHostinfo>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    tags: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    machine_authorized: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    computed_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawHostinfo {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    hostname: String,
    #[serde(rename = "OS", default, deserialize_with = "deserialize_null_default")]
    os: String,
}
