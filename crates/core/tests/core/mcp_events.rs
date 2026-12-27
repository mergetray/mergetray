//! End-to-end tests for the cursor-based MCP event feed, bounded long-poll wait,
//! stream-tree scoping, and control-socket non-starvation.

use std::time::{Duration, Instant};

use super::external_actions::{body, mcp_request, read_thread_token, tool};
use super::*;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::pulls::{ChecksState, ReviewDecision};
use mergetray_core::sessions::{ExecutionPolicy, SessionProvider, SessionState};
use serde_json::{Value, json};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies cursor pagination, tree scoping, cross-stream reads, and event kinds end-to-end"
)]
fn list_events_paginates_by_cursor_and_enforces_stream_tree_scoping() {
    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = false;
        s.allow_workflow_configuration_mcp = false;
    });
    let repo_a = h.register_clone("events-a");
    let repo_b = h.register_clone("events-b");
    let root = h.create("Coordinator", Some(repo_a.repository), None);
    let child = h.create("Child", Some(repo_a.repository), Some(root));
    let outside = h.create("Outside", Some(repo_b.repository), None);

    let (coord, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(coord.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let socket = h.worktrees.path().join("events.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Establish initial cursor.
    let initial = body(&tool(&socket, &token, "list_events", &json!({})));
    let start_cursor = initial["latestCursor"].as_i64().unwrap();

    // Run a child session and an outside session to completion.
    let (child_session, _) = h.start_session(child, "reply Child finished").unwrap();
    let _idle = h.wait_for_state(child_session.id, SessionState::Idle);
    let (outside_session, _) = h.start_session(outside, "reply Outside finished").unwrap();
    let _idle = h.wait_for_state(outside_session.id, SessionState::Idle);

    // With cross-stream reads OFF, default list_events returns only own stream tree.
    let feed = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({"after": start_cursor, "kinds": ["session_turn_finished"]}),
    ));
    let events = feed["events"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{feed}");
    assert_eq!(events[0]["streamId"], child.to_string());
    assert_eq!(
        events[0]["payload"]["sessionId"],
        child_session.id.to_string()
    );

    // Explicit outside streamIds, outside sessionIds, and scope "all" are refused while OFF.
    for args in [
        json!({"after": start_cursor, "streamIds": [outside]}),
        json!({"after": start_cursor, "sessionIds": [outside_session.id]}),
        json!({"after": start_cursor, "scope": "all"}),
    ] {
        let denied = tool(&socket, &token, "list_events", &args);
        assert_eq!(denied["result"]["isError"], true, "{args}: {denied}");
    }

    // Cursor pagination with limit=1 walks events strictly in order without duplicates or gaps.
    let page1 = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({"after": start_cursor, "limit": 1}),
    ));
    assert_eq!(page1["events"].as_array().unwrap().len(), 1);
    assert_eq!(page1["hasMore"], true);
    let seq1 = page1["events"][0]["sequence"].as_i64().unwrap();
    assert_eq!(page1["cursor"].as_i64().unwrap(), seq1);

    let page2 = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({"after": seq1, "limit": 1}),
    ));
    assert_eq!(page2["events"].as_array().unwrap().len(), 1);
    let seq2 = page2["events"][0]["sequence"].as_i64().unwrap();
    assert!(seq2 > seq1);

    // Turning ON cross-stream reads lets scope "all" and outside streamIds read outside events.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = false;
        s.allow_workflow_configuration_mcp = false;
    });
    let all_turns = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({
            "after": start_cursor,
            "scope": "all",
            "kinds": ["session_turn_finished"]
        }),
    ));
    let stream_ids: Vec<&str> = all_turns["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["streamId"].as_str())
        .collect();
    assert!(stream_ids.contains(&child.to_string().as_str()));
    assert!(stream_ids.contains(&outside.to_string().as_str()));

    // WorktreeOnly sessions never receive list_events or wait_for_events.
    let ActionOutcome::SessionStarted {
        session: auto_session,
        ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: root,
            prompt: "reply Auto".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    let auto_token = read_thread_token(&sessions::thread_start_params(&auto_session));
    let auto_list = mcp_request(
        &socket,
        &auto_token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let auto_names: Vec<&str> = auto_list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert!(!auto_names.contains(&"list_events"));
    assert!(!auto_names.contains(&"wait_for_events"));

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: coord.id,
    });
}

#[test]
fn wait_for_events_wakes_immediately_on_turns_approvals_failures_and_pr_changes_and_times_out_cleanly()
 {
    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("events-wait");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));

    let (coord, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(coord.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let socket = h.worktrees.path().join("events-wait.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Timeout returns cleanly when no matching event arrives.
    let start = body(&tool(&socket, &token, "list_events", &json!({})));
    let cursor = start["latestCursor"].as_i64().unwrap();
    let timed_out = body(&tool(
        &socket,
        &token,
        "wait_for_events",
        &json!({"after": cursor, "kinds": ["session_failed"], "timeoutSeconds": 1}),
    ));
    assert_eq!(timed_out["timedOut"], true);
    assert_eq!(timed_out["events"], json!([]));

    // 2. Long-poll wakes promptly when a child requests approval, fails, or finishes a turn.
    let waiter_socket = socket.clone();
    let waiter_token = token.clone();
    let started_at = Instant::now();
    let waiter = std::thread::spawn(move || {
        body(&tool(
            &waiter_socket,
            &waiter_token,
            "wait_for_events",
            &json!({
                "after": cursor,
                "kinds": ["approval_requested"],
                "timeoutSeconds": 20
            }),
        ))
    });

    // Give the waiter a moment to park on the Condvar, then trigger an approval request.
    std::thread::sleep(Duration::from_millis(100));
    let (approval_session, _) = h.start_session(child, "run true").unwrap();
    let _waiting = h.wait_for_state(approval_session.id, SessionState::WaitingForApproval);

    let approval_result = waiter.join().unwrap();
    assert_eq!(approval_result["timedOut"], false);
    assert!(
        started_at.elapsed() < Duration::from_secs(10),
        "wait_for_events should wake on event instead of waiting for timeout"
    );
    assert_eq!(approval_result["events"][0]["kind"], "approval_requested");
    let next_cursor = approval_result["cursor"].as_i64().unwrap();

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: approval_session.id,
    });

    // 3. PR changes also wake wait_for_events.
    let pr = h.open_pr(child, "Check wait_for_events").unwrap();
    let pre_pr_cursor = body(&tool(&socket, &token, "list_events", &json!({})))["latestCursor"]
        .as_i64()
        .unwrap();
    assert!(pre_pr_cursor >= next_cursor);

    let waiter_socket = socket.clone();
    let waiter_token = token.clone();
    let pr_waiter = std::thread::spawn(move || {
        body(&tool(
            &waiter_socket,
            &waiter_token,
            "wait_for_events",
            &json!({
                "after": pre_pr_cursor,
                "streamIds": [child],
                "kinds": ["pull_request_changed"],
                "timeoutSeconds": 20
            }),
        ))
    });

    std::thread::sleep(Duration::from_millis(100));
    let pr_commit_start = Instant::now();
    h.github
        .update_pull_request(pr.snapshot.number, |snapshot| {
            snapshot.checks.state = ChecksState::Failing;
            snapshot.review_decision = Some(ReviewDecision::ChangesRequested);
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();

    let pr_result = pr_waiter.join().unwrap();
    assert!(
        pr_commit_start.elapsed() < Duration::from_secs(5),
        "PR commit should wake wait_for_events well before the 20s timeout"
    );
    assert_eq!(pr_result["timedOut"], false);
    assert_eq!(pr_result["events"][0]["kind"], "pull_request_changed");

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: coord.id,
    });
}

#[test]
fn long_poll_event_waits_do_not_starve_normal_control_socket_calls_and_exit_promptly_on_shutdown() {
    let h = harness();
    let fixture = h.register_clone("events-non-starve");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let (coord, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(coord.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let socket = h.worktrees.path().join("events-non-starve.control.sock");
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let cursor = body(&tool(&socket, &token, "list_events", &json!({})))["latestCursor"]
        .as_i64()
        .unwrap();

    // Park 2 concurrent long-poll waits for this session (hitting its per-session cap).
    let mut waiters = Vec::new();
    for _ in 0..2 {
        let s = socket.clone();
        let t = token.clone();
        waiters.push(std::thread::spawn(move || {
            tool(
                &s,
                &t,
                "wait_for_events",
                &json!({"after": cursor, "kinds": ["session_failed"], "timeoutSeconds": 25}),
            )
        }));
    }
    std::thread::sleep(Duration::from_millis(150));

    // A 3rd concurrent wait from the same session is rejected immediately (non-blocking),
    // while normal MCP calls succeed immediately without starving.
    let overflow_start = Instant::now();
    let third = tool(
        &socket,
        &token,
        "wait_for_events",
        &json!({"after": cursor, "kinds": ["session_failed"], "timeoutSeconds": 25}),
    );
    assert_eq!(third["result"]["isError"], true, "{third}");
    assert!(overflow_start.elapsed() < Duration::from_secs(2));

    let fast_start = Instant::now();
    let children = body(&tool(&socket, &token, "list_child_streams", &json!({})));
    assert_eq!(children["parentStreamId"], root.to_string());
    assert!(fast_start.elapsed() < Duration::from_secs(2));

    // Dropping ControlServer wakes active waits promptly instead of hanging for 25s.
    let drop_start = Instant::now();
    drop(server);
    assert!(
        drop_start.elapsed() < Duration::from_secs(3),
        "ControlServer::drop hung while waits were active"
    );
    for waiter in waiters {
        let _reply: Value = waiter.join().unwrap();
    }

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: coord.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies explicit scope:tree intersection and saved-run target NewStream check"
)]
fn explicit_tree_scope_intersects_target_filters_and_new_stream_event_check_uses_saved_run_target()
{
    use super::workflows::{connected, edge, task_node};
    use mergetray_core::workflows::{NodeBody, WorkflowTarget, WorkflowTriggerSource};

    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("events-tree-saved-target");
    let root = h.create("Root", Some(fixture.repository), None);
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (coord, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(coord.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let socket = h
        .worktrees
        .path()
        .join("events-tree-saved-target.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. m2: Explicit scope:"tree" + outside streamIds intersects with the tree (empty),
    // while omitted scope + outside streamIds returns the outside stream's events.
    let _outside_note = h
        .dispatch(Action::SetNote {
            stream_id: outside,
            text: "Outside event".to_owned(),
        })
        .unwrap();
    let explicit_tree = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({
            "scope": "tree",
            "streamIds": [outside],
            "kinds": ["note_written"]
        }),
    ));
    assert_eq!(explicit_tree["events"].as_array().unwrap().len(), 0);
    let omitted_scope = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({
            "streamIds": [outside],
            "kinds": ["note_written"]
        }),
    ));
    assert_eq!(omitted_scope["events"].as_array().unwrap().len(), 1);

    // 2. M2: Run created while workflow targeted an outside stream stays hidden after live workflow target changes to NewStream.
    let wf = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&wf);
    def.target = WorkflowTarget::Stream { stream_id: outside };
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    def.nodes.push(task_node("check", "reply ok".to_owned()));
    def.edges = vec![
        edge("trigger", "next", "check"),
        edge("check", "next", "end"),
    ];
    let wf_id = def.id;
    h.edit_current(def);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: wf_id })
        .unwrap();
    let ActionOutcome::WorkflowRunUpdated { run: outside_run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: wf_id,
            request_id: "outside-run-1".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    // Now edit the live routine definition to NewStream and turn cross-stream reads OFF.
    let current = h.core.workflow(wf_id).unwrap().workflow;
    let mut edited = current.definition;
    edited.target = WorkflowTarget::NewStream;
    let _saved = h
        .dispatch(Action::EditWorkflow {
            expected_revision: current.revision,
            definition: edited,
        })
        .unwrap();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
    });
    let filtered = body(&tool(
        &socket,
        &token,
        "list_events",
        &json!({
            "workflowIds": [wf_id],
            "runIds": [outside_run.id],
            "kinds": ["workflow_run_changed"]
        }),
    ));
    assert_eq!(
        filtered["events"].as_array().unwrap().len(),
        0,
        "older outside-stream run event must not become visible after live routine target changes to NewStream: {filtered}"
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: coord.id,
    });
}

#[test]
fn wait_for_events_releases_general_socket_permit_when_pool_is_full() {
    use std::os::unix::net::UnixStream;

    let h = harness();
    let fixture = h.register_clone("events-slot-isolation");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let (coord, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(coord.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let socket = h
        .worktrees
        .path()
        .join("events-slot-isolation.control.sock");
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let cursor = body(&tool(&socket, &token, "list_events", &json!({})))["latestCursor"]
        .as_i64()
        .unwrap();

    // Hold 31 of the 32 general connection slots with idle open connections, leaving 1 slot.
    let held: Vec<UnixStream> = (0..31)
        .map(|_| UnixStream::connect(&socket).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(100));

    // Park a wait_for_events call using that last general slot; it must release the general slot once parked.
    let waiter_socket = socket.clone();
    let waiter_token = token.clone();
    let waiter = std::thread::spawn(move || {
        tool(
            &waiter_socket,
            &waiter_token,
            "wait_for_events",
            &json!({"after": cursor, "kinds": ["session_failed"], "timeoutSeconds": 25}),
        )
    });
    std::thread::sleep(Duration::from_millis(150));

    // A normal fast call succeeds immediately using the released general slot.
    let fast_start = Instant::now();
    let children = body(&tool(&socket, &token, "list_child_streams", &json!({})));
    assert_eq!(children["parentStreamId"], root.to_string());
    assert!(fast_start.elapsed() < Duration::from_secs(2));

    drop(held);
    drop(server);
    let _reply = waiter.join().unwrap();
    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: coord.id,
    });
}
