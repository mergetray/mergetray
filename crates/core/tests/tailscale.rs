//! Fake-binary tests for `ToolPaths::tailscale` and `mergetray_core::tools::tailscale`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mergetray_core::tools::env::{PathSource, ToolPaths};
use mergetray_core::tools::process::ToolError;
use mergetray_core::tools::tailscale::{TailscaleBackendState, TailscaleTailnet, TailscaleUser};

fn write_fake_tailscale(dir: &Path, body: &str) -> std::io::Result<PathBuf> {
    let path = dir.join("tailscale");
    std::fs::write(&path, body)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

fn tools_with_fake_tailscale(body: &str) -> std::io::Result<(tempfile::TempDir, ToolPaths)> {
    let dir = tempfile::tempdir()?;
    let _exe = write_fake_tailscale(dir.path(), body)?;
    let path_env = format!("{}:/usr/bin:/bin", dir.path().display());
    let tools = ToolPaths::from_path_env(&path_env, PathSource::Fallback, None);
    Ok((dir, tools))
}

const STATUS_FIXTURE_SCRIPT: &str = r#"#!/bin/sh
if [ "$1" != "status" ] || [ "$2" != "--json" ] || [ "$#" -ne 2 ]; then
  echo "unexpected args: $*" >&2
  exit 2
fi
cat <<'EOF'
{
  "Version": "1.104.7-test",
  "BackendState": "Running",
  "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"],
  "Health": [],
  "MagicDNSSuffix": "tail1234.ts.net",
  "CurrentTailnet": {
    "Name": "example.com",
    "MagicDNSSuffix": "tail1234.ts.net",
    "MagicDNSEnabled": true
  },
  "Self": {
    "ID": "node-self",
    "PublicKey": "nodekey:self",
    "HostName": "MacBook-Pro",
    "DNSName": "macbook.tail1234.ts.net.",
    "OS": "macOS",
    "UserID": 42,
    "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"],
    "Online": true,
    "Active": false,
    "LastSeen": "0001-01-01T00:00:00Z"
  },
  "Peer": {
    "nodekey:z-offline": {
      "ID": "node-z",
      "PublicKey": "nodekey:z-offline",
      "HostName": "alpha-offline",
      "DNSName": "alpha.tail1234.ts.net.",
      "OS": "linux",
      "UserID": 42,
      "TailscaleIPs": ["100.64.0.3"],
      "Online": false,
      "Active": false,
      "LastSeen": "2026-12-18T20:00:00Z"
    },
    "nodekey:studio": {
      "ID": "node-studio",
      "PublicKey": "nodekey:studio",
      "HostName": "Mac-Studio",
      "DNSName": "studio.tail1234.ts.net.",
      "OS": "macOS",
      "UserID": 42,
      "TailscaleIPs": ["100.64.0.2", "fd7a:115c:a1e0::2"],
      "Online": true,
      "Active": true,
      "LastSeen": "0001-01-01T00:00:00Z",
      "Tags": ["tag:dev"]
    },
    "nodekey:beta": {
      "ID": "node-beta",
      "PublicKey": "nodekey:beta",
      "HostName": "Beta-Box",
      "DNSName": "",
      "OS": "linux",
      "UserID": 99,
      "TailscaleIPs": ["fd7a:115c:a1e0::9"],
      "Online": true,
      "Active": false
    }
  },
  "User": {
    "42": {
      "ID": 42,
      "LoginName": "alice@example.com",
      "DisplayName": "Alice"
    },
    "99": {
      "ID": 99,
      "LoginName": "bob@example.com",
      "DisplayName": ""
    }
  }
}
EOF
"#;

const WHOIS_FIXTURE_SCRIPT: &str = r#"#!/bin/sh
if [ "$1" != "whois" ] || [ "$2" != "--json" ] || [ "$#" -ne 3 ]; then
  echo "unexpected args: $*" >&2
  exit 2
fi
case "$3" in
  "100.64.0.2"|"[fd7a:115c:a1e0::2]:41641")
    cat <<'EOF'
{
  "Node": {
    "ID": 123456,
    "StableID": "nStudio123",
    "Name": "studio.tail1234.ts.net.",
    "Addresses": ["100.64.0.2/32", "fd7a:115c:a1e0::2/128"],
    "Hostinfo": {
      "Hostname": "Mac-Studio",
      "OS": "macOS"
    },
    "Tags": ["tag:workstation"],
    "MachineAuthorized": true,
    "ComputedName": "studio"
  },
  "UserProfile": {
    "ID": 42,
    "LoginName": "alice@example.com",
    "DisplayName": "Alice"
  }
}
EOF
    ;;
  "100.64.0.99:5555")
    cat <<'EOF'
{
  "Node": {
    "ID": 777,
    "StableID": "",
    "Name": "",
    "Addresses": ["100.64.0.99"],
    "Hostinfo": {
      "Hostname": "fallback-host"
    },
    "MachineAuthorized": false
  },
  "UserProfile": null
}
EOF
    ;;
  *)
    echo "peer not found" >&2
    exit 1
    ;;
esac
"#;

#[test]
fn tool_paths_resolves_tailscale_from_path_and_reports_missing_when_absent() {
    let empty = tempfile::tempdir().unwrap();
    let missing = ToolPaths::from_path_env(
        &empty.path().display().to_string(),
        PathSource::Fallback,
        None,
    );
    assert_eq!(missing.tailscale, None);
    assert!(matches!(
        missing.tailscale(),
        Err(ToolError::Missing { tool: "tailscale" })
    ));

    let (_dir, found) = tools_with_fake_tailscale("#!/bin/sh\nexit 0\n").unwrap();
    assert!(found.tailscale.is_some());
    assert!(found.tailscale().is_ok());
}

#[test]
fn ips_parses_ipv4_and_ipv6_lines() {
    let (_dir, tools) = tools_with_fake_tailscale(
        r#"#!/bin/sh
if [ "$1" != "ip" ] || [ "$#" -ne 1 ]; then
  echo "unexpected args: $*" >&2
  exit 2
fi
printf '100.64.0.10\nfd7a:115c:a1e0::10\n'
"#,
    )
    .unwrap();
    let ips = tools.tailscale().unwrap().ips().unwrap();
    assert_eq!(
        ips,
        vec![
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 10)),
            IpAddr::V6("fd7a:115c:a1e0::10".parse::<Ipv6Addr>().unwrap()),
        ]
    );
}

#[test]
fn ips_rejects_empty_invalid_and_failed_output() {
    let (_dir, empty_tools) = tools_with_fake_tailscale("#!/bin/sh\nprintf '  \\n'\n").unwrap();
    assert!(matches!(
        empty_tools.tailscale().unwrap().ips(),
        Err(ToolError::Output { .. })
    ));

    let (_dir, garbage_tools) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf 'not-an-ip\\n'\n").unwrap();
    assert!(matches!(
        garbage_tools.tailscale().unwrap().ips(),
        Err(ToolError::Output { .. })
    ));

    let (_dir, failed_tools) = tools_with_fake_tailscale(
        "#!/bin/sh\necho 'no current Tailscale IPs; state: Stopped' >&2\nexit 1\n",
    )
    .unwrap();
    let err = failed_tools.tailscale().unwrap().ips().unwrap_err();
    let ToolError::Failed { code, stderr, .. } = err else {
        panic!("expected ToolError::Failed, got {err:?}");
    };
    assert_eq!(code, Some(1));
    assert!(stderr.contains("state: Stopped"), "{stderr}");
}

#[test]
fn ipv4_calls_ip_dash_4_and_validates_single_ipv4() {
    let (_dir, tools) = tools_with_fake_tailscale(
        r#"#!/bin/sh
if [ "$1" != "ip" ] || [ "$2" != "-4" ] || [ "$#" -ne 2 ]; then
  echo "unexpected args: $*" >&2
  exit 2
fi
printf '100.101.102.103\n'
"#,
    )
    .unwrap();
    assert_eq!(
        tools.tailscale().unwrap().ipv4().unwrap(),
        Ipv4Addr::new(100, 101, 102, 103)
    );

    let (_dir, v6_only) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf 'fd7a:115c:a1e0::1\\n'\n").unwrap();
    assert!(matches!(
        v6_only.tailscale().unwrap().ipv4(),
        Err(ToolError::Output { .. })
    ));

    let (_dir, multi) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf '100.64.0.1\\n100.64.0.2\\n'\n").unwrap();
    assert!(matches!(
        multi.tailscale().unwrap().ipv4(),
        Err(ToolError::Output { .. })
    ));
}

#[test]
fn bind_ip_prefers_ipv4_falls_back_to_ipv6_and_refuses_unsafe_addresses() {
    let (_dir, v6_then_v4) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf 'fd7a:115c:a1e0::10\\n100.64.1.2\\n'\n")
            .unwrap();
    assert_eq!(
        v6_then_v4.tailscale().unwrap().bind_ip().unwrap(),
        IpAddr::V4(Ipv4Addr::new(100, 64, 1, 2))
    );

    let (_dir, v6_only) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf 'fd7a:115c:a1e0::42\\n'\n").unwrap();
    assert_eq!(
        v6_only.tailscale().unwrap().bind_ip().unwrap(),
        IpAddr::V6("fd7a:115c:a1e0::42".parse::<Ipv6Addr>().unwrap())
    );

    for forbidden in ["0.0.0.0", "::", "127.0.0.1", "::1", "224.0.0.1"] {
        let script = format!("#!/bin/sh\nprintf '{forbidden}\\n'\n");
        let (_dir, tools) = tools_with_fake_tailscale(&script).unwrap();
        assert!(
            matches!(
                tools.tailscale().unwrap().bind_ip(),
                Err(ToolError::Output { .. })
            ),
            "should refuse bind_ip {forbidden}"
        );
    }
}

#[test]
fn status_parses_self_peers_users_and_sorts_peers_deterministically() {
    let (_dir, tools) = tools_with_fake_tailscale(STATUS_FIXTURE_SCRIPT).unwrap();

    let status = tools.tailscale().unwrap().status().unwrap();
    assert!(status.is_running());
    assert_eq!(status.version.as_deref(), Some("1.104.7-test"));
    assert_eq!(status.backend_state, TailscaleBackendState::Running);
    assert_eq!(status.magic_dns_suffix.as_deref(), Some("tail1234.ts.net"));
    assert_eq!(
        status.tailnet,
        Some(TailscaleTailnet {
            name: "example.com".to_owned(),
            magic_dns_suffix: Some("tail1234.ts.net".to_owned()),
            magic_dns_enabled: true,
        })
    );
    assert_eq!(
        status.self_bind_ip(),
        Some(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)))
    );

    let self_node = status.self_node.as_ref().unwrap();
    assert_eq!(self_node.id, "node-self");
    assert_eq!(
        self_node.dns_name.as_deref(),
        Some("macbook.tail1234.ts.net")
    );
    assert_eq!(self_node.short_name(), "macbook");
    assert_eq!(self_node.last_seen, None);
    assert_eq!(
        self_node.user,
        Some(TailscaleUser {
            id: 42,
            login_name: Some("alice@example.com".to_owned()),
            display_name: Some("Alice".to_owned()),
        })
    );

    // Online peers first (beta, studio), then offline peer (alpha).
    let ids: Vec<&str> = status.peers.iter().map(|peer| peer.id.as_str()).collect();
    assert_eq!(ids, vec!["node-beta", "node-studio", "node-z"]);

    let online_ids: Vec<&str> = status.online_peers().map(|peer| peer.id.as_str()).collect();
    assert_eq!(online_ids, vec!["node-beta", "node-studio"]);

    let beta = &status.peers[0];
    assert_eq!(beta.dns_name, None);
    assert_eq!(beta.short_name(), "Beta-Box");
    assert_eq!(beta.ipv4(), None);
    assert_eq!(
        beta.preferred_ip(),
        Some(IpAddr::V6("fd7a:115c:a1e0::9".parse::<Ipv6Addr>().unwrap()))
    );
    assert_eq!(
        beta.user,
        Some(TailscaleUser {
            id: 99,
            login_name: Some("bob@example.com".to_owned()),
            display_name: None,
        })
    );

    let studio = &status.peers[1];
    assert_eq!(studio.short_name(), "studio");
    assert_eq!(studio.ipv4(), Some(Ipv4Addr::new(100, 64, 0, 2)));
    assert_eq!(studio.tags, vec!["tag:dev"]);

    let alpha = &status.peers[2];
    assert_eq!(alpha.last_seen.as_deref(), Some("2026-12-18T20:00:00Z"));
}

#[test]
fn status_handles_go_null_fields_stopped_state_and_unknown_backend_state() {
    let (_dir, stopped_tools) = tools_with_fake_tailscale(
        r#"#!/bin/sh
cat <<'EOF'
{
  "BackendState": "Stopped",
  "TailscaleIPs": null,
  "Self": null,
  "Peer": null,
  "User": null,
  "Health": ["Tailscale is stopped."],
  "CurrentTailnet": null
}
EOF
"#,
    )
    .unwrap();
    let stopped = stopped_tools.tailscale().unwrap().status().unwrap();
    assert!(!stopped.is_running());
    assert_eq!(stopped.backend_state, TailscaleBackendState::Stopped);
    assert_eq!(stopped.health, vec!["Tailscale is stopped."]);
    assert!(stopped.self_node.is_none());
    assert!(stopped.peers.is_empty());
    assert!(stopped.tailscale_ips.is_empty());
    assert_eq!(stopped.self_bind_ip(), None);

    let (_dir, future_tools) = tools_with_fake_tailscale(
        r#"#!/bin/sh
printf '{"BackendState":"FutureState","Health":null}\n'
"#,
    )
    .unwrap();
    let future = future_tools.tailscale().unwrap().status().unwrap();
    assert_eq!(
        future.backend_state,
        TailscaleBackendState::Other {
            state: "FutureState".to_owned()
        }
    );
}

#[test]
fn status_reports_daemon_errors_and_malformed_json() {
    let (_dir, down_tools) = tools_with_fake_tailscale(
        "#!/bin/sh\necho 'failed to connect to local tailscaled' >&2\nexit 1\n",
    )
    .unwrap();
    let err = down_tools.tailscale().unwrap().status().unwrap_err();
    let ToolError::Failed { stderr, .. } = err else {
        panic!("expected ToolError::Failed, got {err:?}");
    };
    assert!(stderr.contains("local tailscaled"), "{stderr}");

    let (_dir, bad_json) = tools_with_fake_tailscale("#!/bin/sh\nprintf '{not json'\n").unwrap();
    assert!(matches!(
        bad_json.tailscale().unwrap().status(),
        Err(ToolError::Output { .. })
    ));
}

#[test]
fn whois_and_whois_socket_parse_node_and_user_and_format_ipv4_and_ipv6() {
    let (_dir, tools) = tools_with_fake_tailscale(WHOIS_FIXTURE_SCRIPT).unwrap();

    let ts = tools.tailscale().unwrap();

    let by_ip = ts.whois(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2))).unwrap();
    assert_eq!(by_ip.node_id, "nStudio123");
    assert_eq!(by_ip.name.as_deref(), Some("studio.tail1234.ts.net"));
    assert_eq!(by_ip.computed_name.as_deref(), Some("studio"));
    assert_eq!(by_ip.hostname.as_deref(), Some("Mac-Studio"));
    assert_eq!(by_ip.os.as_deref(), Some("macOS"));
    assert_eq!(by_ip.display_name(), Some("studio"));
    assert_eq!(
        by_ip.addresses,
        vec![
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2)),
            IpAddr::V6("fd7a:115c:a1e0::2".parse::<Ipv6Addr>().unwrap()),
        ]
    );
    assert_eq!(by_ip.tags, vec!["tag:workstation"]);
    assert!(by_ip.machine_authorized);
    assert_eq!(
        by_ip.user,
        Some(TailscaleUser {
            id: 42,
            login_name: Some("alice@example.com".to_owned()),
            display_name: Some("Alice".to_owned()),
        })
    );

    let by_v6_socket = ts
        .whois_socket(SocketAddr::new(
            IpAddr::V6("fd7a:115c:a1e0::2".parse::<Ipv6Addr>().unwrap()),
            41641,
        ))
        .unwrap();
    assert_eq!(by_v6_socket, by_ip);

    let fallback = ts
        .whois_socket(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 99)),
            5555,
        ))
        .unwrap();
    assert_eq!(fallback.node_id, "777");
    assert_eq!(fallback.display_name(), Some("fallback-host"));
    assert!(!fallback.machine_authorized);
    assert_eq!(fallback.user, None);

    let missing = ts
        .whois(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)))
        .unwrap_err();
    assert!(matches!(missing, ToolError::Failed { .. }));
}

#[test]
fn whois_rejects_missing_node_and_respects_timeout() {
    let (_dir, null_node) =
        tools_with_fake_tailscale("#!/bin/sh\nprintf '{\"Node\":null}'\n").unwrap();
    assert!(matches!(
        null_node
            .tailscale()
            .unwrap()
            .whois(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2))),
        Err(ToolError::Output { .. })
    ));

    let (_dir, hanging) = tools_with_fake_tailscale("#!/bin/sh\nsleep 2\n").unwrap();
    let err = hanging
        .tailscale()
        .unwrap()
        .with_timeout(Duration::from_millis(50))
        .status()
        .unwrap_err();
    assert!(matches!(err, ToolError::Timeout { .. }), "{err:?}");
}
