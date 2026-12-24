//! Native previews: a server that prints `MERGETRAY_PREVIEW_SIMULATOR=<udid>`
//! runs in an iOS Simulator, which Design shows and drives through `AXe`.
//!
//! Tests never touch a real simulator: `xcrun` is `fake-xcrun` and `axe` is
//! `fake-axe`, which logs each call under the fake state directory.

use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::ServerId;
use mergetray_core::previews::{PreviewTarget, ServerState};
use mergetray_core::sessions::SessionState;
use mergetray_core::simulator::{SimulatorButton, SimulatorFeed, SimulatorInput};
use serde_json::json;

use super::external_actions::{body, read_thread_token, tool};

use super::*;

/// A fresh device id, so tests running side by side keep their own logs.
fn new_udid() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

/// A server that boots nothing: it only says which simulator it runs in.
fn simulator_server(udid: &str) -> String {
    format!("printf 'Building…\\nMERGETRAY_PREVIEW_SIMULATOR={udid}\\n'; exec sleep 30")
}

fn axe_log(udid: &str) -> Vec<String> {
    std::fs::read_to_string(fake_state_dir("mergetray-fake-axe").join(format!("{udid}.log")))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// A stream running one simulator server, once it said which device it runs,
/// and the repository it runs from, which lives as long as it's kept.
fn running_simulator(h: &Harness, udid: &str) -> (StreamId, ServerId, CloneFixture) {
    let fixture = h.register_clone("widgets");
    let stream = h.create("App", Some(fixture.repository), None);
    let _saved = h
        .dispatch(Action::SetRepositoryServers {
            repository_id: fixture.repository,
            servers: vec![mergetray_core::previews::ServerSpec {
                id: None,
                name: "iOS app".to_owned(),
                command: simulator_server(udid),
                teardown_command: String::new(),
                url: String::new(),
            }],
        })
        .unwrap();
    let only = |stream| {
        h.core
            .stream_previews(stream)
            .unwrap()
            .servers
            .into_iter()
            .next()
            .unwrap()
    };
    let server = only(stream).server.id;
    let _started = h
        .dispatch(Action::StartPreview {
            stream_id: stream,
            server_id: server,
            rows: 24,
            cols: 100,
        })
        .unwrap();
    wait_until("the server to name its simulator", || {
        matches!(only(stream).state, ServerState::Running { .. })
    });
    (stream, server, fixture)
}

#[test]
fn a_simulator_marker_makes_the_server_run_in_that_simulator() {
    let h = harness();
    let udid = new_udid();
    let (stream, _server, _fixture) = running_simulator(&h, &udid);
    let ServerState::Running { target, .. } = h.core.stream_previews(stream).unwrap().servers[0]
        .state
        .clone()
    else {
        panic!("expected a running server");
    };
    assert_eq!(target, PreviewTarget::Simulator { udid: udid.clone() });
    // Saved with the terminal's output, which is written a little later.
    wait_until("the simulator to be recorded", || {
        h.detail(stream).events.iter().any(|event| {
            matches!(
                &event.payload,
                EventPayload::PreviewSimulatorDiscovered { udid: found } if *found == udid
            )
        })
    });
}

#[test]
fn a_marker_that_is_not_a_device_id_is_ignored() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("App", Some(fixture.repository), None);
    let _saved = h
        .dispatch(Action::SetRepositoryServers {
            repository_id: fixture.repository,
            servers: vec![mergetray_core::previews::ServerSpec {
                id: None,
                name: "iOS app".to_owned(),
                command: "printf 'MERGETRAY_PREVIEW_SIMULATOR=$(rm -rf)\\nready\\n'; exec sleep 30"
                    .to_owned(),
                teardown_command: String::new(),
                url: String::new(),
            }],
        })
        .unwrap();
    let server = h.core.stream_previews(stream).unwrap().servers[0].server.id;
    let _started = h
        .dispatch(Action::StartPreview {
            stream_id: stream,
            server_id: server,
            rows: 24,
            cols: 100,
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(matches!(
        h.core.stream_previews(stream).unwrap().servers[0].state,
        ServerState::Starting { .. }
    ));
}

#[test]
fn input_runs_axe_against_the_streams_simulator_and_is_logged() {
    let h = harness();
    let udid = new_udid();
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    for input in [
        SimulatorInput::Tap { x: 120, y: 300 },
        SimulatorInput::Swipe {
            from_x: 200,
            from_y: 700,
            to_x: 200,
            to_y: 200,
        },
        SimulatorInput::LongPress {
            x: 10,
            y: 20,
            millis: 1500,
        },
        SimulatorInput::Type {
            text: "Hello, 'world'".to_owned(),
        },
        SimulatorInput::Key { keycode: 42 },
        SimulatorInput::Button {
            button: SimulatorButton::Home,
        },
    ] {
        let outcome = h
            .dispatch(Action::SimulatorInput {
                stream_id: stream,
                server_id: server,
                input,
            })
            .unwrap();
        assert!(matches!(outcome, ActionOutcome::SimulatorInputSent { .. }));
    }
    assert_eq!(
        axe_log(&udid),
        [
            format!("tap -x 120 -y 300 --udid {udid}"),
            format!("swipe --start-x 200 --start-y 700 --end-x 200 --end-y 200 --udid {udid}"),
            format!("touch -x 10 -y 20 --down --up --delay 1.5 --udid {udid}"),
            format!("type --udid {udid} -- Hello, 'world'"),
            format!("key 42 --udid {udid}"),
            format!("button home --udid {udid}"),
        ]
    );
    let logged = h.log("simulator_input");
    assert_eq!(logged.len(), 6);
    assert!(
        logged
            .iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );
    assert_eq!(logged[0].arguments["input"]["kind"], "button");
}

#[test]
fn inputs_reach_the_simulator_one_at_a_time_in_order() {
    let h = harness();
    let udid = new_udid();
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    let typing = fake_state_dir("mergetray-fake-axe").join(format!("{udid}.typing"));
    let core = Arc::clone(&h.core);
    let typed = std::thread::spawn(move || {
        core.dispatch(
            Actor::Human,
            Action::SimulatorInput {
                stream_id: stream,
                server_id: server,
                input: SimulatorInput::Type {
                    text: "hello".to_owned(),
                },
            },
        )
    });
    // `type` is still running (the fake waits before logging), so Return
    // must wait for it rather than land first.
    wait_until("AXe to start typing", || typing.exists());
    let _returned = h
        .dispatch(Action::SimulatorInput {
            stream_id: stream,
            server_id: server,
            input: SimulatorInput::Key { keycode: 40 },
        })
        .unwrap();
    let _typed = typed.join().unwrap().unwrap();
    assert_eq!(
        axe_log(&udid),
        [
            format!("type --udid {udid} -- hello"),
            format!("key 40 --udid {udid}"),
        ]
    );
}

#[test]
fn agents_cannot_drive_another_streams_simulator() {
    let h = harness();
    let udid = new_udid();
    let (theirs, server, fixture) = running_simulator(&h, &udid);
    let mine = h.create("Other", Some(fixture.repository), None);
    let (session, _) = h.start_session(mine, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let refused = h.core.dispatch(
        Actor::Agent {
            session_id: session.id,
        },
        Action::SimulatorInput {
            stream_id: theirs,
            server_id: server,
            input: SimulatorInput::Tap { x: 1, y: 1 },
        },
    );
    assert!(refused.is_err(), "{refused:?}");
    assert!(axe_log(&udid).is_empty(), "{:?}", axe_log(&udid));
}

#[test]
fn a_viewer_that_stops_on_its_own_says_so() {
    let h = harness();
    // Screenshots of a `DEAD…` device always fail.
    let udid = format!("DEAD{}", new_udid().get(4..).unwrap());
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    let feeds = Arc::new(Mutex::new(Vec::new()));
    let sink: mergetray_core::simulator::FrameSink = {
        let feeds = Arc::clone(&feeds);
        Arc::new(move |feed| {
            feeds.lock().unwrap().push(feed);
            Ok(())
        })
    };
    let token = h.core.attach_simulator(stream, server, sink).unwrap();
    wait_until("the viewer to stop", || !feeds.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(600));
    let feeds = feeds.lock().unwrap().clone();
    assert_eq!(feeds.len(), 1, "{feeds:?}");
    assert!(
        matches!(&feeds[0], SimulatorFeed::Stopped { reason } if reason.contains("stopped sending")),
        "{feeds:?}"
    );
    // It already left; detaching is harmless.
    h.core.detach_simulator(token).unwrap();
}

#[test]
fn input_without_axe_says_how_to_install_it_and_the_screen_still_shows() {
    let h = harness_with_tools(|tools| tools.axe = None);
    let udid = new_udid();
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    let error = h
        .dispatch(Action::SimulatorInput {
            stream_id: stream,
            server_id: server,
            input: SimulatorInput::Tap { x: 1, y: 1 },
        })
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("brew install cameroncooke/axe/axe"),
        "{error}"
    );
    assert_eq!(h.log("simulator_input")[0].status, ActionStatus::Failed);
    let device = h.core.simulator_device(stream, server).unwrap();
    assert!(!device.input_available);
    assert!(
        !h.core
            .simulator_screenshot(stream, server)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn input_is_refused_for_a_server_that_is_not_running_in_a_simulator() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Web", Some(fixture.repository), None);
    let _saved = h
        .dispatch(Action::SetRepositoryServers {
            repository_id: fixture.repository,
            servers: vec![mergetray_core::previews::ServerSpec {
                id: None,
                name: "Web".to_owned(),
                command: "printf 'http://localhost:4199/\\n'; exec sleep 30".to_owned(),
                teardown_command: String::new(),
                url: String::new(),
            }],
        })
        .unwrap();
    let server = h.core.stream_previews(stream).unwrap().servers[0].server.id;
    let error = h
        .dispatch(Action::SimulatorInput {
            stream_id: stream,
            server_id: server,
            input: SimulatorInput::Tap { x: 1, y: 1 },
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("isn't running in a simulator"),
        "{error}"
    );
}

#[test]
fn the_device_reports_its_screen_and_frames_stream_until_detached() {
    let h = harness();
    let udid = new_udid();
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    let device = h.core.simulator_device(stream, server).unwrap();
    assert_eq!(device.udid, udid);
    assert_eq!(device.name, "iPhone 17 Pro");
    assert!(device.input_available);
    // The fake has no profile, so the screen comes from a screenshot at 3x.
    assert_eq!(device.screen.width, 402);
    assert_eq!(device.screen.height, 874);
    assert_eq!(device.screen.scale, 3);
    assert!(device.chrome.is_none());

    let frames = Arc::new(Mutex::new(Vec::new()));
    let sink: mergetray_core::simulator::FrameSink = {
        let frames = Arc::clone(&frames);
        Arc::new(move |feed| {
            if let SimulatorFeed::Frame { frame } = feed {
                frames.lock().unwrap().push(frame);
            }
            Ok(())
        })
    };
    let token = h.core.attach_simulator(stream, server, sink).unwrap();
    wait_until("two frames", || frames.lock().unwrap().len() >= 2);
    h.core.detach_simulator(token).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let count = frames.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(
        frames.lock().unwrap().len(),
        count,
        "frames after detaching"
    );
    let first = frames.lock().unwrap()[0].clone();
    assert!(first.jpeg.starts_with("/9j/"), "{}", first.jpeg);
}

#[test]
fn agents_screenshot_and_tap_their_own_streams_simulator() {
    let h = harness();
    let udid = new_udid();
    let (stream, _server, _fixture) = running_simulator(&h, &udid);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let params = sessions::thread_start_params(&session);
    let token = &read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let shot = tool(&socket, token, "simulator_screenshot", &json!({}));
    assert_eq!(shot.pointer("/result/content/0/type").unwrap(), "image");
    assert_eq!(
        shot.pointer("/result/content/0/mimeType").unwrap(),
        "image/jpeg"
    );
    let described = shot
        .pointer("/result/content/1/text")
        .unwrap()
        .as_str()
        .unwrap();
    assert!(described.contains("402"), "{described}");

    let tapped = body(&tool(
        &socket,
        token,
        "simulator_input",
        &json!({"input": {"kind": "tap", "x": 50, "y": 60}}),
    ));
    assert_eq!(tapped["sent"], true);
    assert_eq!(axe_log(&udid), [format!("tap -x 50 -y 60 --udid {udid}")]);
    let action = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(action.kind, "simulator_input");
    assert_eq!(action.actor, ActorKind::Agent);
    assert_eq!(action.actor_session_id, Some(session.id));
}

#[test]
fn agents_without_a_running_simulator_get_a_plain_error() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Nothing running", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let params = sessions::thread_start_params(&session);
    let token = &read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let shot = tool(&socket, token, "simulator_screenshot", &json!({}));
    assert_eq!(shot["result"]["isError"], true);
    assert!(
        shot.to_string()
            .contains("No server is running in a simulator"),
        "{shot}"
    );
}

/// Against a real booted simulator and Xcode's device chrome:
/// `MERGETRAY_LIVE_SIMULATOR=<udid> cargo test -p mergetray-core --features test-fakes,headless --test core live_simulator -- --ignored`
#[test]
#[ignore = "needs Xcode and a booted simulator named by MERGETRAY_LIVE_SIMULATOR"]
fn live_simulator_device_has_a_screen_chrome_and_frames() {
    let udid = std::env::var("MERGETRAY_LIVE_SIMULATOR").unwrap();
    let h = harness_with_tools(|tools| {
        tools.xcrun = Some("/usr/bin/xcrun".into());
    });
    let (stream, server, _fixture) = running_simulator(&h, &udid);
    let device = h.core.simulator_device(stream, server).unwrap();
    assert!(
        device.screen.width > 0 && device.screen.scale > 0,
        "{device:?}"
    );
    let chrome = device.chrome.expect("Xcode's device chrome");
    assert!(chrome.composite.starts_with("data:image/png;base64,"));
    assert!(chrome.mask.is_some());
    assert!(
        chrome.width > f64::from(device.screen.width),
        "{} vs {}",
        chrome.width,
        device.screen.width
    );
    let shot = h.core.simulator_screenshot(stream, server).unwrap();
    assert_eq!(shot.get(..2), Some(&[0xFF, 0xD8][..]));
}
