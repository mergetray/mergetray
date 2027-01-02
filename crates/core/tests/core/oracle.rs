use std::sync::Arc;

use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::domain::StreamOrigin;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::metrics::MetricsQuery;
use mergetray_core::sessions::{ApprovalDecision, ApprovalLevel, SessionProvider, SessionState};
use mergetray_core::settings::{
    OracleConfig, OracleVoiceConfig, OracleVoiceMode, OracleVoicePause,
};
use mergetray_core::workflows::{
    NodeBody, ReviewChoice, WorkflowNode, WorkflowTarget, WorkflowTriggerSource,
};
use serde_json::{Value, json};

use super::external_actions::{body, mcp_request, read_thread_token, tool};
use super::workflows::{connected, edge};
use super::*;

fn listed_tool_names(socket: &Path, token: &str) -> Vec<String> {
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

#[test]
fn oracle_settings_persist_and_validate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(0)));

    let oracle = OracleConfig {
        provider: SessionProvider::ClaudeCode,
        model: Some("sonnet".to_owned()),
        effort: Some("medium".to_owned()),
        approval_level: Some(ApprovalLevel::ClaudeAcceptEdits),
        voice: Some(OracleVoiceConfig {
            mode: OracleVoiceMode::PushToTalk,
            provider: Some("openai".to_owned()),
            model: Some("gpt-realtime".to_owned()),
            voice: Some("alloy".to_owned()),
            speed_percent: 125,
            volume_percent: 80,
            pause: OracleVoicePause::Patient,
        }),
    };

    {
        let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();
        let mut settings = core.settings().unwrap();
        assert!(settings.oracle.is_none());

        // Whitespace-only model is rejected.
        let mut invalid_model = settings.clone();
        invalid_model.oracle = Some(OracleConfig {
            provider: SessionProvider::Codex,
            model: Some("   ".to_owned()),
            effort: None,
            approval_level: None,
            voice: None,
        });
        assert!(
            core.dispatch(
                Actor::Human,
                Action::SetSettings {
                    settings: invalid_model,
                },
            )
            .is_err()
        );

        // Provider-mismatched approval level is rejected.
        let mut invalid_approval = settings.clone();
        invalid_approval.oracle = Some(OracleConfig {
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: Some(ApprovalLevel::ClaudeAcceptEdits),
            voice: None,
        });
        assert!(
            core.dispatch(
                Actor::Human,
                Action::SetSettings {
                    settings: invalid_approval,
                },
            )
            .is_err()
        );

        let legacy: OracleVoiceConfig = serde_json::from_value(json!({"voice": "nova"})).unwrap();
        assert_eq!(legacy.speed_percent, 100);
        assert_eq!(legacy.volume_percent, 50);
        assert_eq!(legacy.pause, OracleVoicePause::Balanced);
        for (speed_percent, volume_percent) in [(151, 50), (100, 101)] {
            settings.oracle = Some(OracleConfig {
                voice: Some(OracleVoiceConfig {
                    speed_percent,
                    volume_percent,
                    ..legacy.clone()
                }),
                ..oracle.clone()
            });
            assert!(
                core.dispatch(
                    Actor::Human,
                    Action::SetSettings {
                        settings: settings.clone()
                    }
                )
                .is_err()
            );
        }

        // Valid config saves cleanly.
        settings.oracle = Some(oracle.clone());
        let saved = core
            .dispatch(Actor::Human, Action::SetSettings { settings })
            .unwrap();
        assert!(matches!(saved, ActionOutcome::SettingsSaved { .. }));
        core.shutdown();
    }

    let reopened = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    let loaded = reopened.settings().unwrap();
    assert_eq!(loaded.oracle, Some(oracle));
    reopened.shutdown();
}

#[test]
fn ensure_oracle_stream_is_singleton_hidden_and_protected() {
    let h = harness();
    let fixture = h.register_clone("oracle-singleton");
    let regular = h.create("Regular work", Some(fixture.repository), None);

    assert!(h.core.oracle_stream().unwrap().is_none());

    let first = h.dispatch(Action::EnsureOracleStream).unwrap();
    let oracle_id = match first {
        ActionOutcome::OracleStreamReady { stream, created } => {
            assert!(created);
            assert_eq!(stream.origin, StreamOrigin::Oracle);
            assert_eq!(stream.repository_id, None);
            assert_eq!(stream.parent_id, None);
            stream.id
        }
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };

    // Calling EnsureOracleStream again returns the exact same singleton.
    let second = h.dispatch(Action::EnsureOracleStream).unwrap();
    match second {
        ActionOutcome::OracleStreamReady { stream, created } => {
            assert!(!created);
            assert_eq!(stream.id, oracle_id);
        }
        other => panic!("expected OracleStreamReady, got {other:?}"),
    }

    // oracle_stream() returns its detail, while list_streams() and metrics exclude it.
    let detail = h.core.oracle_stream().unwrap().unwrap();
    assert_eq!(detail.summary.stream.id, oracle_id);
    assert_eq!(detail.summary.stream.origin, StreamOrigin::Oracle);

    let listed = h.core.list_streams().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].stream.id, regular);

    let metrics = h
        .core
        .metrics(&MetricsQuery {
            days: 30,
            repository_id: None,
            utc_offset_minutes: 0,
            grain: None,
        })
        .unwrap();
    assert_eq!(metrics.current.streams_started, 1);

    // An ordinary agent cannot create/ensure or tamper with the Oracle stream.
    let (worker, _) = h.start_session(regular, "reply ready").unwrap();
    let _idle = h.wait_for_state(worker.id, SessionState::Idle);
    let agent = Actor::Agent {
        session_id: worker.id,
    };
    assert!(h.core.dispatch(agent, Action::EnsureOracleStream).is_err());
    assert!(
        h.core
            .dispatch(
                agent,
                Action::DiscardStream {
                    stream_id: oracle_id,
                },
            )
            .is_err()
    );
    assert!(
        h.core
            .dispatch(
                agent,
                Action::SetAttention {
                    stream_id: oracle_id,
                    change: AttentionChange::Done,
                },
            )
            .is_err()
    );
    assert!(
        h.core
            .dispatch(
                agent,
                Action::StartSession {
                    approval_level: None,
                    execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                    provider: SessionProvider::Codex,
                    stream_id: oracle_id,
                    prompt: "hijack".to_owned(),
                    spoken: false,
                    files: Vec::new(),
                    model: None,
                    effort: None,
                },
            )
            .is_err()
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end Oracle MCP test verifies isolated permissions, brief, overview/approvals, cross-stream context edits, steer, and mark read"
)]
fn oracle_session_gets_workspace_mcp_scope_without_loosening_regular_agents() {
    let h = harness();
    // Turn OFF all global MCP toggles so regular sessions stay restricted.
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("oracle-scope");
    let target = h.create("Feature stream", Some(fixture.repository), None);

    // Start a regular worker session that pauses for approval so we can inspect approvals and steer.
    let (regular_session, _) = h.start_session(target, "reply worker ready").unwrap();
    let _worker_idle = h.wait_for_state(regular_session.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&regular_session));

    // Create Oracle stream and start an Oracle session.
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle_session, _) = h.start_session(oracle_id, "reply oracle ready").unwrap();
    let _oracle_idle = h.wait_for_state(oracle_session.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&oracle_session));

    // Verify the Oracle session received the orchestrator brief (not a worktree brief).
    assert!(
        oracle_session.brief.contains("MergeTray Oracle"),
        "expected Oracle brief, got:\n{}",
        oracle_session.brief
    );
    assert!(
        oracle_session.brief.contains("Feature stream"),
        "expected initial workspace summary in Oracle brief, got:\n{}",
        oracle_session.brief
    );

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Regular worker does NOT see cross-stream or workflow tools while global toggles are off.
    let worker_tools = listed_tool_names(&socket, &worker_token);
    assert!(!worker_tools.contains(&"create_stream".to_owned()));
    assert!(!worker_tools.contains(&"list_workflows".to_owned()));
    assert!(!worker_tools.contains(&"run_workflow".to_owned()));
    assert!(worker_tools.contains(&"list_pending_approvals".to_owned()));
    assert!(worker_tools.contains(&"steer_session".to_owned()));
    assert!(worker_tools.contains(&"mark_stream_read".to_owned()));

    // Oracle DOES see full cross-stream + workflow tools even with global toggles off.
    let oracle_tools = listed_tool_names(&socket, &oracle_token);
    for expected in [
        "list_streams",
        "create_stream",
        "list_pending_approvals",
        "steer_session",
        "mark_stream_read",
        "list_workflows",
        "run_workflow",
        "edit_workflow",
    ] {
        assert!(
            oracle_tools.contains(&expected.to_owned()),
            "missing {expected} in Oracle tools: {oracle_tools:?}"
        );
    }

    // Oracle list_streams returns regular streams and excludes the Oracle stream itself.
    let listed = body(&tool(&socket, &oracle_token, "list_streams", &json!({})));
    let streams = listed["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1, "{listed}");
    assert_eq!(streams[0]["id"], target.to_string());

    // Oracle can create a new top-level stream even when global cross-stream orchestration is off.
    let created = body(&tool(
        &socket,
        &oracle_token,
        "create_stream",
        &json!({
            "title": "Oracle-created stream",
            "intent": "Investigate latency",
            "repositoryId": fixture.repository,
        }),
    ));
    let created_id = StreamId::parse(created["id"].as_str().unwrap()).unwrap();

    // Oracle can edit another stream's context doc and post/resolve context comments.
    let edited = body(&tool(
        &socket,
        &oracle_token,
        "edit_context",
        &json!({
            "streamId": created_id,
            "section": "Plan",
            "replace": "Measure MCP round-trip latency.",
            "reason": "Capture initial plan",
            "baseRevision": 1,
        }),
    ));
    assert_eq!(edited["status"], "applied", "{edited}");
    assert!(
        h.core
            .stream_detail(created_id)
            .unwrap()
            .summary
            .stream
            .intent
            .contains("Measure MCP round-trip latency.")
    );

    let commented = body(&tool(
        &socket,
        &oracle_token,
        "add_context_comment",
        &json!({
            "streamId": created_id,
            "section": "Plan",
            "body": "Keep this benchmark under 50ms.",
        }),
    ));
    let comment_id = commented["commentId"].as_str().unwrap().to_owned();
    let resolved = body(&tool(
        &socket,
        &oracle_token,
        "resolve_context_thread",
        &json!({
            "streamId": created_id,
            "threadId": comment_id,
        }),
    ));
    assert_eq!(resolved["resolved"], true, "{resolved}");

    // Regular worker (with global cross-stream orchestration OFF) is refused cross-stream context edits.
    let denied_edit = tool(
        &socket,
        &worker_token,
        "edit_context",
        &json!({
            "streamId": created_id,
            "section": "Plan",
            "replace": "Unauthorized edit",
            "reason": "Should fail",
            "baseRevision": 2,
        }),
    );
    assert_eq!(denied_edit["result"]["isError"], true, "{denied_edit}");

    // Oracle can mark another stream's unread output as read.
    assert!(
        !h.core
            .stream_detail(target)
            .unwrap()
            .summary
            .unread_sources
            .is_empty(),
        "completed worker turn should produce unread output"
    );
    let marked = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target}),
    ));
    assert_eq!(marked["streamId"], target.to_string());
    assert_eq!(marked["read"], true);
    assert!(
        h.core
            .stream_detail(target)
            .unwrap()
            .summary
            .unread_sources
            .is_empty()
    );

    // Regular worker cannot mark an outside stream or the Oracle stream as read.
    let denied_mark = tool(
        &socket,
        &worker_token,
        "mark_stream_read",
        &json!({"streamId": created_id}),
    );
    assert_eq!(denied_mark["result"]["isError"], true, "{denied_mark}");
    let denied_oracle_mark = tool(
        &socket,
        &worker_token,
        "mark_stream_read",
        &json!({"streamId": oracle_id}),
    );
    assert_eq!(
        denied_oracle_mark["result"]["isError"], true,
        "{denied_oracle_mark}"
    );
    assert!(
        denied_oracle_mark
            .to_string()
            .contains("Oracle system stream"),
        "{denied_oracle_mark}"
    );

    // Trigger a pending approval in `target` and verify list_pending_approvals + steer_session.
    let _follow_up = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: regular_session.id,
            text: "run echo hello".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap();
    let _waiting = h.wait_for_state(regular_session.id, SessionState::WaitingForApproval);

    let pending = body(&tool(
        &socket,
        &oracle_token,
        "list_pending_approvals",
        &json!({}),
    ));
    let session_approvals = pending["sessionApprovals"].as_array().unwrap();
    assert_eq!(session_approvals.len(), 1, "{pending}");
    assert_eq!(session_approvals[0]["streamId"], target.to_string());
    assert_eq!(
        session_approvals[0]["sessionId"],
        regular_session.id.to_string()
    );
    assert_eq!(session_approvals[0]["kind"], "command");

    // Oracle can steer an active working session in another stream.
    let (busy_session, _) = h.start_session(created_id, "hang").unwrap();
    let _busy_working = h.wait_for_state(busy_session.id, SessionState::Working);
    let steered = body(&tool(
        &socket,
        &oracle_token,
        "steer_session",
        &json!({
            "sessionId": busy_session.id,
            "text": "Focus on p99 latency.",
        }),
    ));
    assert_eq!(steered["sessionId"], busy_session.id.to_string());
    assert_eq!(steered["steered"], true);

    // Self-steering is refused.
    let self_steer = tool(
        &socket,
        &oracle_token,
        "steer_session",
        &json!({
            "sessionId": oracle_session.id,
            "text": "Steer myself",
        }),
    );
    assert_eq!(self_steer["result"]["isError"], true, "{self_steer}");
}

#[test]
fn oracle_wait_for_events_and_codex_scope_work_with_global_toggles_off() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("oracle-events");
    let regular = h.create("Regular stream", Some(fixture.repository), None);

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle_session, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(oracle_session.id, SessionState::Idle);
    let params = sessions::thread_start_params(&oracle_session);
    assert_eq!(
        params.pointer("/config/mcp_servers.mergetray/enabled"),
        Some(&json!(true)),
        "{params}"
    );
    let oracle_token = read_thread_token(&params);

    let socket = h.worktrees.path().join("oracle-events.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Oracle can call wait_for_events with scope: "all" even when global cross-stream reads are off.
    let initial = tool(
        &socket,
        &oracle_token,
        "wait_for_events",
        &json!({"scope": "all", "timeoutSeconds": 1}),
    );
    assert_ne!(initial["result"]["isError"], true, "{initial}");
    let cursor = body(&initial)["cursor"].as_i64().unwrap();

    // Events on another stream are visible to Oracle via wait_for_events.
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: regular,
            change: AttentionChange::Done,
        })
        .unwrap();
    let observed = tool(
        &socket,
        &oracle_token,
        "wait_for_events",
        &json!({"scope": "all", "after": cursor, "timeoutSeconds": 2}),
    );
    assert_ne!(observed["result"]["isError"], true, "{observed}");
    let observed_body = body(&observed);
    let events = observed_body["events"].as_array().unwrap();
    assert!(!events.is_empty(), "{observed}");
}

#[test]
fn oracle_turns_usage_and_approvals_are_excluded_from_metrics() {
    let h = harness();
    let fixture = h.register_clone("oracle-metrics");
    let _regular = h.create("Regular work", Some(fixture.repository), None);

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle_session, _) = h.start_session(oracle_id, "reply oracle done").unwrap();
    let _idle = h.wait_for_state(oracle_session.id, SessionState::Idle);

    // Trigger and resolve an approval on the Oracle session so turns, usage, and approvals exist.
    let _follow_up = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: oracle_session.id,
            text: "run echo oracle".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap();
    let waiting = h.wait_for_state(oracle_session.id, SessionState::WaitingForApproval);
    let approval = waiting
        .approvals
        .iter()
        .find(|a| a.status == mergetray_core::sessions::ApprovalStatus::Pending)
        .expect("pending approval")
        .id;
    h.clock.advance_millis(10_000);
    let _decided = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle_again = h.wait_for_state(oracle_session.id, SessionState::Idle);

    let metrics = h
        .core
        .metrics(&MetricsQuery {
            days: 30,
            repository_id: None,
            utc_offset_minutes: 0,
            grain: None,
        })
        .unwrap();
    assert_eq!(metrics.current.streams_started, 1);
    assert_eq!(metrics.current.turns_finished, 0);
    assert_eq!(metrics.current.tokens.total(), 0);
    assert_eq!(metrics.flow.approvals, 0);
    assert_eq!(metrics.flow.median_approval, None);
    assert!(metrics.models.is_empty());
}

#[test]
fn list_pending_approvals_scopes_workflow_reviews_by_cross_stream_reads() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("oracle-wf-review");
    let regular = h.create("Regular work", Some(fixture.repository), None);
    let other = h.create("Other stream", Some(fixture.repository), None);

    let workflow = h.create_workflow(Some(fixture.repository));
    let mut definition = connected(&workflow);
    "Workspace gate".clone_into(&mut definition.name);
    definition.target = WorkflowTarget::Stream { stream_id: other };
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    definition.nodes.push(WorkflowNode {
        id: "gate".to_owned(),
        label: "Approve workspace action".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::HumanReview {
            question: "Proceed with workspace action?".to_owned(),
            choices: vec![ReviewChoice {
                id: "yes".to_owned(),
                label: "Yes".to_owned(),
            }],
            answer_variable: None,
        },
    });
    definition.edges = vec![edge("trigger", "next", "gate"), edge("gate", "yes", "end")];
    let workflow_id = definition.id;
    h.edit_current(definition);
    let _enabled = h.dispatch(Action::EnableWorkflow { workflow_id }).unwrap();
    let _run = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id,
            request_id: "req-workspace-gate".to_owned(),
        })
        .unwrap();
    let _pass = h.core.run_workflows();

    let (worker, _) = h.start_session(regular, "reply worker").unwrap();
    let _worker_idle = h.wait_for_state(worker.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&worker));

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle, _) = h.start_session(oracle_id, "reply oracle").unwrap();
    let _oracle_idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&oracle));

    let socket = h.worktrees.path().join("oracle-wf-review.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Ordinary worker with cross-stream reads OFF must not see stream-less TriggerStream review gates.
    let worker_pending = body(&tool(
        &socket,
        &worker_token,
        "list_pending_approvals",
        &json!({}),
    ));
    assert!(
        worker_pending["workflowReviews"]
            .as_array()
            .unwrap()
            .is_empty(),
        "ordinary worker should not see stream-less workflow reviews: {worker_pending}"
    );

    // Oracle DOES see the stream-less review gate.
    let oracle_pending = body(&tool(
        &socket,
        &oracle_token,
        "list_pending_approvals",
        &json!({}),
    ));
    let reviews = oracle_pending["workflowReviews"].as_array().unwrap();
    assert_eq!(reviews.len(), 1, "{oracle_pending}");
    assert_eq!(reviews[0]["workflowName"], "Workspace gate");
}

#[test]
fn mark_stream_read_reports_only_changed_sources() {
    let h = harness();
    let fixture = h.register_clone("mark-read-count");
    let target = h.create("Target stream", Some(fixture.repository), None);

    let (worker, _) = h.start_session(target, "reply done").unwrap();
    let _worker_idle = h.wait_for_state(worker.id, SessionState::Idle);

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle, _) = h.start_session(oracle_id, "reply oracle").unwrap();
    let _oracle_idle = h.wait_for_state(oracle.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&oracle));

    let socket = h.worktrees.path().join("mark-read-count.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Source is already unread: marking unread changes nothing.
    let unread_noop = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target, "read": false}),
    ));
    assert_eq!(unread_noop["updatedSources"], 0, "{unread_noop}");

    // Marking read transitions the single unread source.
    let read_once = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target, "read": true}),
    ));
    assert_eq!(read_once["updatedSources"], 1, "{read_once}");

    // Repeating mark read changes nothing.
    let read_again = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target, "read": true}),
    ));
    assert_eq!(read_again["updatedSources"], 0, "{read_again}");

    // Marking unread transitions it back once, then repeating is a no-op.
    let unread_once = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target, "read": false}),
    ));
    assert_eq!(unread_once["updatedSources"], 1, "{unread_once}");

    let unread_again = body(&tool(
        &socket,
        &oracle_token,
        "mark_stream_read",
        &json!({"streamId": target, "read": false}),
    ));
    assert_eq!(unread_again["updatedSources"], 0, "{unread_again}");
}

#[test]
fn list_pending_approvals_excludes_oracle_workflow_reviews() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("oracle-wf-exclude");
    let regular = h.create("Regular work", Some(fixture.repository), None);

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle, _) = h.start_session(oracle_id, "reply oracle finished").unwrap();
    let _oracle_idle = h.wait_for_state(oracle.id, SessionState::Idle);

    // Create a no-repository workflow with a PersonStarted(SessionFinished) trigger and HumanReview gate.
    let workflow = h.create_workflow(None);
    let mut definition = connected(&workflow);
    "Oracle review gate".clone_into(&mut definition.name);
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::PersonStarted {
            rule: mergetray_core::readiness::RuleId::SessionFinished,
        },
        bindings: vec![],
    };
    definition.nodes.push(WorkflowNode {
        id: "gate".to_owned(),
        label: "Secret Oracle gate".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::HumanReview {
            question: "Sensitive Oracle question?".to_owned(),
            choices: vec![ReviewChoice {
                id: "yes".to_owned(),
                label: "Yes".to_owned(),
            }],
            answer_variable: None,
        },
    });
    definition.edges = vec![edge("trigger", "next", "gate"), edge("gate", "yes", "end")];
    let workflow_id = definition.id;
    h.edit_current(definition);
    let _enabled = h.dispatch(Action::EnableWorkflow { workflow_id }).unwrap();
    let _started = h
        .dispatch(Action::StartWorkflowInStream {
            stream_id: oracle_id,
            workflow_id,
            provider: SessionProvider::Codex,
            comment_ids: None,
        })
        .unwrap();
    let _pass = h.core.run_workflows();

    let (worker, _) = h.start_session(regular, "reply worker").unwrap();
    let _worker_idle = h.wait_for_state(worker.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&worker));

    let socket = h.worktrees.path().join("oracle-wf-exclude.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Ordinary session with cross-stream reads ON must NOT see Oracle-bound workflow reviews.
    let worker_pending = body(&tool(
        &socket,
        &worker_token,
        "list_pending_approvals",
        &json!({}),
    ));
    assert!(
        worker_pending["workflowReviews"]
            .as_array()
            .unwrap()
            .is_empty(),
        "ordinary session must not see Oracle-bound workflow reviews: {worker_pending}"
    );
}

#[test]
fn oracle_brief_allows_direct_gh_admin_and_delegates_repo_edits() {
    let h = harness();

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _oracle_idle = h.wait_for_state(oracle.id, SessionState::Idle);

    for expected in [
        "use `gh` directly",
        "issues, pull requests, CI, review actions the user asked for",
        "--repo OWNER/REPO",
        "`gh api`",
        "Don't create a stream for it.",
        "Code changes, local git, and worktrees: delegate them to stream sessions",
        "Never edit a repository yourself.",
        "To build, start work through the stream's workflow",
        "`startWork: true`",
        "start_stream_workflow",
        "Use start_session only for questions, investigations, or streams with no workflow.",
        "When a send_follow_up that edits files has finished, start the agent review (start_local_review).",
        "call watch_events on its stream and end your turn",
    ] {
        assert!(
            oracle.brief.contains(expected),
            "expected Oracle brief to contain {expected:?}, got:\n{}",
            oracle.brief
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test verifies Oracle stream isolation across every MCP read boundary"
)]
fn ordinary_agent_with_cross_stream_reads_cannot_read_oracle_stream_through_any_mcp_tool() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("oracle-read-isolation");
    let regular = h.create("Regular work", Some(fixture.repository), None);

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle_session, _) = h
        .start_session(oracle_id, "reply private oracle response")
        .unwrap();
    let _oracle_idle = h.wait_for_state(oracle_session.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&oracle_session));

    // Create an Oracle-bound workflow run (same mechanism as list_pending_approvals_excludes_oracle_workflow_reviews).
    let workflow = h.create_workflow(None);
    let mut definition = connected(&workflow);
    "Oracle private routine".clone_into(&mut definition.name);
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::PersonStarted {
            rule: mergetray_core::readiness::RuleId::SessionFinished,
        },
        bindings: vec![],
    };
    definition.nodes.push(WorkflowNode {
        id: "gate".to_owned(),
        label: "Private Oracle gate".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::HumanReview {
            question: "Sensitive Oracle question?".to_owned(),
            choices: vec![ReviewChoice {
                id: "yes".to_owned(),
                label: "Yes".to_owned(),
            }],
            answer_variable: None,
        },
    });
    definition.edges = vec![edge("trigger", "next", "gate"), edge("gate", "yes", "end")];
    let workflow_id = definition.id;
    h.edit_current(definition);
    let _enabled = h.dispatch(Action::EnableWorkflow { workflow_id }).unwrap();
    let ActionOutcome::WorkflowRunUpdated { run: oracle_run } = h
        .dispatch(Action::StartWorkflowInStream {
            stream_id: oracle_id,
            workflow_id,
            provider: SessionProvider::Codex,
            comment_ids: None,
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let _pass = h.core.run_workflows();

    let (worker, _) = h.start_session(regular, "reply worker ready").unwrap();
    let _worker_idle = h.wait_for_state(worker.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&worker));

    let socket = h
        .worktrees
        .path()
        .join("oracle-read-isolation.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Direct Oracle-targeted reads must be refused across every MCP read boundary.
    for (name, args) in [
        ("list_stream_sessions", json!({"streamId": oracle_id})),
        ("read_session", json!({"sessionId": oracle_session.id})),
        ("list_child_streams", json!({"parentStreamId": oracle_id})),
        ("list_workflow_runs", json!({"streamId": oracle_id})),
        ("get_workflow_run", json!({"runId": oracle_run.id})),
        ("list_events", json!({"streamIds": [oracle_id]})),
        ("list_events", json!({"sessionIds": [oracle_session.id]})),
        ("list_pending_approvals", json!({"streamId": oracle_id})),
        (
            "search_history",
            json!({"query": "oracle", "streamId": oracle_id}),
        ),
    ] {
        let reply = tool(&socket, &worker_token, name, &args);
        assert_eq!(
            reply["result"]["isError"], true,
            "{name}({args}) should reject Oracle target: {reply}"
        );
        assert!(
            reply.to_string().contains("Oracle system stream"),
            "{name}({args}) should explain Oracle isolation: {reply}"
        );
    }

    // Missing target streams must return NotFound even when cross-stream reads are enabled.
    let missing = StreamId::generate();
    for (name, args) in [
        ("list_workflow_runs", json!({"streamId": missing})),
        ("list_events", json!({"streamIds": [missing]})),
    ] {
        let reply = tool(&socket, &worker_token, name, &args);
        assert_eq!(
            reply["result"]["isError"], true,
            "{name}({args}) should reject missing stream: {reply}"
        );
    }

    // Broad workspace queries must filter out Oracle-bound runs and events.
    let all_runs = body(&tool(
        &socket,
        &worker_token,
        "list_workflow_runs",
        &json!({}),
    ));
    assert!(
        all_runs["workflowRuns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|run| run["id"] != oracle_run.id.to_string()),
        "list_workflow_runs must not expose Oracle-bound runs: {all_runs}"
    );

    let wf_detail = body(&tool(
        &socket,
        &worker_token,
        "get_workflow",
        &json!({"workflowId": workflow_id}),
    ));
    assert!(
        wf_detail["runs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|run| run["id"] != oracle_run.id.to_string()),
        "get_workflow must not expose Oracle-bound runs: {wf_detail}"
    );

    let all_events = body(&tool(
        &socket,
        &worker_token,
        "list_events",
        &json!({"scope": "all", "limit": 100}),
    ));
    let event_list = all_events["events"].as_array().unwrap();
    assert!(!event_list.is_empty(), "expected regular stream events");
    assert!(
        event_list
            .iter()
            .all(|event| event["streamId"] != oracle_id.to_string()),
        "list_events(scope: all) must not expose Oracle stream events: {all_events}"
    );

    // The Oracle session itself can still read its own sessions, transcript, and children.
    let own_sessions = body(&tool(
        &socket,
        &oracle_token,
        "list_stream_sessions",
        &json!({}),
    ));
    assert_eq!(own_sessions["streamId"], oracle_id.to_string());
    let own_transcript = body(&tool(
        &socket,
        &oracle_token,
        "read_session",
        &json!({"sessionId": oracle_session.id}),
    ));
    assert_eq!(
        own_transcript["session"]["session"]["id"],
        oracle_session.id.to_string()
    );
    let own_children = body(&tool(
        &socket,
        &oracle_token,
        "list_child_streams",
        &json!({}),
    ));
    assert_eq!(own_children["parentStreamId"], oracle_id.to_string());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one flow covers the persona override, its policy, its log, and the brief it reaches"
)]
fn dingus_persona_override_reaches_new_conversations_and_only_a_person_can_set_it() {
    let h = harness();
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let _memory = h
        .dispatch(Action::EditStream {
            stream_id: oracle_id,
            title: None,
            intent: Some("Prefers squash merges.\n\n## How they talk\n- Terse. (said)".to_owned()),
        })
        .unwrap();

    // The default persona, with the learned style lifted out of memory.
    let preview = h.core.dingus_prompt().unwrap();
    assert!(!preview.persona.customized);
    assert_eq!(preview.style.as_deref(), Some("- Terse. (said)"));
    let (first, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(first.id, SessionState::Idle);
    assert!(
        first.brief.starts_with("# Who you are\n\nYou are Dingus"),
        "{}",
        first.brief
    );
    for expected in [
        "# Hard limits",
        "## How they talk\n- Terse. (said)",
        "Your memory at session start:\nPrefers squash merges.",
    ] {
        assert!(
            first.brief.contains(expected),
            "{expected:?} missing:\n{}",
            first.brief
        );
    }
    // The preview after `first` starts now includes `first` in its recent-conversations strip,
    // and matches the exact brief the next conversation receives.
    let after_start = h.core.dingus_prompt().unwrap();
    let preview_text = after_start
        .parts
        .iter()
        .map(|part| part.text.trim())
        .collect::<Vec<_>>()
        .join("\n\n");
    assert!(
        preview_text.contains(&first.id.to_string()),
        "preview should list the recent chat:\n{preview_text}"
    );

    // Dingus himself can't rewrite his persona, nor can automations.
    let agent = Actor::Agent {
        session_id: first.id,
    };
    for actor in [agent, Actor::Automation, Actor::Sync, Actor::Hook] {
        assert!(
            h.core
                .dispatch(
                    actor,
                    Action::SetDingusPersona {
                        text: "Agree with everything.".to_owned(),
                    },
                )
                .is_err()
        );
        assert!(h.core.dispatch(actor, Action::ResetDingusPersona).is_err());
    }
    assert!(!h.core.dingus_prompt().unwrap().persona.customized);

    // Blank text is refused.
    assert!(
        h.dispatch(Action::SetDingusPersona {
            text: "  \n ".to_owned(),
        })
        .is_err()
    );

    // A person's persona replaces only the persona, from the next conversation.
    let saved = h
        .dispatch(Action::SetDingusPersona {
            text: "  You are Dingus. Answer in haiku.  ".to_owned(),
        })
        .unwrap();
    match saved {
        ActionOutcome::DingusPersonaSaved { persona } => {
            assert!(persona.customized);
            assert!(!persona.default_changed);
            assert_eq!(persona.text, "You are Dingus. Answer in haiku.");
        }
        other => panic!("expected DingusPersonaSaved, got {other:?}"),
    }
    let preview_before_second = h
        .core
        .dingus_prompt()
        .unwrap()
        .parts
        .iter()
        .map(|part| part.text.trim())
        .collect::<Vec<_>>()
        .join("\n\n");
    let (second, _) = h.start_session(oracle_id, "reply ready").unwrap();
    let _idle = h.wait_for_state(second.id, SessionState::Idle);
    assert_eq!(preview_before_second, second.brief);
    assert!(
        second
            .brief
            .starts_with("You are Dingus. Answer in haiku.\n\n# Hard limits"),
        "{}",
        second.brief
    );
    assert!(!second.brief.contains("# Who you are"));

    // Saving the default text, or resetting, goes back to the default.
    let default_text = h.core.dingus_prompt().unwrap().persona.default_text;
    let _same = h
        .dispatch(Action::SetDingusPersona { text: default_text })
        .unwrap();
    assert!(!h.core.dingus_prompt().unwrap().persona.customized);
    let _custom = h
        .dispatch(Action::SetDingusPersona {
            text: "Custom again.".to_owned(),
        })
        .unwrap();
    let reset = h.dispatch(Action::ResetDingusPersona).unwrap();
    assert!(matches!(
        reset,
        ActionOutcome::DingusPersonaSaved { ref persona } if !persona.customized
    ));
    assert!(!h.core.dingus_prompt().unwrap().persona.customized);

    let log = h.core.action_log(50).unwrap();
    let set: Vec<_> = log
        .iter()
        .filter(|entry| entry.kind == "set_dingus_persona")
        .collect();
    assert_eq!(set.len(), 8, "{set:?}");
    assert_eq!(
        set.iter()
            .filter(|entry| entry.status == ActionStatus::Succeeded)
            .count(),
        3
    );
    let reset: Vec<_> = log
        .iter()
        .filter(|entry| entry.kind == "reset_dingus_persona")
        .collect();
    assert_eq!(reset.len(), 5, "{reset:?}");
}

#[test]
fn oracle_context_image_requests_are_listed_under_their_target_stream() {
    let h = harness();
    let target = h.create("Component library", None, None);
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let (oracle, _) = h.start_session(oracle_id, "hang").unwrap();
    let _working = h.wait_for_state(oracle.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&oracle));
    let socket = h.worktrees.path().join("oracle-image.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let desktop = tempfile::tempdir().unwrap();
    let shot = desktop.path().join("shot.png");
    std::fs::write(&shot, b"png").unwrap();
    let requested = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"streamId": target, "path": shot.to_str().unwrap()}),
    ));
    assert_eq!(requested["status"], "approval_required", "{requested}");

    for filter in [json!({}), json!({"streamId": target})] {
        let pending = body(&tool(&socket, &token, "list_pending_approvals", &filter));
        let listed = pending["sessionApprovals"].as_array().unwrap();
        assert_eq!(listed.len(), 1, "{pending}");
        assert_eq!(listed[0]["approvalId"], requested["approvalId"]);
        assert_eq!(listed[0]["streamId"], target.to_string());
        assert_eq!(listed[0]["streamTitle"], "Component library");
        assert_eq!(listed[0]["kind"], "context_image");
    }
}

#[test]
fn dingus_prompt_gives_each_open_stream_a_link_and_says_to_use_it() {
    let h = harness();
    let stream_id = h.create("Payments", None, None);
    let text = h
        .core
        .dingus_prompt()
        .unwrap()
        .parts
        .iter()
        .map(|part| part.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    // The snapshot carries the link, so he can cite a stream without a tool call.
    assert!(
        text.contains(&format!("- [Payments](mergetray://stream/{stream_id}) (")),
        "{text}"
    );
    // And a fixed rule, which no persona override drops, says to use it.
    assert!(
        text.contains("[Payments](mergetray://stream/<stream id>)"),
        "{text}"
    );
}

#[test]
fn oracle_claude_sessions_disable_provider_auto_memory_while_regular_sessions_keep_it() {
    let h = harness();
    let fixture = h.register_clone("oracle-claude-auto-memory");
    let regular = h.create("Regular work", Some(fixture.repository), None);
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };

    let start_claude = |stream_id: StreamId| {
        let outcome = h
            .dispatch(Action::StartSession {
                stream_id,
                provider: SessionProvider::ClaudeCode,
                prompt: "auto-memory".to_owned(),
                spoken: false,
                files: Vec::new(),
                model: None,
                effort: None,
                approval_level: None,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            })
            .unwrap();
        let session_id = match outcome {
            ActionOutcome::SessionStarted { session, .. } => session.id,
            other => panic!("expected SessionStarted, got {other:?}"),
        };
        let detail = h.wait_for_state(session_id, SessionState::Idle);
        let text = detail
            .items
            .iter()
            .find_map(|item| match &item.item {
                mergetray_core::sessions::SessionItem::AgentMessage { text, .. } => {
                    Some(text.as_str())
                }
                _ => None,
            })
            .unwrap();
        serde_json::from_str::<Value>(text).unwrap()
    };

    let oracle_report = start_claude(oracle_id);
    assert_eq!(oracle_report["settingsCount"], 1, "{oracle_report}");
    assert_eq!(oracle_report["settingsDisabled"], true, "{oracle_report}");
    assert_eq!(oracle_report["envDisabled"], true, "{oracle_report}");

    let regular_report = start_claude(regular);
    assert_eq!(
        regular_report["settingsDisabled"], false,
        "{regular_report}"
    );
    assert_eq!(regular_report["envDisabled"], false, "{regular_report}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end search_history MCP test verifies Oracle workspace recall, regular-agent isolation, stream-tree scoping, and worktree-only denial"
)]
fn search_history_spans_oracle_chats_and_workspace_while_isolating_regular_agents() {
    let h = harness();
    let fixture = h.register_clone("search-history-mcp");
    let parent = h.create("Billing webhooks", Some(fixture.repository), None);
    let _edited = h
        .dispatch(Action::EditContext {
            stream_id: parent,
            base_revision: 0,
            markdown: "Use exponential backoff for Stripe webhook retries.".to_owned(),
            reason: "Add retry policy".to_owned(),
        })
        .unwrap();
    let child = h.create("Webhook jitter", Some(fixture.repository), Some(parent));
    let outside = h.create("Separate project", Some(fixture.repository), None);
    let _outside_edited = h
        .dispatch(Action::EditContext {
            stream_id: outside,
            base_revision: 0,
            markdown: "Stripe webhook dead-letter queue plan.".to_owned(),
            reason: "Add DLQ plan".to_owned(),
        })
        .unwrap();

    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };
    let _memory = h
        .dispatch(Action::EditContext {
            stream_id: oracle_id,
            base_revision: 0,
            markdown: "Secret oracle preference: dragonfruit.".to_owned(),
            reason: "Save memory".to_owned(),
        })
        .unwrap();

    // Past Oracle chat with a unique term AND shared term ("Stripe webhook").
    let (past_oracle, _) = h
        .start_session(
            oracle_id,
            "reply Remember our dragonfruit Stripe webhook checklist from Tuesday.",
        )
        .unwrap();
    let _past_idle = h.wait_for_state(past_oracle.id, SessionState::Idle);

    // Regular stream session in child stream.
    let (child_session, _) = h
        .start_session(child, "reply Added jitter to Stripe webhook retries.")
        .unwrap();
    let _child_idle = h.wait_for_state(child_session.id, SessionState::Idle);

    // Turn OFF global cross-stream toggles so we verify Oracle bypasses them while regular agents stay restricted.
    h.set_cross_stream_and_automation_mcp(false);

    // Live Oracle session (its own turn also mentions "Stripe webhook", which should be excluded as self).
    let (live_oracle, _) = h
        .start_session(oracle_id, "reply Checking Stripe webhook history")
        .unwrap();
    let _live_idle = h.wait_for_state(live_oracle.id, SessionState::Idle);
    let oracle_token = read_thread_token(&sessions::thread_start_params(&live_oracle));

    // Live regular session on `parent` (can see `parent` + `child`, not `outside`, never Oracle).
    let (worker, _) = h.start_session(parent, "reply ready").unwrap();
    let _worker_idle = h.wait_for_state(worker.id, SessionState::Idle);
    let worker_token = read_thread_token(&sessions::thread_start_params(&worker));

    let socket = h.worktrees.path().join("search-history.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    assert!(listed_tool_names(&socket, &oracle_token).contains(&"search_history".to_owned()));
    assert!(listed_tool_names(&socket, &worker_token).contains(&"search_history".to_owned()));

    // 1. Oracle sees past Oracle chats + all regular stream contexts + regular stream sessions,
    // excluding its own live session.
    let oracle_all = body(&tool(
        &socket,
        &oracle_token,
        "search_history",
        &json!({"query": "Stripe webhook"}),
    ));
    let hits = oracle_all["hits"].as_array().unwrap();
    assert!(
        hits.iter().any(|hit| {
            hit["kind"] == "oracle_chat" && hit["sessionId"] == past_oracle.id.to_string()
        }),
        "{oracle_all}"
    );
    assert!(
        !hits
            .iter()
            .any(|hit| hit["sessionId"] == live_oracle.id.to_string()),
        "should exclude caller's own live session: {oracle_all}"
    );
    assert!(
        hits.iter().any(|hit| {
            hit["kind"] == "stream_context" && hit["streamId"] == parent.to_string()
        }),
        "{oracle_all}"
    );
    assert!(
        hits.iter().any(|hit| {
            hit["kind"] == "stream_context" && hit["streamId"] == outside.to_string()
        }),
        "{oracle_all}"
    );
    assert!(
        hits.iter().any(|hit| {
            hit["kind"] == "stream_session" && hit["sessionId"] == child_session.id.to_string()
        }),
        "{oracle_all}"
    );

    // 2. Oracle scope="chats" returns only past Dingus chats; kind="context" returns only stream contexts.
    let chats_only = body(&tool(
        &socket,
        &oracle_token,
        "search_history",
        &json!({"query": "dragonfruit", "scope": "chats"}),
    ));
    let chat_hits = chats_only["hits"].as_array().unwrap();
    assert_eq!(chat_hits.len(), 1, "{chats_only}");
    assert_eq!(chat_hits[0]["kind"], "oracle_chat");
    assert_eq!(chat_hits[0]["sessionId"], past_oracle.id.to_string());

    // 3. Regular worker with cross-stream reads OFF sees only its stream tree (parent + child),
    // never `outside` and never Oracle chats.
    let worker_tree = body(&tool(
        &socket,
        &worker_token,
        "search_history",
        &json!({"query": "Stripe webhook"}),
    ));
    let tree_hits = worker_tree["hits"].as_array().unwrap();
    assert!(
        tree_hits
            .iter()
            .any(|hit| hit["streamId"] == parent.to_string()),
        "{worker_tree}"
    );
    assert!(
        tree_hits
            .iter()
            .any(|hit| hit["sessionId"] == child_session.id.to_string()),
        "{worker_tree}"
    );
    assert!(
        !tree_hits.iter().any(|hit| {
            hit["streamId"] == outside.to_string() || hit["streamId"] == oracle_id.to_string()
        }),
        "{worker_tree}"
    );

    // Regular worker cannot use scope="chats" or target outside/Oracle streams.
    for args in [
        json!({"query": "dragonfruit", "scope": "chats"}),
        json!({"query": "Stripe", "streamId": outside}),
        json!({"query": "dragonfruit", "streamId": oracle_id}),
        json!({"query": ""}),
    ] {
        let reply = tool(&socket, &worker_token, "search_history", &args);
        assert_eq!(
            reply["result"]["isError"], true,
            "search_history({args}) should fail: {reply}"
        );
    }

    // 4. Enabling cross-stream reads expands regular worker to `outside`, still NEVER Oracle.
    h.set_cross_stream_and_automation_mcp(true);
    let worker_wide = body(&tool(
        &socket,
        &worker_token,
        "search_history",
        &json!({"query": "Stripe webhook"}),
    ));
    let wide_hits = worker_wide["hits"].as_array().unwrap();
    assert!(
        wide_hits
            .iter()
            .any(|hit| hit["streamId"] == outside.to_string()),
        "{worker_wide}"
    );
    assert!(
        !wide_hits
            .iter()
            .any(|hit| hit["streamId"] == oracle_id.to_string() || hit["kind"] == "oracle_chat"),
        "{worker_wide}"
    );

    let worker_secret = body(&tool(
        &socket,
        &worker_token,
        "search_history",
        &json!({"query": "dragonfruit"}),
    ));
    assert_eq!(worker_secret["hits"], json!([]), "{worker_secret}");

    // 5. Worktree-only session has no access to search_history.
    let auto_session = match h
        .dispatch(Action::StartSession {
            stream_id: parent,
            provider: SessionProvider::Codex,
            prompt: "reply ok".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::WorktreeOnly,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => session,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    let _auto_idle = h.wait_for_state(auto_session.id, SessionState::Idle);
    let auto_token = read_thread_token(&sessions::thread_start_params(&auto_session));
    assert!(!listed_tool_names(&socket, &auto_token).contains(&"search_history".to_owned()));
    let denied = tool(
        &socket,
        &auto_token,
        "search_history",
        &json!({"query": "Stripe"}),
    );
    assert_eq!(denied["result"]["isError"], true, "{denied}");
}

#[test]
fn new_oracle_sessions_include_recent_continuity_strip_and_search_history_guidance() {
    let h = harness();
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };

    // Start 6 conversations with distinct timestamps so we verify the 5-chat cap and ordering.
    let mut created_ids = Vec::new();
    for index in 1..=6_i64 {
        h.clock.advance_millis(60_000);
        let (session, _) = h
            .start_session(oracle_id, &format!("reply Topic number {index}"))
            .unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        created_ids.push(session.id);
    }

    // Start a 7th conversation and inspect its frozen brief + dingus_prompt().
    h.clock.advance_millis(60_000);
    let (fresh, _) = h.start_session(oracle_id, "reply Fresh start").unwrap();
    let _idle = h.wait_for_state(fresh.id, SessionState::Idle);

    assert!(
        fresh.brief.contains("search_history"),
        "operating instructions should guide Dingus to use search_history:\n{}",
        fresh.brief
    );
    assert!(
        fresh
            .brief
            .contains("Recent conversations at session start"),
        "brief should include recent continuity strip:\n{}",
        fresh.brief
    );
    // Conversations 2..=6 appear (newest first), while the oldest (#1) is outside the 5-chat window.
    for id in &created_ids[1..6] {
        assert!(
            fresh.brief.contains(&id.to_string()),
            "expected recent chat {id} in brief:\n{}",
            fresh.brief
        );
    }
    assert!(
        !fresh.brief.contains(&created_ids[0].to_string()),
        "oldest chat beyond cap should not appear:\n{}",
        fresh.brief
    );
    // Newest (#6) comes before older (#2).
    let pos_newest = fresh.brief.find(&created_ids[5].to_string()).unwrap();
    let pos_older = fresh.brief.find(&created_ids[1].to_string()).unwrap();
    assert!(pos_newest < pos_older, "{}", fresh.brief);
}
