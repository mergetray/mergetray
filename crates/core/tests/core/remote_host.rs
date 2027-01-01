//! Wire protocol, additive focus, and host-side remote WebSocket listener tests.

use std::io::{ErrorKind, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mergetray_core::ChangeNotifier;
use mergetray_core::device::DeviceIdentity;
use mergetray_core::ids::{DeviceId, TerminalId};
use mergetray_core::remote::host::{RemoteHost, RemoteHostManager};
use mergetray_core::remote::protocol::{
    ClientMessage, DisconnectCode, HelloAuth, HelloErrorCode, PROTOCOL_VERSION, ServerMessage,
};
use mergetray_core::remote_access::RemoteHostStatus;
use mergetray_core::request::{Request, RequestContext, Response};
use mergetray_core::runtime::{Runtime, Timing};
use mergetray_core::terminals::TerminalEvent;
use mergetray_core::test_support::write_executable;
use serde_json::json;
use tungstenite::{Message, WebSocket};

use super::*;

type TestWs = WebSocket<TcpStream>;

fn connect_ws(address: SocketAddr) -> TestWs {
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let url = format!("ws://{address}/");
    let (ws, _response) = tungstenite::client(url, stream).unwrap();
    ws
}

fn send_client(ws: &mut TestWs, message: &ClientMessage) {
    let text = serde_json::to_string(message).unwrap();
    ws.send(Message::text(text)).unwrap();
}

/// Reads a frame, retrying when a signal interrupts the blocking read.
fn read_frame(ws: &mut TestWs) -> tungstenite::Result<Message> {
    loop {
        match ws.read() {
            Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

fn recv_server(ws: &mut TestWs) -> ServerMessage {
    loop {
        match read_frame(ws).unwrap() {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => {}
            other => panic!("unexpected WebSocket frame: {other:?}"),
        }
    }
}

fn recv_until(ws: &mut TestWs, mut predicate: impl FnMut(&ServerMessage) -> bool) -> ServerMessage {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for frame");
        let msg = recv_server(ws);
        if predicate(&msg) {
            return msg;
        }
    }
}

fn expect_ws_closed(ws: &mut TestWs) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for WS close");
        match read_frame(ws) {
            Ok(Message::Close(_))
            | Err(
                tungstenite::Error::ConnectionClosed
                | tungstenite::Error::AlreadyClosed
                | tungstenite::Error::Protocol(
                    tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
                ),
            ) => return,
            Err(tungstenite::Error::Io(ref error))
                if matches!(
                    error.kind(),
                    ErrorKind::UnexpectedEof
                        | ErrorKind::ConnectionReset
                        | ErrorKind::BrokenPipe
                        | ErrorKind::ConnectionAborted
                ) =>
            {
                return;
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            Ok(other) => panic!("expected close, got {other:?}"),
            Err(error) => panic!("unexpected ws error while waiting for close: {error}"),
        }
    }
}

fn hello_message(
    protocol_version: u32,
    app_version: &str,
    device_id: DeviceId,
    device_name: &str,
    auth: HelloAuth,
) -> ClientMessage {
    ClientMessage::Hello {
        protocol_version,
        app_version: app_version.to_owned(),
        device_id,
        device_name: device_name.to_owned(),
        auth,
    }
}

fn send_hello_and_expect_error(
    address: SocketAddr,
    hello: &ClientMessage,
    expected_code: HelloErrorCode,
) -> (String, u32, String) {
    let mut ws = connect_ws(address);
    send_client(&mut ws, hello);
    let reply = match recv_server(&mut ws) {
        ServerMessage::HelloError {
            code,
            message,
            host_protocol_version,
            host_app_version,
        } => {
            assert_eq!(code, expected_code);
            (message, host_protocol_version, host_app_version)
        }
        other => panic!("expected HelloError({expected_code:?}), got {other:?}"),
    };
    expect_ws_closed(&mut ws);
    reply
}

fn pair_over_ws(
    address: SocketAddr,
    app_version: &str,
    device_id: DeviceId,
    device_name: &str,
    code: String,
) -> (TestWs, DeviceIdentity, String) {
    let mut ws = connect_ws(address);
    send_client(
        &mut ws,
        &hello_message(
            PROTOCOL_VERSION,
            app_version,
            device_id,
            device_name,
            HelloAuth::Pair { code },
        ),
    );
    let (host, token) = match recv_server(&mut ws) {
        ServerMessage::HelloOk {
            protocol_version,
            app_version: host_ver,
            host,
            issued_token,
        } => {
            assert_eq!(protocol_version, PROTOCOL_VERSION);
            assert_eq!(host_ver, app_version);
            (host, issued_token.unwrap())
        }
        other => panic!("expected HelloOk, got {other:?}"),
    };
    (ws, host, token)
}

fn expect_disconnected(ws: &mut TestWs, expected: DisconnectCode) {
    assert!(matches!(
        recv_until(ws, |msg| matches!(msg, ServerMessage::Disconnected { .. })),
        ServerMessage::Disconnected { code, .. } if code == expected
    ));
    expect_ws_closed(ws);
}

fn send_request(ws: &mut TestWs, id: u64, request: Request) -> Response {
    send_client(
        ws,
        &ClientMessage::Request {
            id,
            request: Box::new(request),
        },
    );
    match recv_until(
        ws,
        |msg| matches!(msg, ServerMessage::Response { id: rid, .. } if *rid == id),
    ) {
        ServerMessage::Response { response, .. } => *response,
        other => panic!("expected Response({id}), got {other:?}"),
    }
}

fn expect_error(ws: &mut TestWs, id: u64, expected: ApiErrorKind) {
    assert!(matches!(
        recv_until(ws, |msg| matches!(msg, ServerMessage::Error { id: eid, .. } if *eid == id)),
        ServerMessage::Error { error, .. } if error.kind == expected
    ));
}

fn connect_with_token(
    address: SocketAddr,
    app_version: &str,
    device_id: DeviceId,
    device_name: &str,
    token: &str,
) -> TestWs {
    let mut ws = connect_ws(address);
    send_client(
        &mut ws,
        &hello_message(
            PROTOCOL_VERSION,
            app_version,
            device_id,
            device_name,
            HelloAuth::Token {
                token: token.to_owned(),
            },
        ),
    );
    match recv_server(&mut ws) {
        ServerMessage::HelloOk { issued_token, .. } => assert!(issued_token.is_none()),
        other => panic!("expected HelloOk, got {other:?}"),
    }
    ws
}

fn create_stream_action(title: &str, repository_id: Option<RepositoryId>) -> Action {
    Action::CreateStream {
        title: title.to_owned(),
        intent: String::new(),
        repository_id,
        parent_id: None,
        source: None,
        kind: None,
        local_checkout: false,
    }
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

fn write_fake_tailscale(dir: &Path, name: &str, body: &str) -> PathBuf {
    let script = dir.join(name);
    write_executable(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    script
}

fn quick_timing() -> Timing {
    Timing {
        poll_tick: Duration::from_millis(50),
        ..Timing::default()
    }
}

#[test]
fn client_wire_protocol_serializes_camel_case_rejects_unknown_fields_and_redacts_secrets() {
    let device_id = DeviceId::generate();

    let pair_hello = hello_message(
        PROTOCOL_VERSION,
        "0.3.6",
        device_id,
        "Laptop",
        HelloAuth::Pair {
            code: "ABCD-EFGH".to_owned(),
        },
    );
    assert_eq!(
        serde_json::to_value(&pair_hello).unwrap(),
        json!({
            "type": "hello",
            "protocolVersion": PROTOCOL_VERSION,
            "appVersion": "0.3.6",
            "deviceId": device_id,
            "deviceName": "Laptop",
            "auth": { "kind": "pair", "code": "ABCD-EFGH" }
        })
    );
    assert!(!format!("{pair_hello:?}").contains("ABCD-EFGH"));

    let token_hello = hello_message(
        PROTOCOL_VERSION,
        "0.3.6",
        device_id,
        "Laptop",
        HelloAuth::Token {
            token: "super-secret-bearer-token-value".to_owned(),
        },
    );
    assert!(!format!("{token_hello:?}").contains("super-secret-bearer-token-value"));
    let roundtrip: ClientMessage =
        serde_json::from_value(serde_json::to_value(&token_hello).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&roundtrip).unwrap(),
        serde_json::to_value(&token_hello).unwrap()
    );

    // Unknown top-level and nested Request fields (including smuggled actor provenance) are rejected.
    assert!(
        serde_json::from_value::<ClientMessage>(json!({
            "type": "request",
            "id": 1,
            "actorDeviceId": device_id,
            "request": { "method": "list_streams" }
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ClientMessage>(json!({
            "type": "request",
            "id": 2,
            "request": {
                "method": "dispatch",
                "actor": "automation",
                "action": { "kind": "check_for_updates" }
            }
        }))
        .is_err()
    );
}

#[test]
fn server_wire_protocol_serializes_camel_case_and_redacts_issued_token() {
    let device_id = DeviceId::generate();
    let stream_id = StreamId::generate();
    let host = DeviceIdentity {
        id: device_id,
        name: "Mac Studio".to_owned(),
    };
    let hello_ok_token = ServerMessage::HelloOk {
        protocol_version: PROTOCOL_VERSION,
        app_version: "0.3.6".to_owned(),
        host: host.clone(),
        issued_token: Some("minted-secret-token-value".to_owned()),
    };
    assert!(!format!("{hello_ok_token:?}").contains("minted-secret-token-value"));
    assert_eq!(
        serde_json::to_value(&hello_ok_token).unwrap()["issuedToken"],
        json!("minted-secret-token-value")
    );
    assert!(
        serde_json::to_value(&ServerMessage::HelloOk {
            protocol_version: PROTOCOL_VERSION,
            app_version: "0.3.6".to_owned(),
            host,
            issued_token: None,
        })
        .unwrap()
        .get("issuedToken")
        .is_none()
    );
    assert_eq!(
        serde_json::to_value(&ServerMessage::HelloError {
            code: HelloErrorCode::VersionMismatch,
            message: "Mismatch".to_owned(),
            host_protocol_version: PROTOCOL_VERSION,
            host_app_version: "0.3.6".to_owned(),
        })
        .unwrap(),
        json!({
            "type": "hello_error",
            "code": "version_mismatch",
            "message": "Mismatch",
            "hostProtocolVersion": PROTOCOL_VERSION,
            "hostAppVersion": "0.3.6",
        })
    );
    assert_eq!(
        serde_json::to_value(&ServerMessage::StateChanged).unwrap(),
        json!({ "type": "state_changed" })
    );
    assert_eq!(
        serde_json::to_value(&ServerMessage::StreamGitChanged { stream_id }).unwrap(),
        json!({ "type": "stream_git_changed", "streamId": stream_id })
    );
    assert_eq!(
        serde_json::to_value(&ServerMessage::Disconnected {
            code: DisconnectCode::Revoked,
            message: "Revoked".to_owned(),
        })
        .unwrap(),
        json!({ "type": "disconnected", "code": "revoked", "message": "Revoked" })
    );
}

#[test]
fn handle_with_context_records_actor_device_id_and_tracks_additive_remote_focus() {
    let h = harness();
    let remote_device = DeviceId::generate();

    let Response::ActionOutcome(local_outcome) = h
        .core
        .handle(Request::Dispatch {
            action: Box::new(create_stream_action("Local stream", None)),
        })
        .unwrap()
    else {
        panic!("expected ActionOutcome");
    };
    let ActionOutcome::StreamCreated {
        stream: local_stream,
    } = *local_outcome
    else {
        panic!("expected StreamCreated");
    };

    let Response::ActionOutcome(remote_outcome) = h
        .core
        .handle_with_context(
            Request::Dispatch {
                action: Box::new(create_stream_action("Remote stream", None)),
            },
            RequestContext {
                actor_device_id: Some(remote_device),
                focus_slot: Some(1),
            },
        )
        .unwrap()
    else {
        panic!("expected ActionOutcome");
    };
    let ActionOutcome::StreamCreated {
        stream: remote_stream,
    } = *remote_outcome
    else {
        panic!("expected StreamCreated");
    };
    let third_stream = h.create("Third stream", None, None);

    let log = h.core.action_log(20).unwrap();
    let local_record = log
        .iter()
        .find(|entry| entry.stream_id == Some(local_stream.id))
        .unwrap();
    assert_eq!(local_record.actor_device_id, None);
    let remote_record = log
        .iter()
        .find(|entry| entry.stream_id == Some(remote_stream.id))
        .unwrap();
    assert_eq!(remote_record.actor_device_id, Some(remote_device));

    // Local focus and per-connection remote focus combine additively.
    h.core.focus_stream(Some(local_stream.id));
    for (slot, stream_id) in [(1, Some(remote_stream.id)), (2, Some(third_stream))] {
        let _unit = h
            .core
            .handle_with_context(
                Request::FocusStream { stream_id },
                RequestContext {
                    actor_device_id: Some(remote_device),
                    focus_slot: Some(slot),
                },
            )
            .unwrap();
    }
    let focused = h.core.focused_streams();
    assert!(focused.contains(&local_stream.id));
    assert!(focused.contains(&remote_stream.id));
    assert!(focused.contains(&third_stream));

    // Clearing slot 1 leaves local and slot 2 intact; disconnecting slot 2 clears only slot 2.
    let _unit = h
        .core
        .handle_with_context(
            Request::FocusStream { stream_id: None },
            RequestContext {
                actor_device_id: Some(remote_device),
                focus_slot: Some(1),
            },
        )
        .unwrap();
    let focused = h.core.focused_streams();
    assert!(focused.contains(&local_stream.id));
    assert!(!focused.contains(&remote_stream.id));
    assert!(focused.contains(&third_stream));

    h.core.clear_remote_focus(2);
    let focused = h.core.focused_streams();
    assert_eq!(focused.len(), 1);
    assert!(focused.contains(&local_stream.id));
}

#[test]
fn runtime_remote_host_is_off_by_default_and_reports_tailscale_errors() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("engine.sqlite");
    let make_deps = |tailscale: Option<PathBuf>| {
        let mut d = deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(10_000))),
            dir.path(),
        );
        d.tools.tailscale = tailscale;
        d
    };

    // Off by default: no error and no Tailscale requirement.
    let runtime = Runtime::start_timed(&database, make_deps(None), 0, quick_timing()).unwrap();
    assert!(runtime.remote_host_error().is_none());
    assert_eq!(
        runtime.core().remote_host_status(),
        RemoteHostStatus::Disabled
    );
    assert_eq!(
        runtime.core().remote_access_state().unwrap().host_status,
        RemoteHostStatus::Disabled
    );

    // Turning on remote access without Tailscale installed surfaces a visible error.
    enable_host(runtime.core());
    wait_until("remote host reports missing Tailscale", || {
        matches!(
            runtime.core().remote_host_status(),
            RemoteHostStatus::Error { .. }
        )
    });
    let err = runtime.remote_host_error().unwrap();
    assert!(err.contains("Tailscale"), "{err}");

    let core = Arc::clone(runtime.core());
    drop(runtime);
    assert_eq!(Arc::strong_count(&core), 1, "no worker retains the core");
    drop(core);

    // Restarting while enabled with a stopped Tailscale daemon surfaces the real tool error at startup.
    let stopped_ts = write_fake_tailscale(
        dir.path(),
        "tailscale-stopped",
        "echo 'Tailscale is stopped.' >&2; exit 1",
    );
    let runtime =
        Runtime::start_timed(&database, make_deps(Some(stopped_ts)), 0, quick_timing()).unwrap();
    let err = runtime.remote_host_error().unwrap();
    assert!(err.contains("Tailscale is stopped"), "{err}");
    drop(runtime);

    // Refuses non-Tailscale addresses such as 0.0.0.0 and 127.0.0.1.
    for bad_ip in ["0.0.0.0", "127.0.0.1"] {
        let fake_ts = write_fake_tailscale(
            dir.path(),
            &format!("tailscale-{bad_ip}"),
            &format!("echo '{bad_ip}'"),
        );
        let runtime =
            Runtime::start_timed(&database, make_deps(Some(fake_ts)), 0, quick_timing()).unwrap();
        let err = runtime.remote_host_error().unwrap();
        assert!(
            err.contains(bad_ip) && err.contains("non-Tailscale"),
            "expected refusal for {bad_ip}, got: {err}"
        );
        drop(runtime);
    }

    // Disabling clears the error back to Disabled.
    let runtime = Runtime::start_timed(&database, make_deps(None), 0, quick_timing()).unwrap();
    assert!(runtime.remote_host_error().is_some());
    let _saved = runtime
        .core()
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: false,
                port: None,
            },
        )
        .unwrap();
    wait_until("remote host disables cleanly", || {
        runtime.core().remote_host_status() == RemoteHostStatus::Disabled
    });
    assert!(runtime.remote_host_error().is_none());
}

#[test]
fn handshake_refuses_version_protocol_mismatch_and_invalid_auth_without_burning_code() {
    let dir = tempfile::tempdir().unwrap();
    let mut d = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir.path(),
    );
    d.app_version = "0.5.0".to_owned();
    let core = Arc::new(Core::open(&dir.path().join("host.sqlite"), d).unwrap());
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    // 1. Mismatched app version is refused with a plain message and does NOT burn the pairing code.
    let (message, proto, host_ver) = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION,
            "0.4.0",
            DeviceId::generate(),
            "Old Laptop",
            HelloAuth::Pair {
                code: pairing_code.clone(),
            },
        ),
        HelloErrorCode::VersionMismatch,
    );
    assert_eq!(proto, PROTOCOL_VERSION);
    assert_eq!(host_ver, "0.5.0");
    assert!(
        message.contains("0.5.0") && message.contains("0.4.0"),
        "{message}"
    );
    assert!(
        core.active_pairing_code().unwrap().is_some(),
        "version mismatch must not consume pairing code"
    );

    // 2. Protocol mismatch, request before Hello, bad token, and wrong pairing code are refused.
    let _err = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION + 1,
            "0.5.0",
            DeviceId::generate(),
            "Future Laptop",
            HelloAuth::Pair { code: pairing_code },
        ),
        HelloErrorCode::ProtocolMismatch,
    );
    let _err = send_hello_and_expect_error(
        addr,
        &ClientMessage::Request {
            id: 1,
            request: Box::new(Request::ListStreams),
        },
        HelloErrorCode::ProtocolError,
    );
    let _err = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION,
            "0.5.0",
            DeviceId::generate(),
            "Stranger",
            HelloAuth::Token {
                token: "not-a-valid-bearer-token-at-all".to_owned(),
            },
        ),
        HelloErrorCode::AuthFailed,
    );
    let _err = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION,
            "0.5.0",
            DeviceId::generate(),
            "Mistyped",
            HelloAuth::Pair {
                code: "2222-2222".to_owned(),
            },
        ),
        HelloErrorCode::PairingFailed,
    );

    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn pairing_requests_provenance_and_error_handling_over_websocket() {
    let dir = tempfile::tempdir().unwrap();
    let (local_notify_tx, local_notify_rx) = mpsc::channel();
    let mut d = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir.path(),
    );
    d.default_device_name = Some("Mac Studio".to_owned());
    d.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = local_notify_tx.send(());
    })));
    let core = Arc::new(Core::open(&dir.path().join("host.sqlite"), d).unwrap());
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);
    let host_identity = core.device_identity().unwrap();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    let client_id = DeviceId::generate();
    let (mut ws, reported_host, issued_token) = pair_over_ws(
        addr,
        core.app_version(),
        client_id,
        "Field Laptop",
        pairing_code.clone(),
    );
    assert_eq!(reported_host, host_identity);
    assert!(core.active_pairing_code().unwrap().is_none());
    assert!(!issued_token.is_empty());

    // Pairing code is one-time only.
    let _err = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION,
            core.app_version(),
            DeviceId::generate(),
            "Latecomer",
            HelloAuth::Pair { code: pairing_code },
        ),
        HelloErrorCode::PairingFailed,
    );

    // Ping/Pong and read query work.
    send_client(&mut ws, &ClientMessage::Ping { seq: Some(42) });
    assert!(matches!(
        recv_until(&mut ws, |msg| matches!(msg, ServerMessage::Pong { .. })),
        ServerMessage::Pong { seq: Some(42) }
    ));
    assert!(matches!(
        send_request(&mut ws, 1, Request::DeviceIdentity),
        Response::DeviceIdentity(id) if id == host_identity
    ));

    // Remote dispatch records actor_device_id and notifies host local UI.
    while local_notify_rx.try_recv().is_ok() {}
    let Response::ActionOutcome(outcome) = send_request(
        &mut ws,
        2,
        Request::Dispatch {
            action: Box::new(create_stream_action("Created from Laptop", None)),
        },
    ) else {
        panic!("expected ActionOutcome");
    };
    let ActionOutcome::StreamCreated { stream } = *outcome else {
        panic!("expected StreamCreated");
    };
    local_notify_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap();
    let created_record = core
        .action_log(20)
        .unwrap()
        .into_iter()
        .find(|entry| entry.stream_id == Some(stream.id))
        .unwrap();
    assert_eq!(created_record.actor_device_id, Some(client_id));

    // Failing and malformed requests return correlated ApiErrors without dropping the socket.
    send_client(
        &mut ws,
        &ClientMessage::Request {
            id: 3,
            request: Box::new(Request::StreamDetail {
                stream_id: StreamId::generate(),
            }),
        },
    );
    expect_error(&mut ws, 3, ApiErrorKind::NotFound);
    let smuggled = json!({
        "type": "request",
        "id": 4,
        "request": {
            "method": "dispatch",
            "actor": "automation",
            "action": { "kind": "check_for_updates" }
        }
    });
    ws.send(Message::text(smuggled.to_string())).unwrap();
    expect_error(&mut ws, 4, ApiErrorKind::Invalid);

    drop(ws);
    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn bearer_auth_updates_device_name_and_revocation_disconnects_live_session() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);
    let client_id = DeviceId::generate();
    let grant = core
        .redeem_pairing_code(&pairing_code, client_id, "Field Laptop")
        .unwrap();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    let mut authed = connect_with_token(
        addr,
        core.app_version(),
        client_id,
        "Renamed Laptop",
        &grant.token,
    );
    let paired = core.list_paired_devices().unwrap();
    assert_eq!(paired.len(), 1);
    assert_eq!(paired[0].name, "Renamed Laptop");

    // Revoking the device immediately disconnects its live WebSocket and blocks reconnect.
    let _revoked = core
        .dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: client_id,
            },
        )
        .unwrap();
    assert!(matches!(
        recv_until(&mut authed, |msg| matches!(
            msg,
            ServerMessage::Disconnected { .. }
        )),
        ServerMessage::Disconnected {
            code: DisconnectCode::Revoked,
            ..
        }
    ));
    expect_ws_closed(&mut authed);

    let _err = send_hello_and_expect_error(
        addr,
        &hello_message(
            PROTOCOL_VERSION,
            core.app_version(),
            client_id,
            "Renamed Laptop",
            HelloAuth::Token { token: grant.token },
        ),
        HelloErrorCode::AuthFailed,
    );

    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn host_pushes_state_changed_and_stream_git_changed_notices() {
    let dir = tempfile::tempdir().unwrap();
    let d = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir.path(),
    );
    let core = Arc::new(Core::open(&dir.path().join("host.sqlite"), d).unwrap());
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);
    let client_id = DeviceId::generate();
    let grant = core
        .redeem_pairing_code(&pairing_code, client_id, "Watcher")
        .unwrap();

    let repo = make_repo(None, true);
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: path_of(&repo),
            },
        )
        .unwrap()
    else {
        panic!("expected RepositoryRegistered");
    };
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            create_stream_action("Git stream", Some(repository.id)),
        )
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let ActionOutcome::EnvironmentReady { environment, .. } = core
        .dispatch(
            Actor::Human,
            Action::EnsureEnvironment {
                stream_id: stream.id,
            },
        )
        .unwrap()
    else {
        panic!("expected EnvironmentReady");
    };
    let _seed = core.inspect_environment_and_probe(stream.id).unwrap();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let mut ws = connect_with_token(
        host.address(),
        core.app_version(),
        client_id,
        "Watcher",
        &grant.token,
    );

    // Local mutation on host pushes StateChanged to connected client.
    let _other = core
        .dispatch(Actor::Human, create_stream_action("Local change", None))
        .unwrap();
    assert!(matches!(
        recv_until(&mut ws, |msg| matches!(msg, ServerMessage::StateChanged)),
        ServerMessage::StateChanged
    ));

    // Dirtying the worktree and probing git pushes StreamGitChanged { stream_id }.
    std::fs::write(Path::new(&environment.path).join("dirty.txt"), "hello\n").unwrap();
    let (_inspection, git_changed) = core.inspect_environment_and_probe(stream.id).unwrap();
    assert!(git_changed);
    assert!(matches!(
        recv_until(&mut ws, |msg| matches!(
            msg,
            ServerMessage::StreamGitChanged { stream_id } if *stream_id == stream.id
        )),
        ServerMessage::StreamGitChanged { stream_id } if stream_id == stream.id
    ));

    drop(ws);
    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn remote_focus_is_additive_drives_pr_sync_and_clears_on_disconnect() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(github.clone(), clock.clone(), dir.path()),
        )
        .unwrap(),
    );
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);
    let client_id = DeviceId::generate();
    let grant = core
        .redeem_pairing_code(&pairing_code, client_id, "Laptop")
        .unwrap();

    let repo = make_repo(Some("https://github.com/acme/widgets.git"), true);
    let _registered = core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: path_of(&repo),
            },
        )
        .unwrap();
    let pr_a = github.add_pull_request("branch-a", "trunk", "PR A", false);
    let pr_b = github.add_pull_request("branch-b", "trunk", "PR B", false);
    let _initial = core.sync_pull_requests();
    let streams = core.list_streams().unwrap();
    let find_pr_stream = |number: u32| {
        let needle = format!("acme/widgets#{number}");
        streams
            .iter()
            .find(|s| s.origin_reference.as_deref() == Some(needle.as_str()))
            .unwrap()
            .stream
            .id
    };
    let stream_a = find_pr_stream(pr_a);
    let stream_b = find_pr_stream(pr_b);

    // Move both PRs into idle polling territory and focus stream A locally.
    clock.advance_millis(2 * 60 * 60 * 1000);
    let _idle_sync = core.sync_due();
    core.focus_stream(Some(stream_a));
    let _local_focus_sync = core.sync_due();
    assert_eq!(
        core.sync_due().checked,
        0,
        "neither PR should be due immediately"
    );

    // Remote client focuses stream B over WebSocket without disturbing local focus on stream A.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let mut ws = connect_with_token(
        host.address(),
        core.app_version(),
        client_id,
        "Laptop",
        &grant.token,
    );

    send_client(
        &mut ws,
        &ClientMessage::Request {
            id: 1,
            request: Box::new(Request::FocusStream {
                stream_id: Some(stream_b),
            }),
        },
    );
    assert!(matches!(
        recv_until(&mut ws, |msg| matches!(msg, ServerMessage::Response { id: 1, .. })),
        ServerMessage::Response { id: 1, response } if matches!(*response, Response::Unit)
    ));

    let focused = core.focused_streams();
    assert!(focused.contains(&stream_a));
    assert!(focused.contains(&stream_b));
    assert_eq!(
        core.sync_due().checked,
        1,
        "remote-focused PR B should be checked immediately"
    );

    // Closing the remote client automatically clears stream B while keeping local stream A.
    let _closed = ws.close(None);
    drop(ws);
    wait_until("remote focus clears on disconnect", || {
        let focused = core.focused_streams();
        focused.contains(&stream_a) && !focused.contains(&stream_b)
    });

    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn manager_starts_stops_and_disconnects_clients_on_config_toggle() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );

    let manager = RemoteHostManager::start_with_binder(
        Arc::clone(&core),
        Duration::from_millis(50),
        Box::new(|_core, _port| {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|error| error.to_string())
        }),
    )
    .unwrap();
    assert_eq!(core.remote_host_status(), RemoteHostStatus::Disabled);

    enable_host(&core);
    wait_until("manager starts listening", || {
        matches!(
            core.remote_host_status(),
            RemoteHostStatus::Listening { .. }
        )
    });
    let RemoteHostStatus::Listening { address } = core.remote_host_status() else {
        panic!("expected Listening");
    };
    let addr: SocketAddr = address.parse().unwrap();

    let pairing_code = create_pairing_code(&core);
    let client_id = DeviceId::generate();
    let (mut ws, _host, token) =
        pair_over_ws(addr, core.app_version(), client_id, "Laptop", pairing_code);

    // Disabling remote access disconnects live clients and stops the listener.
    let _disabled = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: false,
                port: None,
            },
        )
        .unwrap();
    expect_disconnected(&mut ws, DisconnectCode::HostDisabled);
    wait_until("manager returns to Disabled", || {
        core.remote_host_status() == RemoteHostStatus::Disabled
    });
    assert!(
        TcpStream::connect(addr).is_err(),
        "disabled listener should no longer accept connections"
    );

    // Re-enabling starts a fresh listener; dropping manager shuts down cleanly.
    enable_host(&core);
    wait_until("manager restarts listening", || {
        matches!(
            core.remote_host_status(),
            RemoteHostStatus::Listening { .. }
        )
    });
    let RemoteHostStatus::Listening { address } = core.remote_host_status() else {
        panic!("expected Listening");
    };
    let mut ws2 = connect_with_token(
        address.parse().unwrap(),
        core.app_version(),
        client_id,
        "Laptop",
        &token,
    );

    drop(manager);
    expect_disconnected(&mut ws2, DisconnectCode::HostShuttingDown);
    drop(ws2);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn stop_with_rejects_in_flight_handshake_without_hanging_or_burning_pairing_code() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    enable_host(&core);
    let pairing_code = create_pairing_code(&core);

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    // Complete the WebSocket upgrade so the host's connection worker is inside
    // `perform_handshake` (before `register_connection`) waiting for `Hello`,
    // and also open a second raw TCP socket stalled mid-HTTP-upgrade.
    let mut ws = connect_ws(addr);
    let mut stalled_upgrade = TcpStream::connect(addr).unwrap();
    stalled_upgrade
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n")
        .unwrap();

    // Start stopping the host while `remote_access_config.enabled` is still true
    // (as happens during app shutdown or a port-change restart). Both stalled
    // unauthenticated sockets must be interrupted immediately without waiting
    // for the handshake timeout or burning the pairing code.
    let (stopped_tx, stopped_rx) = mpsc::channel();
    let stop_thread = std::thread::spawn(move || {
        host.stop_with(
            DisconnectCode::HostShuttingDown,
            "The host is shutting down.",
        );
        let _sent = stopped_tx.send(());
    });

    stopped_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("RemoteHost::stop_with should interrupt stalled unauthenticated handshakes");
    stop_thread.join().unwrap();

    // The upgraded client either receives HelloError + close or sees immediate close.
    match read_frame(&mut ws) {
        Ok(Message::Text(text)) => {
            let reply: ServerMessage = serde_json::from_str(text.as_str()).unwrap();
            assert!(
                matches!(
                    reply,
                    ServerMessage::HelloError {
                        code: HelloErrorCode::ProtocolError,
                        ..
                    }
                ),
                "expected HelloError when stopping mid-handshake, got {reply:?}"
            );
            expect_ws_closed(&mut ws);
        }
        Ok(Message::Close(_))
        | Err(
            tungstenite::Error::ConnectionClosed
            | tungstenite::Error::AlreadyClosed
            | tungstenite::Error::Protocol(
                tungstenite::error::ProtocolError::ResetWithoutClosingHandshake,
            ),
        ) => {}
        Err(tungstenite::Error::Io(ref error))
            if matches!(
                error.kind(),
                ErrorKind::UnexpectedEof
                    | ErrorKind::ConnectionReset
                    | ErrorKind::BrokenPipe
                    | ErrorKind::ConnectionAborted
            ) => {}
        other => panic!("expected HelloError or socket closure, got {other:?}"),
    }
    drop(stalled_upgrade);

    // The pairing code must not have been burned by the interrupted handshake.
    let client_id = DeviceId::generate();
    assert!(core.list_paired_devices().unwrap().is_empty());
    let _grant = core
        .redeem_pairing_code(&pairing_code, client_id, "Mid-Handshake Laptop")
        .expect("pairing code should still be redeemable after stopping interrupted handshake");

    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn manager_notifies_observer_when_stopping_transitions_listening_to_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let (notify_tx, notify_rx) = mpsc::channel();
    let mut d = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir.path(),
    );
    d.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = notify_tx.send(());
    })));
    let core = Arc::new(Core::open(&dir.path().join("host.sqlite"), d).unwrap());

    let manager = RemoteHostManager::start_with_binder(
        Arc::clone(&core),
        Duration::from_millis(50),
        Box::new(|_core, _port| {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|error| error.to_string())
        }),
    )
    .unwrap();

    enable_host(&core);
    wait_until("manager listening", || {
        matches!(
            core.remote_host_status(),
            RemoteHostStatus::Listening { .. }
        )
    });
    while notify_rx.try_recv().is_ok() {}

    // Disabling must emit a change notification once the listener finishes stopping
    // and status transitions from Listening to Disabled.
    let _disabled = core
        .dispatch(
            Actor::Human,
            Action::SetRemoteAccessConfig {
                enabled: false,
                port: None,
            },
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        notify_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("observer must be notified when listener transitions to Disabled");
        if core.remote_host_status() == RemoteHostStatus::Disabled {
            break;
        }
    }

    drop(manager);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn failed_remote_action_notifies_host_and_remote_observers() {
    let dir = tempfile::tempdir().unwrap();
    let (local_tx, local_rx) = mpsc::channel();
    let mut d = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
        dir.path(),
    );
    d.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = local_tx.send(());
    })));
    let core = Arc::new(Core::open(&dir.path().join("host.sqlite"), d).unwrap());
    enable_host(&core);

    let caller_id = DeviceId::generate();
    let caller_grant = core
        .redeem_pairing_code(&create_pairing_code(&core), caller_id, "Caller")
        .unwrap();
    let observer_id = DeviceId::generate();
    let observer_grant = core
        .redeem_pairing_code(&create_pairing_code(&core), observer_id, "Observer")
        .unwrap();

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let mut caller = connect_with_token(
        host.address(),
        core.app_version(),
        caller_id,
        "Caller",
        &caller_grant.token,
    );
    let mut observer = connect_with_token(
        host.address(),
        core.app_version(),
        observer_id,
        "Observer",
        &observer_grant.token,
    );
    while local_rx.try_recv().is_ok() {}

    // A failing remote dispatch still logs action failure (and may persist state like
    // preview cleanup errors), so both the host UI and other remote observers must be notified.
    send_client(
        &mut caller,
        &ClientMessage::Request {
            id: 1,
            request: Box::new(Request::Dispatch {
                action: Box::new(Action::StopPreview {
                    stream_id: StreamId::generate(),
                    server_id: None,
                    teardown_command: None,
                }),
            }),
        },
    );
    expect_error(&mut caller, 1, ApiErrorKind::NotFound);
    local_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("host local UI should be notified after failed remote dispatch");
    assert!(matches!(
        recv_until(&mut observer, |msg| matches!(
            msg,
            ServerMessage::StateChanged
        )),
        ServerMessage::StateChanged
    ));

    drop(caller);
    drop(observer);
    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn empty_source_poll_clearing_prior_error_notifies_observers() {
    use mergetray_core::triggers::sources::GithubWatch;

    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let (notify_tx, notify_rx) = mpsc::channel();
    let mut d = deps(github.clone(), clock.clone(), dir.path());
    d.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = notify_tx.send(());
    })));
    let core = Core::open(&dir.path().join("host.sqlite"), d).unwrap();

    let repo = make_repo(Some("https://github.com/acme/recover.git"), true);
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: path_of(&repo),
            },
        )
        .unwrap()
    else {
        panic!("expected RepositoryRegistered");
    };
    let _trigger = core
        .dispatch(
            Actor::Human,
            Action::CreateTrigger {
                definition: triggers::named("Recovery watch"),
                source: triggers::github(repository.id, GithubWatch::ReleasePublished, true),
            },
        )
        .unwrap();

    let api_path = "repos/acme/recover/releases?per_page=30";
    let _prev = github
        .api
        .lock()
        .unwrap()
        .insert(api_path.to_owned(), Err("502 Bad Gateway".to_owned()));
    let failed_pass = core.poll_sources();
    assert_eq!(failed_pass.failed, 1);
    while notify_rx.try_recv().is_ok() {}

    // Next poll succeeds with 0 new items, clearing the recorded error and failure count.
    let _prev = github
        .api
        .lock()
        .unwrap()
        .insert(api_path.to_owned(), Ok(json!([])));
    clock.advance_millis(60 * 60 * 1000);
    let recovered_pass = core.poll_sources();
    assert_eq!(recovered_pass.delivered, 0);
    assert_eq!(recovered_pass.failed, 0);
    notify_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("clearing a prior source poll error must notify observers");
    core.shutdown();
}

#[test]
fn re_pairing_disconnects_previous_session_for_same_device() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    enable_host(&core);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    let client_id = DeviceId::generate();
    let (mut old_ws, _host, old_token) = pair_over_ws(
        addr,
        core.app_version(),
        client_id,
        "Laptop",
        create_pairing_code(&core),
    );
    let (mut new_ws, _host, new_token) = pair_over_ws(
        addr,
        core.app_version(),
        client_id,
        "Laptop",
        create_pairing_code(&core),
    );
    assert_ne!(old_token, new_token);

    // The superseded session using the old credential is disconnected immediately,
    // while the newly paired session remains connected and functional.
    expect_disconnected(&mut old_ws, DisconnectCode::Revoked);
    send_client(&mut new_ws, &ClientMessage::Ping { seq: Some(9) });
    assert!(matches!(
        recv_until(&mut new_ws, |msg| matches!(msg, ServerMessage::Pong { .. })),
        ServerMessage::Pong { seq: Some(9) }
    ));

    drop(new_ws);
    drop(host);
    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

fn spawn_pong_flooder(
    ws: &TestWs,
) -> (
    Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
) {
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let mut writer = ws.get_ref().try_clone().unwrap();
    // Masked empty Pong frame (FIN=1, opcode=0xA, MASK=1, len=0, mask=0).
    let pong_chunk = [0x8A_u8, 0x80, 0x00, 0x00, 0x00, 0x00].repeat(64);
    let handle = std::thread::spawn(move || {
        while !worker_stop.load(std::sync::atomic::Ordering::Acquire) {
            if writer.write_all(&pong_chunk).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    (stop, handle)
}

#[test]
fn revocation_and_shutdown_disconnect_peer_flooding_pong_frames() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    enable_host(&core);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
    let addr = host.address();

    let client_id = DeviceId::generate();
    let (mut ws, _host, _token) = pair_over_ws(
        addr,
        core.app_version(),
        client_id,
        "Pong Flooder",
        create_pairing_code(&core),
    );
    let (stop_a, flooder_a) = spawn_pong_flooder(&ws);
    std::thread::sleep(Duration::from_millis(30));
    let _revoked = core
        .dispatch(
            Actor::Human,
            Action::RevokePairedDevice {
                device_id: client_id,
            },
        )
        .unwrap();
    expect_disconnected(&mut ws, DisconnectCode::Revoked);
    stop_a.store(true, std::sync::atomic::Ordering::Release);
    flooder_a.join().unwrap();
    drop(ws);

    // Also verify host shutdown is not starved by a Pong-flooding peer.
    let (mut ws_b, _host, _token_b) = pair_over_ws(
        addr,
        core.app_version(),
        DeviceId::generate(),
        "Pong Flooder 2",
        create_pairing_code(&core),
    );
    let (stop_b, flooder_b) = spawn_pong_flooder(&ws_b);
    std::thread::sleep(Duration::from_millis(30));
    let (stopped_tx, stopped_rx) = mpsc::channel();
    let stop_thread = std::thread::spawn(move || {
        host.shutdown();
        let _sent = stopped_tx.send(());
    });
    stopped_rx
        .recv_timeout(Duration::from_secs(3))
        .expect("host shutdown must not be starved by inbound Pong flood");
    stop_thread.join().unwrap();
    expect_disconnected(&mut ws_b, DisconnectCode::HostShuttingDown);
    stop_b.store(true, std::sync::atomic::Ordering::Release);
    flooder_b.join().unwrap();
    drop(ws_b);

    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

#[test]
fn stop_with_immediately_after_hello_ok_delivers_disconnected() {
    let dir = tempfile::tempdir().unwrap();
    let core = Arc::new(
        Core::open(
            &dir.path().join("host.sqlite"),
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(50_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    enable_host(&core);
    let client_id = DeviceId::generate();
    let grant = core
        .redeem_pairing_code(&create_pairing_code(&core), client_id, "Laptop")
        .unwrap();

    for _ in 0..40 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut host = RemoteHost::serve_listener(Arc::clone(&core), listener).unwrap();
        let mut ws = connect_with_token(
            host.address(),
            core.app_version(),
            client_id,
            "Laptop",
            &grant.token,
        );
        host.stop_with(
            DisconnectCode::HostShuttingDown,
            "The host is shutting down.",
        );
        expect_disconnected(&mut ws, DisconnectCode::HostShuttingDown);
        drop(ws);
    }

    core.shutdown();
    assert_eq!(Arc::strong_count(&core), 1);
}

fn start_host(core: &Arc<Core>) -> RemoteHost {
    enable_host(core);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    RemoteHost::serve_listener(Arc::clone(core), listener).unwrap()
}

/// Attaches a channel and returns whether it's live, skipping its first output.
fn attach_terminal(ws: &mut TestWs, id: u64, terminal_id: TerminalId) -> bool {
    send_client(
        ws,
        &ClientMessage::AttachTerminal {
            id,
            terminal_id,
            resume: false,
        },
    );
    match recv_until(
        ws,
        |msg| matches!(msg, ServerMessage::TerminalAttached { id: rid, .. } if *rid == id),
    ) {
        ServerMessage::TerminalAttached { attached, .. } => attached,
        other => panic!("expected TerminalAttached({id}), got {other:?}"),
    }
}

#[test]
fn a_stalled_terminal_viewer_blocks_nothing_and_catches_up() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Noisy terminal", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let mut host = start_host(&h.core);
    let (mut ws, _, _) = pair_over_ws(
        host.address(),
        h.core.app_version(),
        DeviceId::generate(),
        "Slow viewer",
        create_pairing_code(&h.core),
    );
    assert!(attach_terminal(&mut ws, 1, terminal.id));

    // Print several megabytes while the viewer reads nothing.
    h.core
        .write_terminal(
            terminal.id,
            b"yes 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef | head -n 120000; echo done-flood\n",
        )
        .unwrap();
    wait_until("the shell finishes despite the stalled viewer", || {
        h.terminal(stream, terminal.id)
            .tail
            .iter()
            .any(|line| line.starts_with("done-flood"))
    });

    // Reading again, the viewer reaches the end on the same connection.
    let mut output = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !String::from_utf8_lossy(&output).contains("\ndone-flood") {
        assert!(Instant::now() < deadline, "the viewer never caught up");
        match recv_server(&mut ws) {
            ServerMessage::TerminalEvent {
                event: TerminalEvent::Output { data },
                ..
            } => output.extend(BASE64.decode(data).unwrap()),
            ServerMessage::Disconnected { message, .. } => panic!("disconnected: {message}"),
            _ => {}
        }
    }
    assert!(matches!(
        send_request(&mut ws, 2, Request::DeviceIdentity),
        Response::DeviceIdentity(_)
    ));
    host.shutdown();
}

#[test]
fn a_reply_too_large_to_send_is_an_error_and_keeps_the_connection() {
    let h = harness();
    let folder = tempfile::tempdir().unwrap();
    // Within the 20 MB image limit, but over 16 MiB once encoded.
    let image = folder.path().join("large.png");
    std::fs::File::create(&image)
        .unwrap()
        .set_len(13 * 1024 * 1024)
        .unwrap();
    let mut host = start_host(&h.core);
    let (mut ws, _, _) = pair_over_ws(
        host.address(),
        h.core.app_version(),
        DeviceId::generate(),
        "Laptop",
        create_pairing_code(&h.core),
    );

    send_client(
        &mut ws,
        &ClientMessage::Request {
            id: 1,
            request: Box::new(Request::AttachedImage {
                path: image.to_str().unwrap().to_owned(),
            }),
        },
    );
    expect_error(&mut ws, 1, ApiErrorKind::Invalid);

    assert!(matches!(
        send_request(&mut ws, 2, Request::DeviceIdentity),
        Response::DeviceIdentity(_)
    ));
    host.shutdown();
}

#[test]
fn terminals_taken_from_a_connection_free_their_channels() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Contested terminal", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let mut host = start_host(&h.core);
    let (mut ws, _, _) = pair_over_ws(
        host.address(),
        h.core.app_version(),
        DeviceId::generate(),
        "Laptop",
        create_pairing_code(&h.core),
    );
    let at_host = Arc::new(environments::Viewer::default());
    // More times than one connection may have channels.
    for id in 1..=70 {
        assert!(attach_terminal(&mut ws, id, terminal.id), "attach {id}");
        let _token = h
            .core
            .attach_terminal(terminal.id, &at_host.sink())
            .unwrap();
        let _taken = recv_until(&mut ws, |msg| {
            matches!(
                msg,
                ServerMessage::TerminalEvent {
                    event: TerminalEvent::TakenOver { .. },
                    ..
                }
            )
        });
    }
    host.shutdown();
}

#[test]
fn remote_host_queues_request_bursts_above_in_flight_limit() {
    let h = harness();
    let _stream = h.create("Burst target", None, None);
    let mut host = start_host(&h.core);
    let (mut ws, _, _) = pair_over_ws(
        host.address(),
        h.core.app_version(),
        DeviceId::generate(),
        "Laptop",
        create_pairing_code(&h.core),
    );

    // Send a burst well above MAX_IN_FLIGHT_REQUESTS (8) without waiting between frames,
    // mirroring a view transition + action refresh from the desktop interface.
    let burst_count: u64 = 24;
    for id in 1..=burst_count {
        let request = if id % 2 == 0 {
            Request::ListStreams
        } else {
            Request::DeviceIdentity
        };
        send_client(
            &mut ws,
            &ClientMessage::Request {
                id,
                request: Box::new(request),
            },
        );
    }

    let mut received = std::collections::HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while received.len() < usize::try_from(burst_count).unwrap() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for burst replies"
        );
        match recv_server(&mut ws) {
            ServerMessage::Response { id, response } => {
                if id % 2 == 0 {
                    assert!(
                        matches!(*response, Response::Streams(ref streams) if streams.len() == 1),
                        "expected 1 stream for request {id}, got {response:?}"
                    );
                } else {
                    assert!(
                        matches!(*response, Response::DeviceIdentity(_)),
                        "expected DeviceIdentity for request {id}, got {response:?}"
                    );
                }
                assert!(received.insert(id), "duplicate reply for request {id}");
            }
            ServerMessage::Error { id, error } => {
                panic!("request {id} unexpectedly failed during burst: {error:?}");
            }
            ServerMessage::StateChanged | ServerMessage::StreamGitChanged { .. } => {}
            other => panic!("unexpected frame during burst: {other:?}"),
        }
    }

    host.shutdown();
}
