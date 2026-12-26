use super::*;
use mergetray_core::ids::DeviceId;
use mergetray_core::remote_access::{
    DEFAULT_REMOTE_ACCESS_PORT, MAX_PAIRING_ATTEMPTS, PAIRING_CODE_TTL_MS, RemoteAccessConfig,
};

fn enable_host(core: &Core) {
    let _outcome = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: true,
                port: None,
            },
        )
        .unwrap();
}

fn create_code(core: &Core) -> (String, Timestamp, Timestamp) {
    let ActionOutcome::PairingCodeCreated {
        code,
        created_at,
        expires_at,
    } = core
        .dispatch(Actor::Human, Action::CreatePairingCode)
        .unwrap()
    else {
        panic!("expected PairingCodeCreated");
    };
    (code, created_at, expires_at)
}

#[test]
fn host_config_is_off_by_default_persists_validates_port_and_clears_pairing_code_when_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(10_000)));

    let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();
    let initial = core.remote_access_state().unwrap();
    assert_eq!(
        initial.config,
        RemoteAccessConfig {
            enabled: false,
            port: DEFAULT_REMOTE_ACCESS_PORT,
            updated_at: Timestamp::from_millis(0),
        }
    );
    assert!(initial.active_pairing_code.is_none());
    assert!(initial.paired_devices.is_empty());
    assert!(initial.remote_hosts.is_empty());

    assert!(matches!(
        core.dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: true,
                port: Some(0),
            },
        ),
        Err(CoreError::Invalid(_))
    ));

    let outcome = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: true,
                port: Some(48_100),
            },
        )
        .unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::RemoteAccessConfigSaved {
            config: RemoteAccessConfig {
                enabled: true,
                port: 48_100,
                updated_at: Timestamp::from_millis(10_000),
            },
        }
    );

    let (pairing_code, ..) = create_code(&core);
    let _grant = core
        .redeem_pairing_code(&pairing_code, DeviceId::generate(), "MacBook Air")
        .unwrap();
    let _code2 = create_code(&core);
    assert!(core.active_pairing_code().unwrap().is_some());

    clock.advance_millis(5_000);
    let outcome = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: false,
                port: None,
            },
        )
        .unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::RemoteAccessConfigSaved {
            config: RemoteAccessConfig {
                enabled: false,
                port: 48_100,
                updated_at: Timestamp::from_millis(15_000),
            },
        }
    );
    assert!(core.active_pairing_code().unwrap().is_none());
    assert_eq!(core.list_paired_devices().unwrap().len(), 1);
    drop(core);

    let reopened = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    let state = reopened.remote_access_state().unwrap();
    assert!(!state.config.enabled);
    assert_eq!(state.config.port, 48_100);
    assert!(state.active_pairing_code.is_none());
    assert_eq!(state.paired_devices.len(), 1);
    reopened.shutdown();
}

#[test]
fn pairing_code_redaction_replacement_cancellation_and_normalization() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(50_000)));
    let core = Core::open(&path, deps(github, clock, dir.path())).unwrap();

    assert!(matches!(
        core.dispatch(Actor::Human, Action::CreatePairingCode),
        Err(CoreError::Invalid(_))
    ));
    enable_host(&core);

    let (first_code, created_at, expires_at) = create_code(&core);
    assert_eq!(first_code.len(), 9);
    assert_eq!(first_code.as_bytes().get(4), Some(&b'-'));
    assert_eq!(created_at, Timestamp::from_millis(50_000));
    assert_eq!(
        expires_at,
        Timestamp::from_millis(50_000 + PAIRING_CODE_TTL_MS)
    );
    let active = core.active_pairing_code().unwrap().unwrap();
    assert_eq!(active.created_at, created_at);
    assert_eq!(active.expires_at, expires_at);

    // Action log redacts the plaintext code.
    let action_log = core.action_log(50).unwrap();
    let serialized_log = serde_json::to_string(&action_log).unwrap();
    assert!(!serialized_log.contains(&first_code));
    assert!(!serialized_log.contains(&first_code.replace('-', "")));
    let create_record = action_log
        .iter()
        .find(|entry| entry.kind == "create_pairing_code")
        .unwrap();
    assert_eq!(
        create_record
            .outcome
            .as_ref()
            .and_then(|value| value.get("code"))
            .and_then(serde_json::Value::as_str),
        Some("[redacted]")
    );

    // Generating a new code invalidates the first; cancel clears it idempotently.
    let (second_code, ..) = create_code(&core);
    assert_ne!(first_code, second_code);
    assert!(matches!(
        core.redeem_pairing_code(&first_code, DeviceId::generate(), "Laptop"),
        Err(CoreError::Invalid(_))
    ));
    assert_eq!(
        core.dispatch(Actor::Human, Action::CancelPairingCode)
            .unwrap(),
        ActionOutcome::PairingCodeCancelled
    );
    assert!(core.active_pairing_code().unwrap().is_none());
    assert_eq!(
        core.dispatch(Actor::Human, Action::CancelPairingCode)
            .unwrap(),
        ActionOutcome::PairingCodeCancelled
    );
    assert!(matches!(
        core.redeem_pairing_code(&second_code, DeviceId::generate(), "Laptop"),
        Err(CoreError::Invalid(_))
    ));

    // Self-pairing and invalid names fail without burning the active code.
    let (live_code, ..) = create_code(&core);
    assert!(matches!(
        core.redeem_pairing_code(&live_code, core.device_id(), "Self"),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        core.redeem_pairing_code(&live_code, DeviceId::generate(), "   "),
        Err(CoreError::Invalid(_))
    ));
    assert!(core.active_pairing_code().unwrap().is_some());

    // Normalized input redeems once only; Debug redacts the bearer token.
    let normalized = format!("  {}  ", live_code.to_lowercase().replace('-', " "));
    let client_id = DeviceId::generate();
    let grant = core
        .redeem_pairing_code(&normalized, client_id, "  Field Laptop  ")
        .unwrap();
    assert_eq!(grant.device.device_id, client_id);
    assert_eq!(grant.device.name, "Field Laptop");
    assert!(grant.token.len() >= 32);
    assert!(!format!("{grant:?}").contains(&grant.token));
    assert!(core.active_pairing_code().unwrap().is_none());
    assert!(matches!(
        core.redeem_pairing_code(&live_code, DeviceId::generate(), "Second Client"),
        Err(CoreError::Invalid(_))
    ));
    core.shutdown();
}

#[test]
fn pairing_code_expires_and_burns_after_too_many_failed_attempts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(50_000)));
    let core = Core::open(&path, deps(github, clock.clone(), dir.path())).unwrap();
    enable_host(&core);

    let (burned_code, ..) = create_code(&core);
    for _ in 0..MAX_PAIRING_ATTEMPTS {
        assert!(matches!(
            core.redeem_pairing_code("2222-2222", DeviceId::generate(), "Attacker"),
            Err(CoreError::Invalid(_))
        ));
    }
    assert!(core.active_pairing_code().unwrap().is_none());
    assert!(matches!(
        core.redeem_pairing_code(&burned_code, DeviceId::generate(), "Laptop"),
        Err(CoreError::Invalid(_))
    ));

    let (expired_code, ..) = create_code(&core);
    clock.advance_millis(PAIRING_CODE_TTL_MS);
    assert!(core.active_pairing_code().unwrap().is_none());
    assert!(matches!(
        core.redeem_pairing_code(&expired_code, DeviceId::generate(), "Laptop"),
        Err(CoreError::Invalid(_))
    ));
    core.shutdown();
}

#[test]
fn paired_device_token_auth_respects_hash_and_host_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));
    let core = Core::open(&path, deps(github, clock.clone(), dir.path())).unwrap();
    enable_host(&core);

    let (pairing_code, ..) = create_code(&core);
    let client_a = DeviceId::generate();
    let grant_a = core
        .redeem_pairing_code(&pairing_code, client_a, "MacBook Pro")
        .unwrap();

    // Only the token hash is stored in SQLite.
    let raw_conn = rusqlite::Connection::open(&path).unwrap();
    let stored_hash: String = raw_conn
        .query_row(
            "SELECT token_hash FROM remote_paired_devices WHERE device_id = ?1",
            [client_a],
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(stored_hash, grant_a.token);
    assert_eq!(stored_hash.len(), 64);

    // Valid token authenticates and updates last_seen_at + observed name.
    clock.advance_millis(60_000);
    let authed = core
        .authenticate_remote_device(client_a, &grant_a.token, Some("Work MacBook"))
        .unwrap();
    assert_eq!(authed.name, "Work MacBook");
    assert_eq!(authed.last_seen_at, Some(Timestamp::from_millis(61_000)));

    // Wrong token, mismatched device ID, and disabled host are rejected.
    assert!(matches!(
        core.authenticate_remote_device(client_a, "wrong-token", None),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        core.authenticate_remote_device(DeviceId::generate(), &grant_a.token, None),
        Err(CoreError::Invalid(_))
    ));
    let _disabled = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: false,
                port: None,
            },
        )
        .unwrap();
    assert!(matches!(
        core.authenticate_remote_device(client_a, &grant_a.token, None),
        Err(CoreError::Invalid(_))
    ));
    enable_host(&core);
    assert!(
        core.authenticate_remote_device(client_a, &grant_a.token, None)
            .is_ok()
    );
    core.shutdown();
}

#[test]
fn paired_device_revocation_wipes_hash_rejects_old_token_and_allows_re_pairing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));
    let core = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    enable_host(&core);

    let (pairing_code, ..) = create_code(&core);
    let client_a = DeviceId::generate();
    let grant_a = core
        .redeem_pairing_code(&pairing_code, client_a, "Work MacBook")
        .unwrap();

    assert!(matches!(
        core.dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: DeviceId::generate(),
            },
        ),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        core.dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: client_a,
            },
        )
        .unwrap(),
        ActionOutcome::PairedDeviceRevoked { device } if device.device_id == client_a
    ));
    assert!(core.list_paired_devices().unwrap().is_empty());

    let raw_conn = rusqlite::Connection::open(&path).unwrap();
    let cleared_hash: Option<String> = raw_conn
        .query_row(
            "SELECT token_hash FROM remote_paired_devices WHERE device_id = ?1",
            [client_a],
            |row| row.get(0),
        )
        .unwrap();
    assert!(cleared_hash.is_none());
    assert!(matches!(
        core.authenticate_remote_device(client_a, &grant_a.token, None),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        core.dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: client_a,
            },
        ),
        Err(CoreError::Invalid(_))
    ));

    // Re-pairing issues a fresh token; the old token remains rejected.
    let (pairing_code_2, ..) = create_code(&core);
    let grant_a2 = core
        .redeem_pairing_code(&pairing_code_2, client_a, "Work MacBook")
        .unwrap();
    assert_ne!(grant_a2.token, grant_a.token);
    assert_eq!(core.list_paired_devices().unwrap().len(), 1);
    assert!(matches!(
        core.authenticate_remote_device(client_a, &grant_a.token, None),
        Err(CoreError::Invalid(_))
    ));
    assert!(
        core.authenticate_remote_device(client_a, &grant_a2.token, None)
            .is_ok()
    );
    core.shutdown();
}

#[test]
fn save_remote_host_validates_device_token_and_host_port() {
    let h = harness();
    let host_id = DeviceId::generate();
    let secret = "super-secret-bearer-token-value-1234567890";

    assert!(matches!(
        h.dispatch(Action::SaveRemoteHost {
            device_id: h.core.device_id(),
            name: "Self".to_owned(),
            address: None,
            tailscale_node_id: None,
            token: Some(secret.to_owned()),
        }),
        Err(CoreError::Invalid(_))
    ));
    assert!(matches!(
        h.dispatch(Action::SaveRemoteHost {
            device_id: host_id,
            name: "Studio".to_owned(),
            address: None,
            tailscale_node_id: None,
            token: None,
        }),
        Err(CoreError::Invalid(_))
    ));
    for bad_addr in [
        "",
        "   ",
        "studio",
        "studio:0",
        "studio:+47323",
        "studio:99999",
        ":47323",
        "ws://studio:47323",
        "studio:47323/ws",
        "user@studio:47323",
        "::1:47323",
        "[not-ipv6]:47323",
        "bad host:47323",
    ] {
        assert!(
            matches!(
                h.dispatch(Action::SaveRemoteHost {
                    device_id: host_id,
                    name: "Studio".to_owned(),
                    address: Some(bad_addr.to_owned()),
                    tailscale_node_id: None,
                    token: Some(secret.to_owned()),
                }),
                Err(CoreError::Invalid(_))
            ),
            "expected invalid address for {bad_addr:?}"
        );
    }
}

fn save_host(
    core: &Core,
    device_id: DeviceId,
    name: &str,
    address: Option<&str>,
    tailscale_node_id: Option<&str>,
    token: Option<&str>,
) -> mergetray_core::remote_access::RemoteHost {
    let ActionOutcome::RemoteHostSaved { host } = core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id,
                name: name.to_owned(),
                address: address.map(str::to_owned),
                tailscale_node_id: tailscale_node_id.map(str::to_owned),
                token: token.map(str::to_owned),
            },
        )
        .unwrap()
    else {
        panic!("expected RemoteHostSaved");
    };
    host
}

#[test]
fn saved_remote_hosts_persist_rotate_keep_tokens_private_and_redact_action_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(5_000)));
    let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();

    let host_a = DeviceId::generate();
    let host_b = DeviceId::generate();
    let secret_token = "super-secret-bearer-token-value-1234567890";

    let host = save_host(
        &core,
        host_a,
        "  Mac Studio  ",
        None,
        Some("node-studio-1"),
        Some(secret_token),
    );
    assert_eq!(host.name, "Mac Studio");
    assert_eq!(host.address, None);
    assert_eq!(host.tailscale_node_id.as_deref(), Some("node-studio-1"));
    let _host_b = save_host(
        &core,
        host_b,
        "Linux Box",
        Some("[fd7a:115c:a1e0::1]:47323"),
        None,
        Some("another-secret-token-for-linux-box-9999"),
    );

    // Update address without token -> preserves token and paired_at.
    clock.advance_millis(30_000);
    let updated = save_host(
        &core,
        host_a,
        "Mac Studio",
        Some("127.0.0.1:47323"),
        Some("node-studio-1"),
        None,
    );
    assert_eq!(updated.address.as_deref(), Some("127.0.0.1:47323"));
    assert_eq!(updated.paired_at, Timestamp::from_millis(5_000));
    let creds = core.remote_host_credentials(host_a).unwrap().unwrap();
    assert_eq!(creds.token, secret_token);
    assert!(!format!("{creds:?}").contains(secret_token));

    // Connection observation updates last_connected_at and observed name.
    clock.advance_millis(10_000);
    let observed = core
        .record_remote_host_connected(host_a, Some("Studio M4"))
        .unwrap()
        .unwrap();
    assert_eq!(observed.name, "Studio M4");
    assert_eq!(
        observed.last_connected_at,
        Some(Timestamp::from_millis(45_000))
    );

    // Public state and action log never expose bearer tokens.
    let state_json = serde_json::to_string(&core.remote_access_state().unwrap()).unwrap();
    let log_json = serde_json::to_string(&core.action_log(100).unwrap()).unwrap();
    assert!(!state_json.contains(secret_token));
    assert!(!log_json.contains(secret_token));

    // Rotate bearer token and verify persistence across reopen + removal.
    let rotated_token = "rotated-bearer-token-value-0987654321";
    clock.advance_millis(15_000);
    let _rotated = save_host(
        &core,
        host_a,
        "Studio M4",
        Some("studio.tailnet.ts.net:47323"),
        None,
        Some(rotated_token),
    );
    drop(core);

    let reopened = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    assert_eq!(reopened.list_remote_hosts().unwrap().len(), 2);
    assert_eq!(reopened.list_remote_host_credentials().unwrap().len(), 2);
    assert_eq!(
        reopened
            .remote_host_credentials(host_a)
            .unwrap()
            .unwrap()
            .token,
        rotated_token
    );
    assert_eq!(
        reopened
            .dispatch(Actor::Human, Action::RemoveRemoteHost { device_id: host_a })
            .unwrap(),
        ActionOutcome::RemoteHostRemoved { device_id: host_a }
    );
    assert!(reopened.remote_host_credentials(host_a).unwrap().is_none());
    assert!(matches!(
        reopened.dispatch(Actor::Human, Action::RemoveRemoteHost { device_id: host_a }),
        Err(CoreError::NotFound { .. })
    ));
    reopened.shutdown();
}

#[test]
fn remote_access_actions_enforce_human_only_policy() {
    let h = harness();
    let stream_id = h.create("Policy stream", None, None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            stream_id,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            prompt: "reply ok".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };

    let non_human_actors = [
        Actor::Automation,
        Actor::Sync,
        Actor::Hook,
        Actor::Agent {
            session_id: session.id,
        },
        Actor::External {
            trigger_id: mergetray_core::ids::TriggerId::generate(),
            source_id: mergetray_core::ids::TriggerSourceId::generate(),
        },
        Actor::Source {
            trigger_id: mergetray_core::ids::TriggerId::generate(),
            source_id: mergetray_core::ids::TriggerSourceId::generate(),
        },
    ];

    let actions = [
        Action::SetRemoteAccessConfig {
            enabled: true,
            port: None,
        },
        Action::CreatePairingCode,
        Action::CancelPairingCode,
        Action::RevokePairedDevice {
            device_id: DeviceId::generate(),
        },
        Action::SaveRemoteHost {
            device_id: DeviceId::generate(),
            name: "Studio".to_owned(),
            address: None,
            tailscale_node_id: None,
            token: Some("secret-token-value-1234567890".to_owned()),
        },
        Action::RemoveRemoteHost {
            device_id: DeviceId::generate(),
        },
    ];

    for actor in non_human_actors {
        for action in &actions {
            let err = h.core.dispatch(actor, action.clone()).unwrap_err();
            assert!(
                matches!(err, CoreError::Invalid(_)),
                "expected policy denial for actor {actor:?} and action {action:?}, got {err:?}"
            );
        }
    }
}

fn open_core_with_fake_tailscale(script: Option<&str>) -> (TempDir, Core) {
    use mergetray_core::test_support::write_executable;
    use mergetray_core::tools::env::{PathSource, ToolPaths};

    let dir = tempfile::tempdir().unwrap();
    let path_env = if let Some(body) = script {
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        write_executable(&bin.join("tailscale"), body).unwrap();
        format!("{}:/usr/bin:/bin", bin.display())
    } else {
        let empty = dir.path().join("empty-bin");
        std::fs::create_dir_all(&empty).unwrap();
        empty.display().to_string()
    };
    let tools = ToolPaths::from_path_env(&path_env, PathSource::Fallback, None);
    let core = Core::open_in_memory(CoreDeps::system(tools, dir.path().join("wt"))).unwrap();
    (dir, core)
}

#[test]
fn tailscale_discovery_reports_running_peers() {
    use mergetray_core::remote_access::{DiscoveredTailscalePeer, TailscaleDiscovery};

    let (_dir, core) = open_core_with_fake_tailscale(Some(
        r#"#!/bin/sh
cat <<'EOF'
{
  "Version": "1.104.7",
  "BackendState": "Running",
  "TailscaleIPs": ["100.64.0.1", "fd7a:115c:a1e0::1"],
  "Health": ["Some warning"],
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
    "TailscaleIPs": ["100.64.0.1"],
    "Online": true,
    "Active": false
  },
  "Peer": {
    "nodekey:offline": {
      "ID": "node-off",
      "PublicKey": "nodekey:offline",
      "HostName": "Alpha-Box",
      "DNSName": "alpha.tail1234.ts.net.",
      "OS": "linux",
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
      "TailscaleIPs": ["100.64.0.2", "fd7a:115c:a1e0::2"],
      "Online": true,
      "Active": true,
      "LastSeen": "0001-01-01T00:00:00Z"
    }
  }
}
EOF
"#,
    ));
    assert_eq!(
        core.tailscale_discovery(),
        TailscaleDiscovery::Running {
            tailnet_name: Some("example.com".to_owned()),
            self_name: Some("macbook".to_owned()),
            self_ip: Some("100.64.0.1".to_owned()),
            health: vec!["Some warning".to_owned()],
            peers: vec![
                DiscoveredTailscalePeer {
                    node_id: "node-studio".to_owned(),
                    name: "studio".to_owned(),
                    host_name: "Mac-Studio".to_owned(),
                    dns_name: Some("studio.tail1234.ts.net".to_owned()),
                    os: Some("macOS".to_owned()),
                    ip: Some("100.64.0.2".to_owned()),
                    online: true,
                    active: true,
                    last_seen: None,
                },
                DiscoveredTailscalePeer {
                    node_id: "node-off".to_owned(),
                    name: "alpha".to_owned(),
                    host_name: "Alpha-Box".to_owned(),
                    dns_name: Some("alpha.tail1234.ts.net".to_owned()),
                    os: Some("linux".to_owned()),
                    ip: Some("100.64.0.3".to_owned()),
                    online: false,
                    active: false,
                    last_seen: Some("2026-12-18T20:00:00Z".to_owned()),
                },
            ],
        }
    );
    core.shutdown();
}

#[test]
fn tailscale_discovery_reports_missing_not_running_and_errors() {
    use mergetray_core::remote_access::TailscaleDiscovery;

    let (_dir_missing, core_missing) = open_core_with_fake_tailscale(None);
    assert_eq!(
        core_missing.tailscale_discovery(),
        TailscaleDiscovery::NotInstalled
    );
    core_missing.shutdown();

    let (_dir_login, core_login) = open_core_with_fake_tailscale(Some(
        r#"#!/bin/sh
echo '{"BackendState":"NeedsLogin","Health":[],"TailscaleIPs":[],"Peer":{}}'
"#,
    ));
    assert!(matches!(
        core_login.tailscale_discovery(),
        TailscaleDiscovery::NotRunning { backend_state, .. } if backend_state == "NeedsLogin"
    ));
    core_login.shutdown();

    let (_dir_err, core_err) = open_core_with_fake_tailscale(Some(
        "#!/bin/sh\necho 'tailscaled is not running' >&2\nexit 1\n",
    ));
    assert!(matches!(
        core_err.tailscale_discovery(),
        TailscaleDiscovery::Error { message } if message.contains("tailscaled is not running")
    ));
    core_err.shutdown();
}
