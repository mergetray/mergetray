//! Client-side remote access WebSocket client and connection manager tests,
//! exercised end-to-end against real [`RemoteHost`] listeners.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::unix::fs::PermissionsExt as _;
use std::sync::mpsc;

use mergetray_core::device::DeviceIdentity;
use mergetray_core::ids::{DeviceId, SessionId, TerminalId};
use mergetray_core::remote::client::{
    ClientOptions, RemoteClient, RemoteClientError, RemoteClientIdentity, RemoteClientNotice,
    RemoteDisconnect,
};
use mergetray_core::remote::host::RemoteHost;
use mergetray_core::remote::manager::{
    RemoteClientManager, RemoteConnectionErrorCode, RemoteConnectionState, RemoteManagerEvent,
    RemoteManagerOptions, RemotePairTarget,
};
use mergetray_core::remote::protocol::{DisconnectCode, HelloErrorCode};
use mergetray_core::request::{Request, Response};
use mergetray_core::sessions::{SessionEvent, SessionState};

use super::*;

fn open_core(dir: &Path, name: &str, app_version: Option<&str>) -> Arc<Core> {
    let mut core_deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir,
    );
    core_deps.default_device_name = Some(name.to_owned());
    if let Some(version) = app_version {
        version.clone_into(&mut core_deps.app_version);
    }
    Arc::new(Core::open(&dir.join(format!("{name}.sqlite")), core_deps).unwrap())
}

fn open_core_with_tailscale(dir: &Path, name: &str, tailscale_path: PathBuf) -> Arc<Core> {
    let mut core_deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir,
    );
    core_deps.default_device_name = Some(name.to_owned());
    core_deps.tools.tailscale = Some(tailscale_path);
    Arc::new(Core::open(&dir.join(format!("{name}.sqlite")), core_deps).unwrap())
}

fn enable_host(core: &Core) {
    let _saved = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: true,
                port: None,
            },
        )
        .unwrap();
}

fn create_pairing_code(core: &Core) -> String {
    let ActionOutcome::PairingCodeCreated { code, .. } = core
        .dispatch(Actor::Human, Action::CreatePairingCode)
        .unwrap()
    else {
        panic!("expected PairingCodeCreated");
    };
    code
}

fn start_host(core: &Arc<Core>) -> RemoteHost {
    enable_host(core);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    RemoteHost::serve_listener(Arc::clone(core), listener).unwrap()
}

fn start_host_on(core: &Arc<Core>, addr: SocketAddr) -> RemoteHost {
    enable_host(core);
    let listener = TcpListener::bind(addr).unwrap();
    RemoteHost::serve_listener(Arc::clone(core), listener).unwrap()
}

fn fast_client_options() -> ClientOptions {
    ClientOptions {
        connect_timeout: Duration::from_secs(2),
        handshake_timeout: Duration::from_secs(3),
        request_timeout: Duration::from_secs(5),
        keepalive_interval: Duration::from_secs(30),
        keepalive_timeout: Duration::from_secs(5),
    }
}

fn fast_manager_options(default_tailscale_port: u16) -> RemoteManagerOptions {
    RemoteManagerOptions {
        client: fast_client_options(),
        default_tailscale_port,
        reconnect_grace_period: Duration::from_millis(350),
        grace_retry_interval: Duration::from_millis(30),
        initial_retry_delay: Duration::from_millis(40),
        max_retry_delay: Duration::from_millis(120),
        reconcile_poll_interval: Duration::from_secs(10),
    }
}

fn client_identity(core: &Core) -> RemoteClientIdentity {
    let id = core.device_identity().unwrap();
    RemoteClientIdentity {
        device_id: id.id,
        device_name: id.name,
        app_version: core.app_version().to_owned(),
    }
}

fn create_stream_action(title: &str) -> Action {
    Action::CreateStream {
        title: title.to_owned(),
        intent: String::new(),
        repository_id: None,
        parent_id: None,
        source: None,
        kind: None,
        local_checkout: false,
    }
}

fn write_fake_tailscale(dir: &Path, name: &str, body: &str) -> PathBuf {
    let script = dir.join(name);
    std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    predicate()
}

fn wait_for_state(
    manager: &RemoteClientManager,
    host_id: DeviceId,
    mut matches_state: impl FnMut(&RemoteConnectionState) -> bool,
) -> bool {
    wait_until(Duration::from_secs(3), || {
        manager
            .connection_status(host_id)
            .unwrap()
            .is_some_and(|status| matches_state(&status.state))
    })
}

fn assert_pair_hello_error(
    addr: &str,
    identity: &RemoteClientIdentity,
    code: &str,
    expected: HelloErrorCode,
) {
    let err = RemoteClient::pair(
        addr,
        identity,
        code,
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap_err();
    assert!(
        matches!(err, RemoteClientError::HelloRejected { code, .. } if code == expected),
        "expected {expected:?}, got {err:?}"
    );
}

#[test]
fn client_handshake_rejects_bad_code_version_mismatch_self_and_host_mismatch() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let addr = host.address().to_string();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let identity = client_identity(&client_core);

    let _code = create_pairing_code(&host_core);
    assert_pair_hello_error(&addr, &identity, "ZZZZ-ZZZZ", HelloErrorCode::PairingFailed);

    let wrong_version = RemoteClientIdentity {
        app_version: "99.0.0".to_owned(),
        ..identity.clone()
    };
    assert_pair_hello_error(
        &addr,
        &wrong_version,
        &create_pairing_code(&host_core),
        HelloErrorCode::VersionMismatch,
    );

    let self_identity = client_identity(&host_core);
    let err = RemoteClient::pair(
        &addr,
        &self_identity,
        &create_pairing_code(&host_core),
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RemoteClientError::HelloRejected {
            code: HelloErrorCode::PairingFailed,
            ..
        } | RemoteClientError::SelfConnection
    ));

    let (client, paired) = RemoteClient::pair(
        &addr,
        &identity,
        &create_pairing_code(&host_core),
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(paired.host, host_core.device_identity().unwrap());
    assert!(!paired.issued_token.is_empty());
    assert!(!format!("{paired:?}").contains(&paired.issued_token));
    client.close();

    // Expected host ID mismatch and invalid token are both rejected.
    let err = RemoteClient::connect_with_token(
        &addr,
        &identity,
        Some(DeviceId::generate()),
        &paired.issued_token,
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RemoteClientError::UnexpectedHostIdentity { .. }
    ));

    let err = RemoteClient::connect_with_token(
        &addr,
        &identity,
        Some(paired.host.id),
        "definitely-not-a-valid-token-value",
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        RemoteClientError::HelloRejected {
            code: HelloErrorCode::AuthFailed,
            ..
        }
    ));

    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn client_correlates_concurrent_requests_errors_token_auth_and_state_notices() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let addr = host.address().to_string();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let identity = client_identity(&client_core);

    let (notice_tx, notice_rx) = mpsc::channel();
    let (client, paired) = RemoteClient::pair(
        &addr,
        &identity,
        &create_pairing_code(&host_core),
        fast_client_options(),
        Arc::new(move |notice| {
            let _sent = notice_tx.send(notice);
        }),
    )
    .unwrap();

    // Correlated concurrent requests over the same WebSocket succeed and record actor_device_id.
    let client = Arc::new(client);
    let mut handles = Vec::new();
    for index in 0..4 {
        let client = Arc::clone(&client);
        handles.push(std::thread::spawn(move || {
            let response = client
                .request(Request::Dispatch {
                    action: Box::new(create_stream_action(&format!("Remote stream {index}"))),
                })
                .unwrap();
            match response {
                Response::ActionOutcome(outcome) => match *outcome {
                    ActionOutcome::StreamCreated { stream } => stream.id,
                    other => panic!("expected StreamCreated, got {other:?}"),
                },
                other => panic!("expected ActionOutcome, got {other:?}"),
            }
        }));
    }
    let created_ids: Vec<StreamId> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    assert_eq!(created_ids.len(), 4);

    let log = host_core.action_log(20).unwrap();
    let remote_actions: Vec<_> = log
        .iter()
        .filter(|entry| entry.actor_device_id == Some(identity.device_id))
        .collect();
    assert_eq!(remote_actions.len(), 4);

    let missing_err = client
        .request(Request::StreamDetailCached {
            stream_id: StreamId::generate(),
        })
        .unwrap_err();
    assert_eq!(missing_err.kind, ApiErrorKind::NotFound);

    let _local_stream = host_core
        .dispatch(Actor::Human, create_stream_action("Host-local stream"))
        .unwrap();
    let mut saw_state_changed = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(notice) = notice_rx.recv_timeout(Duration::from_millis(100))
            && matches!(notice, RemoteClientNotice::StateChanged)
        {
            saw_state_changed = true;
            break;
        }
    }
    assert!(saw_state_changed, "expected StateChanged notice from host");

    client.close();
    drop(client);

    // Token auth succeeds against the expected host identity.
    let (token_client, host_id, _connected_addr) = RemoteClient::connect_with_token(
        &addr,
        &identity,
        Some(paired.host.id),
        &paired.issued_token,
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(host_id, paired.host);
    match token_client.request(Request::ListStreams).unwrap() {
        Response::Streams(streams) => assert_eq!(streams.len(), 5),
        other => panic!("expected Streams, got {other:?}"),
    }
    token_client.close();

    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn manager_hides_brief_reconnect_blip_within_grace_period() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);

    let events = Arc::new(Mutex::new(Vec::<RemoteManagerEvent>::new()));
    let sink_events = Arc::clone(&events);
    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        }),
    )
    .unwrap();

    let status = manager
        .pair_host(
            RemotePairTarget::Address {
                address: host_addr.to_string(),
            },
            &create_pairing_code(&host_core),
        )
        .unwrap();
    assert_eq!(status.device_id, host_id);
    assert_eq!(status.name, "Studio");
    assert!(matches!(
        status.state,
        RemoteConnectionState::Connected { .. }
    ));
    assert_eq!(client_core.list_remote_hosts().unwrap().len(), 1);

    // Stop and restart immediately before the 350ms grace period expires.
    events.lock().unwrap().clear();
    drop(host);
    let host = start_host_on(&host_core, host_addr);

    assert!(
        wait_until(Duration::from_secs(3), || {
            let reconnected = events.lock().unwrap().iter().any(|event| {
                matches!(
                    event,
                    RemoteManagerEvent::ConnectionStatusChanged {
                        device_id,
                        state: RemoteConnectionState::Connected { .. },
                    } if *device_id == host_id
                )
            });
            reconnected
                && matches!(
                    manager.request(host_id, Request::DeviceIdentity),
                    Ok(Response::DeviceIdentity(id)) if id.id == host_id
                )
        }),
        "client should reconnect and serve live requests after brief blip"
    );
    let blip_states: Vec<_> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            RemoteManagerEvent::ConnectionStatusChanged { state, .. } => Some(state.clone()),
            _ => None,
        })
        .collect();
    assert!(
        !blip_states
            .iter()
            .any(|state| matches!(state, RemoteConnectionState::Offline { .. })),
        "brief blip should not mark host offline; observed states: {blip_states:?}"
    );

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

fn pair_by_address(manager: &RemoteClientManager, host_core: &Core, addr: SocketAddr) {
    let _paired = manager
        .pair_host(
            RemotePairTarget::Address {
                address: addr.to_string(),
            },
            &create_pairing_code(host_core),
        )
        .unwrap();
}

#[test]
fn manager_marks_host_offline_after_grace_serves_cache_and_clears_on_remove() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let _seed = host_core
        .dispatch(Actor::Human, create_stream_action("Studio stream 1"))
        .unwrap();
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();
    pair_by_address(&manager, &host_core, host_addr);

    // Populate in-memory streams & PR cache while connected.
    let Response::Streams(streams) = manager.request(host_id, Request::ListStreams).unwrap() else {
        panic!("expected Streams");
    };
    let stream_id = streams[0].stream.id;
    assert!(matches!(
        manager.request(host_id, Request::ListPullRequests).unwrap(),
        Response::PullRequests(prs) if prs.is_empty()
    ));
    assert!(
        manager
            .connection_status(host_id)
            .unwrap()
            .unwrap()
            .has_cached_streams
    );

    // Stop host longer than grace period -> Offline; cache serves lists, actions fail.
    drop(host);
    assert!(wait_for_state(&manager, host_id, |s| {
        matches!(s, RemoteConnectionState::Offline { .. })
    }));
    assert!(matches!(
        manager.request(host_id, Request::ListStreams).unwrap(),
        Response::Streams(s) if s.len() == 1 && s[0].stream.title == "Studio stream 1"
    ));
    assert!(matches!(
        manager.request(host_id, Request::ListPullRequests).unwrap(),
        Response::PullRequests(prs) if prs.is_empty()
    ));

    let action_err = manager
        .request(
            host_id,
            Request::Dispatch {
                action: Box::new(create_stream_action("Should fail offline")),
            },
        )
        .unwrap_err();
    assert_eq!(action_err.kind, ApiErrorKind::Tool);
    assert!(action_err.message.contains("Studio"));
    assert_eq!(
        manager
            .request(host_id, Request::StreamDetailCached { stream_id })
            .unwrap_err()
            .kind,
        ApiErrorKind::Tool
    );

    // Bring host back online -> automatic reconnect refreshes live list.
    let _second = host_core
        .dispatch(Actor::Human, create_stream_action("Studio stream 2"))
        .unwrap();
    let host = start_host_on(&host_core, host_addr);
    assert!(wait_for_state(&manager, host_id, |s| {
        matches!(s, RemoteConnectionState::Connected { .. })
    }));
    assert!(matches!(
        manager.request(host_id, Request::ListStreams).unwrap(),
        Response::Streams(streams) if streams.len() == 2
    ));

    // Removing the remote host via local Core disconnects it and clears its cache.
    let _removed = client_core
        .dispatch(
            Actor::Human,
            Action::RemoveRemoteHost { device_id: host_id },
        )
        .unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        manager.connection_status(host_id).unwrap().is_none()
    }));
    assert!(manager.cached_streams(host_id).is_none());
    assert_eq!(
        manager
            .request(host_id, Request::ListStreams)
            .unwrap_err()
            .kind,
        ApiErrorKind::NotFound
    );

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn manager_resolves_tailscale_peer_and_reports_offline_peer() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_port = host.address().port();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let fake_ts = write_fake_tailscale(
        client_dir.path(),
        "tailscale",
        r#"cat <<'EOF'
{
  "BackendState": "Running",
  "TailscaleIPs": ["100.64.0.2"],
  "Peer": {
    "nodekey:studio": {
      "ID": "node-studio-123",
      "HostName": "studio",
      "DNSName": "studio.tailnet.ts.net.",
      "TailscaleIPs": ["127.0.0.1"],
      "Online": true
    },
    "nodekey:asleep": {
      "ID": "node-asleep-456",
      "HostName": "asleep",
      "DNSName": "asleep.tailnet.ts.net.",
      "TailscaleIPs": ["100.64.0.99"],
      "Online": false
    }
  }
}
EOF"#,
    );
    let client_core = open_core_with_tailscale(client_dir.path(), "Laptop", fake_ts);
    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_port),
        Arc::new(|_| {}),
    )
    .unwrap();

    // Pairing with an offline Tailscale peer fails with a plain message.
    let offline_err = manager
        .pair_host(
            RemotePairTarget::TailscalePeer {
                node_id: "node-asleep-456".to_owned(),
                port: None,
            },
            "ABCD-EFGH",
        )
        .unwrap_err();
    assert!(
        offline_err.message.to_lowercase().contains("offline"),
        "expected offline peer message, got: {}",
        offline_err.message
    );

    // Pairing with the online Tailscale peer resolves 127.0.0.1:<host_port> and connects.
    let status = manager
        .pair_host(
            RemotePairTarget::TailscalePeer {
                node_id: "node-studio-123".to_owned(),
                port: None,
            },
            &create_pairing_code(&host_core),
        )
        .unwrap();
    assert_eq!(status.device_id, host_id);
    assert_eq!(status.tailscale_node_id.as_deref(), Some("node-studio-123"));
    assert_eq!(status.address, None);
    assert!(matches!(
        status.state,
        RemoteConnectionState::Connected { .. }
    ));

    // Verify requests work over the Tailscale-resolved connection.
    let Response::DeviceIdentity(DeviceIdentity { id, name }) =
        manager.request(host_id, Request::DeviceIdentity).unwrap()
    else {
        panic!("expected DeviceIdentity");
    };
    assert_eq!(id, host_id);
    assert_eq!(name, "Studio");

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn manager_stops_retrying_on_revocation_and_recovers_on_re_pair_or_connect() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let client_id = client_core.device_id();

    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();

    let _paired = manager
        .pair_host(
            RemotePairTarget::Address {
                address: host_addr.to_string(),
            },
            &create_pairing_code(&host_core),
        )
        .unwrap();

    // Revoking this client on the host immediately puts it into Error(Revoked)
    // without waiting out the grace period.
    let _revoked = host_core
        .dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: client_id,
            },
        )
        .unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || {
            matches!(
                manager.connection_status(host_id).unwrap().map(|s| s.state),
                Some(RemoteConnectionState::Error {
                    code: RemoteConnectionErrorCode::Revoked,
                    ..
                })
            )
        }),
        "revoked host should transition immediately to Error(Revoked)"
    );

    // Explicit connect_host with the revoked token returns an error and stays in Error(AuthFailed).
    let retry_err = manager.connect_host(host_id).unwrap_err();
    assert_eq!(retry_err.kind, ApiErrorKind::Invalid);

    // Re-pairing with a fresh code rotates the token and returns to Connected.
    let re_paired = manager
        .pair_host(
            RemotePairTarget::Address {
                address: host_addr.to_string(),
            },
            &create_pairing_code(&host_core),
        )
        .unwrap();
    assert!(matches!(
        re_paired.state,
        RemoteConnectionState::Connected { .. }
    ));

    // Explicit disconnect pauses auto-reconnect; explicit connect resumes it.
    let disconnected = manager.disconnect_host(host_id).unwrap();
    assert_eq!(disconnected.state, RemoteConnectionState::Disconnected);
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(
        manager.connection_status(host_id).unwrap().unwrap().state,
        RemoteConnectionState::Disconnected
    );

    let reconnected = manager.connect_host(host_id).unwrap();
    assert!(matches!(
        reconnected.state,
        RemoteConnectionState::Connected { .. }
    ));

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn manager_restores_remote_focus_and_forwards_git_changes_after_reconnect() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let ActionOutcome::StreamCreated { stream } = host_core
        .dispatch(Actor::Human, create_stream_action("Focused stream"))
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);

    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();
    let _paired = manager
        .pair_host(
            RemotePairTarget::Address {
                address: host_addr.to_string(),
            },
            &create_pairing_code(&host_core),
        )
        .unwrap();

    // Focus a stream on the remote host.
    let Response::Unit = manager
        .request(
            host_id,
            Request::FocusStream {
                stream_id: Some(stream.id),
            },
        )
        .unwrap()
    else {
        panic!("expected Unit");
    };
    assert!(host_core.focused_streams().contains(&stream.id));

    // Restart the host; once reconnected, focus should be restored automatically.
    drop(host);
    assert!(wait_until(Duration::from_secs(2), || {
        !host_core.focused_streams().contains(&stream.id)
    }));
    let host = start_host_on(&host_core, host_addr);
    assert!(
        wait_until(Duration::from_secs(3), || {
            host_core.focused_streams().contains(&stream.id)
        }),
        "remote focus should be re-applied after reconnect"
    );

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn client_disconnect_fails_in_flight_requests_and_reports_disconnect_notice() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let mut host = start_host(&host_core);
    let addr = host.address().to_string();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let identity = client_identity(&client_core);

    let (notice_tx, notice_rx) = mpsc::channel();
    let (client, _paired) = RemoteClient::pair(
        &addr,
        &identity,
        &create_pairing_code(&host_core),
        fast_client_options(),
        Arc::new(move |notice| {
            let _sent = notice_tx.send(notice);
        }),
    )
    .unwrap();

    assert_eq!(client.close_reason(), None);
    host.stop_with(DisconnectCode::HostDisabled, "Remote access turned off.");

    let mut saw_disconnect = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(RemoteClientNotice::Disconnected(reason)) =
            notice_rx.recv_timeout(Duration::from_millis(100))
        {
            saw_disconnect = Some(reason);
            break;
        }
    }
    assert_eq!(
        saw_disconnect,
        Some(RemoteDisconnect::Server {
            code: DisconnectCode::HostDisabled,
            message: "Remote access turned off.".to_owned(),
        })
    );
    assert!(client.is_closed());
    assert_eq!(client.close_reason(), saw_disconnect);
    let err = client.request(Request::ListStreams).unwrap_err();
    assert!(err.message.contains("Remote access turned off."));

    client.close();
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn manager_auto_connects_saved_hosts_on_startup_and_reconciles_address_updates() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);

    // Pre-pair and save into local Core before starting the manager (simulating app restart).
    let grant = host_core
        .redeem_pairing_code(
            &create_pairing_code(&host_core),
            client_core.device_id(),
            "Laptop",
        )
        .unwrap();
    let _saved = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_id,
                name: "Studio".to_owned(),
                address: Some(host_addr.to_string()),
                tailscale_node_id: None,
                token: Some(grant.token),
            },
        )
        .unwrap();

    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();

    assert!(
        wait_until(Duration::from_secs(3), || {
            matches!(
                manager.connection_status(host_id).unwrap().map(|s| s.state),
                Some(RemoteConnectionState::Connected { .. })
            )
        }),
        "saved remote host should auto-connect on startup"
    );

    // Move the host to a new port and update the saved address via SaveRemoteHost.
    drop(host);
    let moved_host = start_host(&host_core);
    let new_addr = moved_host.address().to_string();
    let _updated = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_id,
                name: "Studio".to_owned(),
                address: Some(new_addr.clone()),
                tailscale_node_id: None,
                token: None,
            },
        )
        .unwrap();

    assert!(
        wait_until(Duration::from_secs(3), || {
            matches!(
                manager.connection_status(host_id).unwrap().map(|s| s.state),
                Some(RemoteConnectionState::Connected { ref address }) if address == &new_addr
            )
        }),
        "updating a saved host address should trigger reconnect to the new address"
    );

    manager.shutdown();
    drop(moved_host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn corrected_address_reconnects_a_host_stopped_by_an_error_but_not_a_disconnected_one() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_id = host_core.device_id();
    let other_dir = tempfile::tempdir().unwrap();
    let other_core = open_core(other_dir.path(), "Other", None);
    let other = start_host(&other_core);

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let grant = host_core
        .redeem_pairing_code(
            &create_pairing_code(&host_core),
            client_core.device_id(),
            "Laptop",
        )
        .unwrap();
    let save = |address: SocketAddr, token: Option<String>| {
        let _saved = client_core
            .dispatch(
                Actor::Human,
                Action::SaveRemoteHost {
                    device_id: host_id,
                    name: "Studio".to_owned(),
                    address: Some(address.to_string()),
                    tailscale_node_id: None,
                    token,
                },
            )
            .unwrap();
    };
    // The saved address belongs to a device that never paired with this one.
    save(other.address(), Some(grant.token));
    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host.address().port()),
        Arc::new(|_| {}),
    )
    .unwrap();
    assert!(wait_for_state(&manager, host_id, |state| matches!(
        state,
        RemoteConnectionState::Error {
            code: RemoteConnectionErrorCode::AuthFailed,
            ..
        }
    )));

    save(host.address(), None);
    assert!(
        wait_for_state(&manager, host_id, |state| matches!(
            state,
            RemoteConnectionState::Connected { .. }
        )),
        "correcting the address should reconnect a host stopped by an error"
    );

    let _disconnected = manager.disconnect_host(host_id).unwrap();
    let other_address = other.address().to_string();
    save(other.address(), None);
    assert!(wait_until(Duration::from_secs(3), || {
        manager
            .connection_status(host_id)
            .unwrap()
            .is_some_and(|status| status.address.as_ref() == Some(&other_address))
    }));
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(
        manager.connection_status(host_id).unwrap().unwrap().state,
        RemoteConnectionState::Disconnected,
        "a host the person disconnected stays disconnected"
    );

    manager.shutdown();
    drop(host);
    drop(other);
    client_core.shutdown();
    host_core.shutdown();
    other_core.shutdown();
}

fn save_host(core: &Core, device_id: DeviceId, address: &str, token: Option<String>) {
    let _saved = core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id,
                name: "Studio".to_owned(),
                address: Some(address.to_owned()),
                tailscale_node_id: None,
                token,
            },
        )
        .unwrap();
}

/// Waits until the manager has queued every host change saved so far. One pass
/// can add the first marker before it reaches an older host, so the second
/// marker shows that pass finished.
fn wait_for_reconcile(core: &Core, manager: &RemoteClientManager, token: &str) {
    for _marker in 0..2 {
        let marker = DeviceId::generate();
        save_host(core, marker, "127.0.0.1:1", Some(token.to_owned()));
        assert!(wait_until(Duration::from_secs(10), || {
            manager.connection_status(marker).unwrap().is_some()
        }));
    }
}

#[test]
fn reverting_an_address_while_the_host_is_dialing_skips_the_superseded_one() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    enable_host(&host_core);
    let host_id = host_core.device_id();
    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let token = host_core
        .redeem_pairing_code(
            &create_pairing_code(&host_core),
            client_core.device_id(),
            "Laptop",
        )
        .unwrap()
        .token;
    // Neither answers: the first keeps the supervisor dialing until its
    // connection is dropped, and the second must never be dialed.
    let hung = TcpListener::bind("127.0.0.1:0").unwrap();
    let superseded = TcpListener::bind("127.0.0.1:0").unwrap();
    superseded.set_nonblocking(true).unwrap();
    let hung_address = hung.local_addr().unwrap().to_string();
    save_host(&client_core, host_id, &hung_address, Some(token.clone()));
    let mut options = fast_manager_options(hung.local_addr().unwrap().port());
    options.client.handshake_timeout = Duration::from_secs(60);
    let manager =
        RemoteClientManager::start(Arc::clone(&client_core), options, Arc::new(|_| {})).unwrap();
    let (dialing, _peer) = hung.accept().unwrap();
    hung.set_nonblocking(true).unwrap();

    let superseded_address = superseded.local_addr().unwrap().to_string();
    save_host(&client_core, host_id, &superseded_address, None);
    wait_for_reconcile(&client_core, &manager, &token);
    save_host(&client_core, host_id, &hung_address, None);
    wait_for_reconcile(&client_core, &manager, &token);
    drop(dialing);

    let mut redialing = None;
    assert!(
        wait_until(Duration::from_secs(10), || {
            redialing = hung.accept().ok();
            redialing.is_some()
        }),
        "the reverted address should be dialed again"
    );
    assert_eq!(
        superseded.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock,
        "the superseded address should never be dialed"
    );
    assert_eq!(
        manager.connection_status(host_id).unwrap().unwrap().address,
        Some(hung_address)
    );
    manager.shutdown();
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn an_address_saved_behind_a_pairing_can_be_changed_back() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let host = start_host(&host_core);
    let host_address = host.address().to_string();
    let host_id = host_core.device_id();
    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let token = host_core
        .redeem_pairing_code(
            &create_pairing_code(&host_core),
            client_core.device_id(),
            "Laptop",
        )
        .unwrap()
        .token;
    let first = TcpListener::bind("127.0.0.1:0").unwrap();
    let second = TcpListener::bind("127.0.0.1:0").unwrap();
    save_host(
        &client_core,
        host_id,
        &first.local_addr().unwrap().to_string(),
        Some(token.clone()),
    );
    let mut options = fast_manager_options(host.address().port());
    options.client.handshake_timeout = Duration::from_secs(60);
    let manager =
        RemoteClientManager::start(Arc::clone(&client_core), options, Arc::new(|_| {})).unwrap();
    let (dialing, _peer) = first.accept().unwrap();

    let code = create_pairing_code(&host_core);
    std::thread::scope(|scope| {
        let pairing = scope.spawn(|| {
            manager
                .pair_host(
                    RemotePairTarget::Address {
                        address: host_address.clone(),
                    },
                    &code,
                )
                .unwrap()
        });
        // Pairing has saved its details and queues them behind the dial.
        assert!(wait_until(Duration::from_secs(10), || {
            client_core
                .list_remote_host_credentials()
                .unwrap()
                .iter()
                .any(|saved| {
                    saved.host.device_id == host_id && saved.host.last_connected_at.is_some()
                })
        }));
        save_host(
            &client_core,
            host_id,
            &second.local_addr().unwrap().to_string(),
            None,
        );
        wait_for_reconcile(&client_core, &manager, &token);
        drop(dialing);
        let _paired = pairing.join().unwrap();
    });

    let (redialing, _peer) = second.accept().unwrap();
    save_host(&client_core, host_id, &host_address, None);
    wait_for_reconcile(&client_core, &manager, &token);
    drop(redialing);
    assert!(
        wait_for_state(&manager, host_id, |state| matches!(
            state,
            RemoteConnectionState::Connected { address } if *address == host_address
        )),
        "changing the address back should reconnect to it"
    );

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

#[test]
fn client_request_times_out_cleanly_when_server_does_not_reply() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_identity = DeviceIdentity {
        id: DeviceId::generate(),
        name: "Silent Host".to_owned(),
    };
    let server_host = host_identity.clone();
    let (done_tx, done_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let hello = ws.read().unwrap();
        assert!(matches!(hello, tungstenite::Message::Text(_)));
        let ok = serde_json::to_string(&mergetray_core::remote::protocol::ServerMessage::HelloOk {
            protocol_version: mergetray_core::remote::protocol::PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            host: server_host,
            issued_token: None,
        })
        .unwrap();
        ws.send(tungstenite::Message::text(ok)).unwrap();
        // Read the request and intentionally never reply until the test signals done.
        let _req = ws.read().unwrap();
        let _done = done_rx.recv_timeout(Duration::from_secs(3));
    });

    let identity = RemoteClientIdentity {
        device_id: DeviceId::generate(),
        device_name: "Laptop".to_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let (client, _host, _addr) = RemoteClient::connect_with_token(
        &addr.to_string(),
        &identity,
        Some(host_identity.id),
        "token-value-long-enough-1234",
        fast_client_options(),
        Arc::new(|_| {}),
    )
    .unwrap();

    let err = client
        .request_with_timeout(Request::ListStreams, Duration::from_millis(120))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::Tool);
    assert!(
        err.message.to_lowercase().contains("timed out"),
        "expected timeout error, got: {}",
        err.message
    );

    let _sent = done_tx.send(());
    client.close();
    server.join().unwrap();
}

#[test]
fn client_forwards_stream_git_changed_and_detects_silent_keepalive_timeout() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_identity = DeviceIdentity {
        id: DeviceId::generate(),
        name: "Silent Peer".to_owned(),
    };
    let server_host = host_identity.clone();
    let expected_stream_id = StreamId::generate();
    let (done_tx, done_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let _hello = ws.read().unwrap();
        let ok = serde_json::to_string(&mergetray_core::remote::protocol::ServerMessage::HelloOk {
            protocol_version: mergetray_core::remote::protocol::PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            host: server_host,
            issued_token: None,
        })
        .unwrap();
        ws.send(tungstenite::Message::text(ok)).unwrap();
        let git_notice = serde_json::to_string(
            &mergetray_core::remote::protocol::ServerMessage::StreamGitChanged {
                stream_id: expected_stream_id,
            },
        )
        .unwrap();
        ws.send(tungstenite::Message::text(git_notice)).unwrap();
        // Stay silent without replying to keepalive Ping until test completes.
        let _done = done_rx.recv_timeout(Duration::from_secs(3));
    });

    let identity = RemoteClientIdentity {
        device_id: DeviceId::generate(),
        device_name: "Laptop".to_owned(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    };
    let (notice_tx, notice_rx) = mpsc::channel();
    let options = ClientOptions {
        keepalive_interval: Duration::from_millis(80),
        keepalive_timeout: Duration::from_millis(120),
        ..fast_client_options()
    };
    let (client, _host, _addr) = RemoteClient::connect_with_token(
        &addr.to_string(),
        &identity,
        Some(host_identity.id),
        "token-value-long-enough-1234",
        options,
        Arc::new(move |notice| {
            let _sent = notice_tx.send(notice);
        }),
    )
    .unwrap();

    let mut saw_git = false;
    let mut saw_keepalive_disconnect = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !(saw_git && saw_keepalive_disconnect) {
        if let Ok(notice) = notice_rx.recv_timeout(Duration::from_millis(100)) {
            match notice {
                RemoteClientNotice::StreamGitChanged { stream_id }
                    if stream_id == expected_stream_id =>
                {
                    saw_git = true;
                }
                RemoteClientNotice::Disconnected(RemoteDisconnect::Transport { reason })
                    if reason.to_lowercase().contains("keepalive") =>
                {
                    saw_keepalive_disconnect = true;
                }
                _ => {}
            }
        }
    }
    assert!(saw_git, "expected StreamGitChanged notice");
    assert!(
        saw_keepalive_disconnect,
        "expected keepalive timeout disconnect"
    );
    assert!(client.is_closed());

    let _sent = done_tx.send(());
    client.close();
    server.join().unwrap();
}

#[test]
fn manager_handles_immediate_disconnect_after_handshake_and_preserves_reason() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_identity = DeviceIdentity {
        id: DeviceId::generate(),
        name: "Flaky Studio".to_owned(),
    };
    let server_host = host_identity.clone();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let _hello = ws.read().unwrap();
        let ok = serde_json::to_string(&mergetray_core::remote::protocol::ServerMessage::HelloOk {
            protocol_version: mergetray_core::remote::protocol::PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            host: server_host,
            issued_token: None,
        })
        .unwrap();
        ws.send(tungstenite::Message::text(ok)).unwrap();
        let disconnect = serde_json::to_string(
            &mergetray_core::remote::protocol::ServerMessage::Disconnected {
                code: DisconnectCode::HostDisabled,
                message: "Disabled right after hello.".to_owned(),
            },
        )
        .unwrap();
        ws.send(tungstenite::Message::text(disconnect)).unwrap();
        let _closed = ws.close(None);
    });

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let _saved = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_identity.id,
                name: host_identity.name.clone(),
                address: Some(addr.to_string()),
                tailscale_node_id: None,
                token: Some("token-value-long-enough-1234".to_owned()),
            },
        )
        .unwrap();

    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();

    assert!(
        wait_for_state(&manager, host_identity.id, |state| {
            matches!(
                state,
                RemoteConnectionState::Error {
                    code: RemoteConnectionErrorCode::HostDisabled,
                    ..
                }
            )
        }),
        "immediate post-handshake disconnect should transition to Error(HostDisabled) instead of staying Connected; got {:?}",
        manager.connection_status(host_identity.id).unwrap()
    );

    manager.shutdown();
    server.join().unwrap();
    client_core.shutdown();
}

#[test]
fn manager_shutdown_does_not_deadlock_while_host_streams_notices() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_identity = DeviceIdentity {
        id: DeviceId::generate(),
        name: "Chatty Studio".to_owned(),
    };
    let server_host = host_identity.clone();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let _hello = ws.read().unwrap();
        let ok = serde_json::to_string(&mergetray_core::remote::protocol::ServerMessage::HelloOk {
            protocol_version: mergetray_core::remote::protocol::PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            host: server_host,
            issued_token: None,
        })
        .unwrap();
        ws.send(tungstenite::Message::text(ok)).unwrap();
        let notice =
            serde_json::to_string(&mergetray_core::remote::protocol::ServerMessage::StateChanged)
                .unwrap();
        while stop_rx.try_recv().is_err() {
            if ws.send(tungstenite::Message::text(notice.clone())).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    });

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let _saved = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_identity.id,
                name: host_identity.name.clone(),
                address: Some(addr.to_string()),
                tailscale_node_id: None,
                token: Some("token-value-long-enough-1234".to_owned()),
            },
        )
        .unwrap();

    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(addr.port()),
        Arc::new(|_| {}),
    )
    .unwrap();

    assert!(
        wait_for_state(&manager, host_identity.id, |state| {
            matches!(state, RemoteConnectionState::Connected { .. })
        }),
        "expected manager to connect before shutdown"
    );

    let (done_tx, done_rx) = mpsc::channel();
    let shutdown_thread = std::thread::spawn(move || {
        manager.shutdown();
        let _sent = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_secs(3)).is_ok(),
        "manager.shutdown() deadlocked while notices were arriving"
    );
    shutdown_thread.join().unwrap();
    let _stop = stop_tx.send(());
    server.join().unwrap();
    client_core.shutdown();
}

#[test]
fn manager_shutdown_interrupts_hung_handshake_promptly() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_id = DeviceId::generate();
    let (hello_seen_tx, hello_seen_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let _hello = ws.read().unwrap();
        let _seen = hello_seen_tx.send(());
        // Intentionally never reply to Hello until the test releases the server.
        let _released = release_rx.recv_timeout(Duration::from_secs(10));
    });

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let _saved = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_id,
                name: "Hung Studio".to_owned(),
                address: Some(addr.to_string()),
                tailscale_node_id: None,
                token: Some("token-value-long-enough-1234".to_owned()),
            },
        )
        .unwrap();

    let mut options = fast_manager_options(addr.port());
    options.client.handshake_timeout = Duration::from_secs(10);
    let manager =
        RemoteClientManager::start(Arc::clone(&client_core), options, Arc::new(|_| {})).unwrap();

    hello_seen_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("hung server should receive Hello frame");

    let started = Instant::now();
    manager.shutdown();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "shutdown should interrupt pending handshake I/O promptly, took {elapsed:?}"
    );

    let _released = release_tx.send(());
    server.join().unwrap();
    client_core.shutdown();
}

#[test]
fn manager_shutdown_settles_concurrent_connect_and_disconnect_calls() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let host_id = DeviceId::generate();
    let (hello_seen_tx, hello_seen_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        let _hello = ws.read().unwrap();
        let _seen = hello_seen_tx.send(());
        let _released = release_rx.recv_timeout(Duration::from_secs(10));
    });

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let _saved = client_core
        .dispatch(
            Actor::Human,
            Action::SaveRemoteHost {
                device_id: host_id,
                name: "Slow Studio".to_owned(),
                address: Some(addr.to_string()),
                tailscale_node_id: None,
                token: Some("token-value-long-enough-1234".to_owned()),
            },
        )
        .unwrap();

    let mut options = fast_manager_options(addr.port());
    options.client.handshake_timeout = Duration::from_secs(10);
    let manager = Arc::new(
        RemoteClientManager::start(Arc::clone(&client_core), options, Arc::new(|_| {})).unwrap(),
    );
    hello_seen_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("server should receive Hello frame");

    // Queue both a connect_host and a disconnect_host while the supervisor is busy dialing,
    // then immediately shut down the manager and ensure every caller settles promptly.
    let (connect_done_tx, connect_done_rx) = mpsc::channel();
    let m1 = Arc::clone(&manager);
    let t1 = std::thread::spawn(move || {
        let _res = m1.connect_host(host_id);
        let _sent = connect_done_tx.send(());
    });
    let (disconnect_done_tx, disconnect_done_rx) = mpsc::channel();
    let m2 = Arc::clone(&manager);
    let t2 = std::thread::spawn(move || {
        let _res = m2.disconnect_host(host_id);
        let _sent = disconnect_done_tx.send(());
    });
    std::thread::sleep(Duration::from_millis(30));

    manager.shutdown();

    assert!(
        connect_done_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
        "connect_host should settle on shutdown"
    );
    assert!(
        disconnect_done_rx
            .recv_timeout(Duration::from_secs(2))
            .is_ok(),
        "disconnect_host should settle on shutdown"
    );
    t1.join().unwrap();
    t2.join().unwrap();

    let _released = release_tx.send(());
    server.join().unwrap();
    client_core.shutdown();
}

#[test]
fn manager_orders_focus_clear_after_reconnect_without_stale_replay() {
    let host_dir = tempfile::tempdir().unwrap();
    let host_core = open_core(host_dir.path(), "Studio", None);
    let ActionOutcome::StreamCreated { stream } = host_core
        .dispatch(Actor::Human, create_stream_action("Focused stream"))
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let host = start_host(&host_core);
    let host_addr = host.address();
    let host_id = host_core.device_id();

    let client_dir = tempfile::tempdir().unwrap();
    let client_core = open_core(client_dir.path(), "Laptop", None);
    let events = Arc::new(Mutex::new(Vec::<RemoteManagerEvent>::new()));
    let sink_events = Arc::clone(&events);
    let manager = RemoteClientManager::start(
        Arc::clone(&client_core),
        fast_manager_options(host_addr.port()),
        Arc::new(move |event| {
            sink_events.lock().unwrap().push(event);
        }),
    )
    .unwrap();
    pair_by_address(&manager, &host_core, host_addr);

    let Response::Unit = manager
        .request(
            host_id,
            Request::FocusStream {
                stream_id: Some(stream.id),
            },
        )
        .unwrap()
    else {
        panic!("expected Unit");
    };
    assert!(host_core.focused_streams().contains(&stream.id));

    // Drop and restart host; as soon as Connected arrives, immediately clear focus.
    events.lock().unwrap().clear();
    drop(host);
    assert!(wait_until(Duration::from_secs(2), || {
        !host_core.focused_streams().contains(&stream.id)
    }));
    let host = start_host_on(&host_core, host_addr);
    assert!(wait_until(Duration::from_secs(3), || {
        events.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                RemoteManagerEvent::ConnectionStatusChanged {
                    device_id,
                    state: RemoteConnectionState::Connected { .. },
                } if *device_id == host_id
            )
        })
    }));

    let Response::Unit = manager
        .request(host_id, Request::FocusStream { stream_id: None })
        .unwrap()
    else {
        panic!("expected Unit");
    };
    // Give any background refocus thread time to run and verify it never restores stale focus.
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        !host_core.focused_streams().contains(&stream.id),
        "stale refocus replay must not overwrite a newer FocusStream(None)"
    );

    manager.shutdown();
    drop(host);
    client_core.shutdown();
    host_core.shutdown();
}

/// A laptop connected to `h`'s core, as the desktop app connects to another machine.
struct Laptop {
    _dir: TempDir,
    core: Arc<Core>,
    manager: RemoteClientManager,
}

impl Laptop {
    fn connect(h: &Harness, addr: SocketAddr) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = open_core(dir.path(), "Laptop", None);
        let manager = RemoteClientManager::start(
            Arc::clone(&core),
            fast_manager_options(addr.port()),
            Arc::new(|_| {}),
        )
        .unwrap();
        pair_by_address(&manager, &h.core, addr);
        Self {
            _dir: dir,
            core,
            manager,
        }
    }

    fn write(&self, host_id: DeviceId, terminal_id: TerminalId, data: &str) {
        let _sent = self
            .manager
            .request(
                host_id,
                Request::WriteTerminal {
                    terminal_id,
                    data: data.to_owned(),
                },
            )
            .unwrap();
    }

    fn close(self) {
        self.manager.shutdown();
        self.core.shutdown();
    }
}

#[test]
fn manager_streams_a_remote_terminal_in_order_until_detached() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Remote terminal", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let host = start_host(&h.core);
    let host_id = h.core.device_id();
    let laptop = Laptop::connect(&h, host.address());

    let viewer = Arc::new(environments::Viewer::default());
    let token = laptop
        .manager
        .attach_terminal(host_id, terminal.id, viewer.sink())
        .unwrap()
        .expect("a running terminal");
    for chunk in ["echo ", "in-", "order\n"] {
        laptop.write(host_id, terminal.id, chunk);
    }
    assert!(wait_until(Duration::from_secs(5), || {
        viewer.text().contains("\nin-order")
    }));

    let _resized = laptop
        .manager
        .request(
            host_id,
            Request::ResizeTerminal {
                terminal_id: terminal.id,
                rows: 37,
                cols: 111,
            },
        )
        .unwrap();
    laptop.write(host_id, terminal.id, "stty size\n");
    assert!(wait_until(Duration::from_secs(5), || {
        viewer.text().contains("37 111")
    }));

    // Once detached, output no longer reaches the viewer.
    let _detached = laptop
        .manager
        .request(
            host_id,
            Request::DetachTerminal {
                terminal_id: terminal.id,
                token,
            },
        )
        .unwrap();
    laptop.write(host_id, terminal.id, "echo nobody-watching\n");
    assert!(wait_until(Duration::from_secs(5), || {
        h.terminal(stream, terminal.id)
            .tail
            .iter()
            .any(|line| line.starts_with("nobody-watching"))
    }));
    assert!(!viewer.text().contains("nobody-watching"));

    // A terminal that has ended replays its output and exit.
    let _closed = h
        .dispatch(Action::CloseTerminal {
            terminal_id: terminal.id,
        })
        .unwrap();
    assert!(wait_until(Duration::from_secs(5), || {
        h.terminal(stream, terminal.id).session.ended_at.is_some()
    }));
    let ended = Arc::new(environments::Viewer::default());
    let ended_token = laptop
        .manager
        .attach_terminal(host_id, terminal.id, ended.sink())
        .unwrap();
    assert_eq!(ended_token, None);
    assert!(ended.exited.load(std::sync::atomic::Ordering::SeqCst));
    assert!(ended.text().contains("nobody-watching"));

    let missing = laptop
        .manager
        .attach_terminal(host_id, TerminalId::generate(), ended.sink())
        .unwrap_err();
    assert_eq!(missing.kind, ApiErrorKind::NotFound);

    laptop.close();
    drop(host);
}

#[test]
fn manager_reattaches_a_remote_terminal_and_hands_it_over() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Remote terminal", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let host = start_host(&h.core);
    let addr = host.address();
    let host_id = h.core.device_id();
    let laptop = Laptop::connect(&h, addr);
    let laptop_id = laptop.core.device_id();

    let viewer = Arc::new(environments::Viewer::default());
    let first = laptop
        .manager
        .attach_terminal(host_id, terminal.id, viewer.sink())
        .unwrap()
        .expect("a running terminal");
    // The connection drops and returns: the same viewer starts over and carries on.
    drop(host);
    let host = start_host_on(&h.core, addr);
    assert!(
        wait_until(Duration::from_secs(5), || viewer.text().contains("\x1bc")),
        "the viewer should be attached again"
    );
    assert!(wait_for_state(&laptop.manager, host_id, |state| matches!(
        state,
        RemoteConnectionState::Connected { .. }
    )));
    laptop.write(host_id, terminal.id, "echo after-reconnect\n");
    assert!(wait_until(Duration::from_secs(5), || {
        viewer.text().contains("after-reconnect")
    }));
    assert!(viewer.takeovers().is_empty());

    // The host takes the terminal while the laptop is away, and keeps it.
    drop(host);
    let at_host = Arc::new(environments::Viewer::default());
    let _host_token = h
        .core
        .attach_terminal(terminal.id, &at_host.sink())
        .unwrap()
        .unwrap();
    let host = start_host_on(&h.core, addr);
    assert!(wait_until(Duration::from_secs(5), || {
        !viewer.takeovers().is_empty()
    }));
    let host_identity = h.core.device_identity().unwrap();
    assert_eq!(viewer.takeovers(), vec![(host_id, host_identity.name)]);
    assert!(at_host.takeovers().is_empty());

    // Taking it back names the laptop on the host.
    let viewer_back = Arc::new(environments::Viewer::default());
    let back = laptop
        .manager
        .attach_terminal(host_id, terminal.id, viewer_back.sink())
        .unwrap()
        .expect("a running terminal");
    assert_ne!(first, back);
    assert_eq!(at_host.takeovers(), vec![(laptop_id, "Laptop".to_owned())]);

    laptop.close();
    drop(host);
}

#[test]
fn manager_streams_a_remote_session_and_reattaches_after_reconnect() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Remote session", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply first turn").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let host = start_host(&h.core);
    let addr = host.address();
    let host_id = h.core.device_id();
    let laptop = Laptop::connect(&h, addr);

    let events = Arc::new(Mutex::new(Vec::<SessionEvent>::new()));
    let sink_events = Arc::clone(&events);
    let token = laptop
        .manager
        .attach_session(
            host_id,
            session.id,
            Arc::new(move |event| {
                sink_events.lock().unwrap().push(event);
                Ok(())
            }),
        )
        .unwrap();
    let count = |matches: fn(&SessionEvent) -> bool| {
        events.lock().unwrap().iter().filter(|e| matches(e)).count()
    };
    let snapshots = || count(|event| matches!(event, SessionEvent::Snapshot { .. }));
    let completed = || count(|event| matches!(event, SessionEvent::ItemCompleted { .. }));
    assert_eq!(snapshots(), 1);

    drop(host);
    let host = start_host_on(&h.core, addr);
    assert!(wait_until(Duration::from_secs(5), || snapshots() == 2));

    let before = completed();
    let _turn = h.follow_up(session.id, "reply over the wire").unwrap();
    assert!(wait_until(Duration::from_secs(5), || completed() > before));
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let _detached = laptop
        .manager
        .request(
            host_id,
            Request::DetachSession {
                session_id: session.id,
                token,
            },
        )
        .unwrap();
    let missing = laptop
        .manager
        .attach_session(host_id, SessionId::generate(), Arc::new(|_| Ok(())))
        .unwrap_err();
    assert_eq!(missing.kind, ApiErrorKind::NotFound);
    let seen = events.lock().unwrap().len();
    let _turn = h.follow_up(session.id, "reply unseen").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(events.lock().unwrap().len(), seen);

    laptop.close();
    drop(host);
}

#[test]
fn manager_takes_over_terminal_opened_while_reconnecting() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create(
        "Takeover while reconnecting",
        Some(fixture.repository),
        None,
    );
    let (terminal, _) = h.open_terminal(stream);
    let host = start_host(&h.core);
    let addr = host.address();
    let host_id = h.core.device_id();
    let laptop = Laptop::connect(&h, addr);
    let laptop_id = laptop.core.device_id();

    // Drop the host so the laptop is reconnecting, and open the terminal locally on the host.
    drop(host);
    assert!(wait_for_state(&laptop.manager, host_id, |state| matches!(
        state,
        RemoteConnectionState::Reconnecting { .. } | RemoteConnectionState::Offline { .. }
    )));
    let at_host = Arc::new(environments::Viewer::default());
    let _host_token = h
        .core
        .attach_terminal(terminal.id, &at_host.sink())
        .unwrap()
        .unwrap();

    // Opening the terminal on the laptop while reconnecting has never attached yet,
    // so once the host comes back it should take over rather than politely yielding.
    let viewer = Arc::new(environments::Viewer::default());
    let _token = laptop
        .manager
        .attach_terminal(host_id, terminal.id, viewer.sink())
        .unwrap()
        .expect("a pending live terminal");

    let host = start_host_on(&h.core, addr);
    assert!(wait_for_state(&laptop.manager, host_id, |state| matches!(
        state,
        RemoteConnectionState::Connected { .. }
    )));
    assert!(
        wait_until(Duration::from_secs(5), || !at_host.takeovers().is_empty()),
        "a first-time attach queued while reconnecting should take over the terminal"
    );
    assert_eq!(at_host.takeovers(), vec![(laptop_id, "Laptop".to_owned())]);
    assert!(viewer.takeovers().is_empty());

    laptop.close();
    drop(host);
}

#[test]
fn manager_drops_session_live_view_when_sink_returns_viewer_gone() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Remote session viewer gone", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply first turn").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let host = start_host(&h.core);
    let addr = host.address();
    let host_id = h.core.device_id();
    let laptop = Laptop::connect(&h, addr);

    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sink_calls = Arc::clone(&calls);
    let sink_gone = Arc::clone(&gone);
    let _token = laptop
        .manager
        .attach_session(
            host_id,
            session.id,
            Arc::new(move |_event| {
                let _previous = sink_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if sink_gone.load(std::sync::atomic::Ordering::SeqCst) {
                    Err(mergetray_core::sessions::ViewerGone)
                } else {
                    Ok(())
                }
            }),
        )
        .unwrap();
    let initial_calls = calls.load(std::sync::atomic::Ordering::SeqCst);
    assert!(initial_calls >= 1);

    // Next live event causes the sink to return ViewerGone.
    gone.store(true, std::sync::atomic::Ordering::SeqCst);
    let _turn = h.follow_up(session.id, "reply trigger gone").unwrap();
    assert!(wait_until(Duration::from_secs(5), || {
        calls.load(std::sync::atomic::Ordering::SeqCst) > initial_calls
    }));
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let calls_before_reconnect = calls.load(std::sync::atomic::Ordering::SeqCst);

    // Reconnecting should NOT reattach the dead session view (which would deliver a Snapshot).
    drop(host);
    let host = start_host_on(&h.core, addr);
    assert!(wait_for_state(&laptop.manager, host_id, |state| matches!(
        state,
        RemoteConnectionState::Connected { .. }
    )));
    let _turn = h.follow_up(session.id, "reply after reconnect").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        calls_before_reconnect
    );

    laptop.close();
    drop(host);
}

#[test]
fn closing_a_connection_does_not_wait_for_blocked_terminal_input() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Blocked input", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let mut host = start_host(&h.core);
    let laptop = Laptop::connect(&h, host.address());
    let host_id = h.core.device_id();

    laptop.write(host_id, terminal.id, "sleep 30\n");
    // Nothing reads this, so the write can fill the terminal's input buffer and block.
    let manager = &laptop.manager;
    std::thread::scope(|scope| {
        let _blocked = scope.spawn(|| {
            let _result = manager.request(
                host_id,
                Request::WriteTerminal {
                    terminal_id: terminal.id,
                    data: "0123456789\n".repeat(20_000),
                },
            );
        });
        std::thread::sleep(Duration::from_millis(300));
        let started = Instant::now();
        host.shutdown();
        assert!(started.elapsed() < Duration::from_secs(4));
        manager.shutdown();
    });
    let _closed = h.dispatch(Action::CloseTerminal {
        terminal_id: terminal.id,
    });
    laptop.close();
}
