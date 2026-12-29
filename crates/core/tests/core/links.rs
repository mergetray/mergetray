//! Local triggers: `mergetray://` links and the `mergetray open` and
//! `mergetray hook` commands, against a running core's control socket.

use mergetray_core::actions::ActorKind;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::TriggerId;
use mergetray_core::links::{OpenHandler, OpenTarget, SettingsSection, StreamTab, run_command};
use mergetray_core::triggers::sources::TriggerSource;
use mergetray_core::triggers::{DeliveryStatus, MatchRule, TriggerDefinition};

use super::triggers::{SECRET, link, named};
use super::*;

fn alerts() -> TriggerDefinition {
    TriggerDefinition {
        match_rule: Some(MatchRule::Equals {
            path: "status".to_owned(),
            equals: "firing".to_owned(),
        }),
        ..named("Alerts")
    }
}

/// A harness whose window records what it was asked to open.
pub(super) fn windowed() -> (Harness, Arc<Mutex<Vec<OpenTarget>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let record = Arc::clone(&opened);
    let core = Arc::new(
        Core::open_in_memory(CoreDeps {
            on_open: Some(OpenHandler(Arc::new(move |target| {
                record.lock().unwrap().push(target);
            }))),
            ..deps(github.clone(), clock.clone(), worktrees.path())
        })
        .unwrap(),
    );
    let h = Harness {
        core,
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    };
    (h, opened)
}

/// A trigger that takes links and commands, and its link source.
fn with_link(h: &Harness, definition: TriggerDefinition) -> (TriggerId, TriggerSource) {
    let trigger = h.create_trigger(definition, link()).unwrap();
    (trigger.id, h.first_source(trigger.id))
}

fn command(socket: &Path, line: &str) -> Result<String, String> {
    let args: Vec<String> = line.split(' ').map(ToOwned::to_owned).collect();
    run_command(&args, socket, &mut std::io::empty())
}

#[test]
fn hook_command_delivers_through_the_control_socket_as_the_link_source() {
    let h = harness();
    let (trigger, source) = with_link(&h, alerts());
    let socket = h.worktrees.path().join("links.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let delivered = command(
        &socket,
        &format!("hook {trigger} --token {SECRET} id=d-1 status=firing"),
    );
    assert_eq!(delivered.as_deref(), Ok("Delivered to Alerts."));
    let record = &h.core.action_log(1).unwrap()[0];
    assert_eq!(record.kind, "receive_external_event");
    assert_eq!(record.actor, ActorKind::External);
    assert_eq!(record.actor_trigger_id, Some(trigger));
    assert_eq!(record.actor_source_id, Some(source.id));
    let deliveries = h.core.trigger_deliveries(trigger, 10).unwrap();
    assert_eq!(deliveries[0].status, Some(DeliveryStatus::Accepted));
    assert!(
        deliveries[0]
            .external_id
            .as_deref()
            .is_some_and(|id| id.starts_with("link:")),
        "the link source names each call"
    );
    match &deliveries[0].event.as_ref().unwrap().payload {
        EventPayload::ExternalEventReceived { payload, .. } => {
            assert_eq!(
                payload,
                &serde_json::json!({"id": "d-1", "status": "firing"})
            );
        }
        other => panic!("unexpected payload {other:?}"),
    }

    // Nothing retries a command, so the same one twice runs twice. The
    // trigger's match rule still applies.
    let repeat = command(
        &socket,
        &format!("hook {trigger} --token {SECRET} id=d-1 status=firing"),
    );
    assert_eq!(repeat.as_deref(), Ok("Delivered to Alerts."));
    let resolved = command(
        &socket,
        &format!("hook {trigger} --token {SECRET} id=d-2 status=resolved"),
    );
    assert!(resolved.unwrap().contains("didn't match"));

    // A wrong token is rejected and recorded as such; a missing one never
    // reaches the trigger.
    let rejected = command(&socket, &format!("hook {trigger} --token nope id=d-3"));
    assert_eq!(
        rejected,
        Err("Alerts rejected the delivery: The token doesn't match.".to_owned())
    );
    assert_eq!(
        h.core.trigger_deliveries(trigger, 10).unwrap()[0].status,
        Some(DeliveryStatus::Rejected)
    );
    let missing = command(&socket, &format!("hook {trigger} id=d-4")).unwrap_err();
    assert!(missing.contains("need its token"), "{missing}");
    let unknown = command(
        &socket,
        &format!("hook {} --token {SECRET}", TriggerId::generate()),
    )
    .unwrap_err();
    assert!(unknown.contains("does not exist"), "{unknown}");
    assert_eq!(h.core.trigger_deliveries(trigger, 10).unwrap().len(), 4);

    // A paused link source rejects calls.
    let _paused = h
        .source_action(Action::PauseTriggerSource {
            source_id: source.id,
        })
        .unwrap();
    let paused = command(
        &socket,
        &format!("hook {trigger} --token {SECRET} status=firing"),
    );
    assert_eq!(
        paused,
        Err("Alerts rejected the delivery: This source is paused.".to_owned())
    );
}

#[test]
fn open_command_opens_streams_and_settings_in_the_window() {
    let (h, opened) = windowed();
    let stream = h.create("Checkout", None, None);
    let socket = h.worktrees.path().join("links.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    assert!(command(&socket, &format!("open {stream}")).is_ok());
    assert!(command(&socket, "open mergetray://settings/triggers").is_ok());
    let missing = command(&socket, &format!("open {}", StreamId::generate())).unwrap_err();
    assert!(missing.contains("does not exist"), "{missing}");
    let unknown = command(&socket, "open mergetray://shell/rm").unwrap_err();
    assert!(unknown.contains("Unknown link"), "{unknown}");
    assert_eq!(
        *opened.lock().unwrap(),
        vec![
            OpenTarget::Stream {
                stream_id: stream,
                tab: None,
                session_id: None,
                file: None,
            },
            OpenTarget::Settings {
                section: Some(SettingsSection::Triggers)
            },
        ]
    );
    // Opening a view is not an action: nothing is logged.
    assert!(
        h.core
            .action_log(10)
            .unwrap()
            .iter()
            .all(|record| record.kind == "create_stream")
    );
}

#[test]
fn open_command_still_opens_the_oracle_stream() {
    // Only the Oracle's open_stream tool refuses its own stream; links and
    // `mergetray open` reach the window for any stream.
    let (h, opened) = windowed();
    let oracle = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let socket = h.worktrees.path().join("links.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    assert!(command(&socket, &format!("open {oracle}")).is_ok());
    assert!(command(&socket, &format!("open mergetray://stream/{oracle}")).is_ok());
    let stream = OpenTarget::Stream {
        stream_id: oracle,
        tab: None,
        session_id: None,
        file: None,
    };
    assert_eq!(*opened.lock().unwrap(), vec![stream.clone(), stream]);
}

#[test]
fn control_socket_protects_live_sockets_and_non_sockets_and_reclaims_stale_ones() {
    use std::os::unix::fs::PermissionsExt as _;

    let (h, _opened) = windowed();
    let dir = tempfile::tempdir().unwrap();

    // Refuse to unlink a regular file or symlink at the socket path.
    let regular = dir.path().join("regular.sock");
    std::fs::write(&regular, b"keep").unwrap();
    let err = ControlServer::start(Arc::clone(&h.core), regular.clone()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&regular).unwrap(), b"keep");

    let link_path = dir.path().join("link.sock");
    std::os::unix::fs::symlink(&regular, &link_path).unwrap();
    let err = ControlServer::start(Arc::clone(&h.core), link_path.clone()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert!(
        std::fs::symlink_metadata(&link_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read(&regular).unwrap(), b"keep");

    // Reclaim a stale socket left behind after a crash, with 0600 permissions.
    // Bind without listening: binding and dropping a `UnixListener` isn't
    // stale on macOS while parallel tests spawn processes, because a child
    // can inherit the listening descriptor before close-on-exec is set.
    let socket = dir.path().join("live.control.sock");
    let stale = nix::sys::socket::socket(
        nix::sys::socket::AddressFamily::Unix,
        nix::sys::socket::SockType::Stream,
        nix::sys::socket::SockFlag::empty(),
        None,
    )
    .unwrap();
    nix::sys::socket::bind(
        std::os::fd::AsRawFd::as_raw_fd(&stale),
        &nix::sys::socket::UnixAddr::new(&socket).unwrap(),
    )
    .unwrap();
    drop(stale);
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let mode = std::fs::symlink_metadata(&socket)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    // Refuse to clobber a live server's socket, and leave the live server working.
    let err = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
    assert!(command(&socket, "open mergetray://settings").is_ok());

    drop(server);
    assert!(!socket.exists());
}

#[test]
fn control_socket_caps_concurrent_connections() {
    use std::io::{Read as _, Write as _};
    use std::os::unix::net::UnixStream;

    let (h, _opened) = windowed();
    let socket = h.worktrees.path().join("capped.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Hold enough idle connections open to saturate the worker cap.
    let mut held = Vec::new();
    for _ in 0..32 {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(b"{").unwrap();
        held.push(stream);
    }
    // Wait briefly until the accept loop has dispatched the held connections.
    let mut rejected = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let mut probe = UnixStream::connect(&socket).unwrap();
        probe
            .set_read_timeout(Some(Duration::from_millis(250)))
            .unwrap();
        let _written =
            probe.write_all(b"{\"link\":{\"open\":{\"kind\":\"settings\",\"section\":null}}}");
        let _shut = probe.shutdown(std::net::Shutdown::Write);
        let mut reply = String::new();
        if probe.read_to_string(&mut reply).is_ok() && reply.contains("busy") {
            rejected = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(rejected, "expected 33rd connection to be rejected as busy");

    // Releasing held connections restores normal service.
    held.clear();
    wait_until("control socket accepts again", || {
        command(&socket, "open mergetray://settings").is_ok()
    });
}

#[test]
fn a_stream_opens_at_a_file_in_code_and_a_file_never_opens_in_sessions() {
    let (h, opened) = windowed();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let at_file = OpenTarget::Stream {
        stream_id: stream,
        tab: Some(StreamTab::Code),
        session_id: None,
        file: Some("src/app/page.tsx".to_owned()),
    };
    let said = h.core.open_target(&at_file).unwrap();
    assert!(said.contains("Code"), "{said}");
    assert_eq!(*opened.lock().unwrap(), vec![at_file]);

    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    for wrong in [
        OpenTarget::Stream {
            stream_id: stream,
            tab: None,
            session_id: Some(session.id),
            file: Some("src/app/page.tsx".to_owned()),
        },
        OpenTarget::Stream {
            stream_id: stream,
            tab: Some(StreamTab::Context),
            session_id: None,
            file: Some("src/app/page.tsx".to_owned()),
        },
    ] {
        let error = h.core.open_target(&wrong).unwrap_err();
        assert!(error.to_string().contains("Code"), "{error}");
    }
}
