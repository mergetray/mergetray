//! The Oracle's navigation tools: `open_stream` and `open_view` show a place
//! in the person's window through the same opener `mergetray://` links use.

use mergetray_core::actions::{Action, ActionOutcome};
use mergetray_core::external_actions::ControlServer;
use mergetray_core::links::{AutomationsTab, OpenTarget, OverviewMode, SettingsSection, StreamTab};
use mergetray_core::sessions::SessionState;
use serde_json::{Value, json};

use super::external_actions::{body, mcp_request, read_thread_token, tool};
use super::links::windowed;
use super::*;

fn listed(socket: &Path, token: &str) -> Vec<String> {
    let listed = mcp_request(
        socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    listed
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{listed}"))
        .iter()
        .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

fn error_text(response: &Value) -> String {
    assert_eq!(
        response.pointer("/result/isError"),
        Some(&Value::Bool(true)),
        "{response}"
    );
    response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap()
        .to_owned()
}

fn oracle_stream(h: &Harness) -> StreamId {
    match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    }
}

#[test]
fn only_the_oracle_can_open_views_in_the_window() {
    let (h, opened) = windowed();
    // Even with every MCP toggle on, ordinary agents don't drive the window.
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("navigation-scope");
    let target = h.create("Checkout", Some(fixture.repository), None);
    let (worker, _) = h.start_session(target, "reply ready").unwrap();
    let _idle = h.wait_for_state(worker.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&worker));

    let oracle_id = oracle_stream(&h);
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&oracle));

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let worker_tools = listed(&socket, &worker_token);
    assert!(!worker_tools.contains(&"open_stream".to_owned()));
    assert!(!worker_tools.contains(&"open_view".to_owned()));
    let refused = tool(
        &socket,
        &worker_token,
        "open_stream",
        &json!({"streamId": target}),
    );
    assert!(error_text(&refused).contains("Unknown MergeTray tool"));

    let oracle_tools = listed(&socket, &oracle_token);
    assert!(oracle_tools.contains(&"open_stream".to_owned()));
    assert!(oracle_tools.contains(&"open_view".to_owned()));

    let shown = body(&tool(
        &socket,
        &oracle_token,
        "open_stream",
        &json!({"streamId": target, "tab": "pull-request"}),
    ));
    assert_eq!(
        shown["opened"], "Opened stream Checkout (Pull Request).",
        "{shown}"
    );
    let _shown = body(&tool(
        &socket,
        &oracle_token,
        "open_stream",
        &json!({"streamId": target, "sessionId": worker.id}),
    ));
    let _shown = body(&tool(
        &socket,
        &oracle_token,
        "open_stream",
        &json!({"streamId": target}),
    ));

    assert_eq!(
        *opened.lock().unwrap(),
        vec![
            OpenTarget::Stream {
                stream_id: target,
                tab: Some(StreamTab::PullRequest),
                session_id: None,
                file: None,
            },
            OpenTarget::Stream {
                stream_id: target,
                tab: Some(StreamTab::Sessions),
                session_id: Some(worker.id),
                file: None,
            },
            OpenTarget::Stream {
                stream_id: target,
                tab: None,
                session_id: None,
                file: None,
            },
        ]
    );
    // Opening a view changes nothing, so nothing is dispatched or logged.
    assert!(
        h.core
            .action_log(50)
            .unwrap()
            .iter()
            .all(|record| !record.kind.starts_with("open"))
    );
}

#[test]
fn open_view_reaches_each_section_of_the_app() {
    let (h, opened) = windowed();
    let workflow = h.create_workflow(None);
    let oracle_id = oracle_stream(&h);
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&oracle));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    for (destination, message) in [
        ("overview", "Opened Overview."),
        ("overview/pull-requests", "Opened Overview (pull requests)."),
        ("overview/done", "Opened Overview (done)."),
        ("metrics", "Opened Metrics."),
        ("automations/routines", "Opened Automations (routines)."),
        ("automations/triggers", "Opened Automations (triggers)."),
        ("settings", "Opened Settings."),
        ("settings/agents", "Opened Settings (agents)."),
        ("settings/dingus", "Opened Settings (dingus)."),
        ("settings/action-log", "Opened Settings (action-log)."),
    ] {
        let shown = body(&tool(
            &socket,
            &token,
            "open_view",
            &json!({"destination": destination}),
        ));
        assert_eq!(shown["opened"], message, "{destination}: {shown}");
    }
    let shown = body(&tool(
        &socket,
        &token,
        "open_view",
        &json!({"destination": "workflow", "workflowId": workflow.definition.id}),
    ));
    assert_eq!(
        shown["opened"],
        format!("Opened workflow {}.", workflow.definition.name),
        "{shown}"
    );

    assert_eq!(
        *opened.lock().unwrap(),
        vec![
            OpenTarget::Overview { mode: None },
            OpenTarget::Overview {
                mode: Some(OverviewMode::PullRequests)
            },
            OpenTarget::Overview {
                mode: Some(OverviewMode::Done)
            },
            OpenTarget::Metrics,
            OpenTarget::Automations {
                tab: Some(AutomationsTab::Routines)
            },
            OpenTarget::Automations {
                tab: Some(AutomationsTab::Triggers)
            },
            OpenTarget::Settings { section: None },
            OpenTarget::Settings {
                section: Some(SettingsSection::Agents)
            },
            OpenTarget::Settings {
                section: Some(SettingsSection::Dingus)
            },
            OpenTarget::Settings {
                section: Some(SettingsSection::ActionLog)
            },
            OpenTarget::Workflow {
                workflow_id: workflow.definition.id
            },
        ]
    );
}

#[test]
fn navigation_reports_missing_and_hidden_targets() {
    let (h, opened) = windowed();
    let fixture = h.register_clone("navigation-errors");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let other = h.create("Billing", Some(fixture.repository), None);
    let (worker, _) = h.start_session(other, "reply ready").unwrap();
    let _idle = h.wait_for_state(worker.id, SessionState::Idle);
    let oracle_id = oracle_stream(&h);
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&oracle));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let missing = tool(
        &socket,
        &token,
        "open_stream",
        &json!({"streamId": StreamId::generate()}),
    );
    assert!(error_text(&missing).contains("does not exist"), "{missing}");

    let own = tool(
        &socket,
        &token,
        "open_stream",
        &json!({"streamId": oracle_id}),
    );
    assert!(error_text(&own).contains("Oracle"), "{own}");

    let elsewhere = tool(
        &socket,
        &token,
        "open_stream",
        &json!({"streamId": stream, "sessionId": worker.id}),
    );
    assert!(
        error_text(&elsewhere).contains("belongs to another stream"),
        "{elsewhere}"
    );

    let wrong_tab = tool(
        &socket,
        &token,
        "open_stream",
        &json!({"streamId": other, "sessionId": worker.id, "tab": "design"}),
    );
    assert!(error_text(&wrong_tab).contains("Sessions"), "{wrong_tab}");

    let unnamed = tool(
        &socket,
        &token,
        "open_view",
        &json!({"destination": "workflow"}),
    );
    assert!(error_text(&unnamed).contains("workflowId"), "{unnamed}");

    let stray = tool(
        &socket,
        &token,
        "open_view",
        &json!({"destination": "metrics", "workflowId": uuid_like()}),
    );
    assert!(error_text(&stray).contains("workflowId"), "{stray}");

    let unknown_workflow = tool(
        &socket,
        &token,
        "open_view",
        &json!({"destination": "workflow", "workflowId": uuid_like()}),
    );
    assert!(
        error_text(&unknown_workflow).contains("does not exist"),
        "{unknown_workflow}"
    );

    let unlisted = tool(
        &socket,
        &token,
        "open_view",
        &json!({"destination": "terminal"}),
    );
    assert_eq!(unlisted["result"]["isError"], true, "{unlisted}");

    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn navigation_without_a_window_is_an_error() {
    let h = harness();
    let stream = h.create("Checkout", None, None);
    let oracle_id = oracle_stream(&h);
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&oracle));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let refused = tool(&socket, &token, "open_stream", &json!({"streamId": stream}));
    assert!(error_text(&refused).contains("no window"), "{refused}");
}

#[test]
fn oracle_brief_offers_navigation() {
    let h = harness();
    let oracle_id = oracle_stream(&h);
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle.id, SessionState::Idle);
    assert!(oracle.brief.contains("open_stream"), "{}", oracle.brief);
    assert!(oracle.brief.contains("open_view"), "{}", oracle.brief);
}

fn uuid_like() -> String {
    "01a2a652-980a-7043-bce8-46d85e0ea342".to_owned()
}
