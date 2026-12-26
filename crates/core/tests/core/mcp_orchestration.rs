use std::sync::Arc;

use mergetray_core::actions::{Action, ActionOutcome, ActionStatus, Actor, ActorKind};
use mergetray_core::domain::{Attention, ClosureReason, SnoozeScope};
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::{LinkId, SessionId, StreamId};
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalLevel, ExecutionPolicy, SessionProvider, SessionState,
};
use mergetray_core::status::Involvement;
use serde_json::{Value, json};

use super::external_actions::{body, mcp_request, read_thread_token, tool};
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
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test verifies read_session approvals, queued messages, cancellation, and denial of agent approval resolution"
)]
fn read_session_surfaces_pending_approvals_and_queued_messages_without_allowing_resolution() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("orchestration-read");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Worker", Some(fixture.repository), Some(root));

    let (coordinator, _) = h.start_session(root, "reply ready").unwrap();
    let _coord_idle = h.wait_for_state(coordinator.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&coordinator));

    let (worker, _) = h.start_session(child, "run echo check").unwrap();
    let _waiting = h.wait_for_state(worker.id, SessionState::WaitingForApproval);

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Queue a follow-up message while the delegated session is active.
    let queued = body(&tool(
        &socket,
        &token,
        "queue_session_message",
        &json!({"sessionId": worker.id, "text": "Summarize the check result."}),
    ));
    let message_id = queued["messageId"].as_str().unwrap().to_owned();
    assert_eq!(queued["queuedMessages"].as_array().unwrap().len(), 1);
    assert_eq!(
        queued["queuedMessages"][0]["text"],
        "Summarize the check result."
    );

    // read_session surfaces both pending approvals and queued messages.
    let transcript = body(&tool(
        &socket,
        &token,
        "read_session",
        &json!({"sessionId": worker.id}),
    ));
    let approvals = transcript["approvals"].as_array().unwrap();
    assert_eq!(approvals.len(), 1, "{transcript}");
    assert_eq!(approvals[0]["status"], "pending");
    assert_eq!(approvals[0]["kind"], "command");
    let approval_id =
        mergetray_core::ids::ApprovalId::parse(approvals[0]["id"].as_str().unwrap()).unwrap();
    let queued_messages = transcript["queuedMessages"].as_array().unwrap();
    assert_eq!(queued_messages.len(), 1);
    assert_eq!(queued_messages[0]["id"], message_id);
    assert_eq!(queued_messages[0]["text"], "Summarize the check result.");

    // Coordinators cannot resolve approvals or answer questions themselves.
    let actor = Actor::Agent {
        session_id: coordinator.id,
    };
    let denied_resolve = h
        .core
        .dispatch(
            actor,
            Action::ResolveApproval {
                approval_id,
                decision: ApprovalDecision::Accept,
            },
        )
        .unwrap_err();
    assert!(
        denied_resolve
            .to_string()
            .contains("cannot take this action")
    );
    assert_eq!(h.log("resolve_approval")[0].status, ActionStatus::Failed);

    let denied_answer = h
        .core
        .dispatch(
            actor,
            Action::AnswerSessionQuestion {
                approval_id,
                answers: std::collections::BTreeMap::new(),
            },
        )
        .unwrap_err();
    assert!(
        denied_answer
            .to_string()
            .contains("cannot take this action")
    );

    // Cancel the queued message and verify read_session reflects it.
    let cancelled = body(&tool(
        &socket,
        &token,
        "cancel_queued_message",
        &json!({"sessionId": worker.id, "messageId": message_id}),
    ));
    assert_eq!(cancelled["cancelled"], true);
    let after_cancel = body(&tool(
        &socket,
        &token,
        "read_session",
        &json!({"sessionId": worker.id}),
    ));
    assert!(
        after_cancel["queuedMessages"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Cancelling again fails cleanly.
    let repeat_cancel = tool(
        &socket,
        &token,
        "cancel_queued_message",
        &json!({"sessionId": worker.id, "messageId": message_id}),
    );
    assert_eq!(repeat_cancel["result"]["isError"], true);

    // Dispatching QueueSessionMessage directly returns the exact generated message_id in ActionOutcome.
    let ActionOutcome::SessionMessageQueued {
        message_id: direct_message_id,
        ..
    } = h
        .dispatch(Action::QueueSessionMessage {
            session_id: worker.id,
            text: "Second queued follow-up.".to_owned(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("expected SessionMessageQueued");
    };
    let queued_after_direct = h.session(worker.id).queued_messages;
    assert_eq!(queued_after_direct.len(), 1);
    assert_eq!(queued_after_direct[0].id, direct_message_id);

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: worker.id,
        })
        .unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end session orchestration covers start, follow-up, retry, queue/cancel, interrupt, end, self-targeting and Full-access guards"
)]
fn orchestration_mcp_controls_delegated_sessions_with_guards_and_action_log() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("orchestration-sessions");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child_prompt = h.create("Child prompt", Some(fixture.repository), Some(root));
    let child_intent = h.create("Child intent", Some(fixture.repository), Some(root));
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: child_intent,
            title: None,
            intent: Some("Implement the parser check".to_owned()),
        })
        .unwrap();

    let (coordinator, _) = h.start_session(root, "reply Coordinator ready").unwrap();
    let _coord_idle = h.wait_for_state(coordinator.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&coordinator));

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Start a session with an explicit prompt in an existing child stream.
    let started = body(&tool(
        &socket,
        &token,
        "start_session",
        &json!({"streamId": child_prompt, "prompt": "reply First answer"}),
    ));
    let worker_id = SessionId::parse(started["sessionId"].as_str().unwrap()).unwrap();
    assert_eq!(started["streamId"], child_prompt.to_string());
    let _idle = h.wait_for_state(worker_id, SessionState::Idle);
    let start_log = h.log("start_session");
    assert_eq!(start_log[0].actor, ActorKind::Agent);
    assert_eq!(start_log[0].actor_session_id, Some(coordinator.id));
    assert_eq!(start_log[0].status, ActionStatus::Succeeded);

    // Start a session without prompt -> uses StartStreamWork for the child's intent.
    let started_work = body(&tool(
        &socket,
        &token,
        "start_session",
        &json!({"streamId": child_intent}),
    ));
    let work_session_id = SessionId::parse(started_work["sessionId"].as_str().unwrap()).unwrap();
    assert_eq!(started_work["streamId"], child_intent.to_string());
    assert!(
        h.session(work_session_id)
            .summary
            .session
            .brief
            .contains("Implement the parser check")
    );
    let _work_idle = h.wait_for_state(work_session_id, SessionState::Idle);
    assert_eq!(h.log("start_stream_work")[0].actor, ActorKind::Agent);

    // Send a follow-up to the idle delegated session.
    let followed = body(&tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": worker_id, "text": "reply Second answer"}),
    ));
    assert_eq!(followed["sessionId"], worker_id.to_string());
    wait_until("second turn finishes", || {
        let detail = h.session(worker_id);
        detail.turns.len() == 2 && detail.summary.session.state == SessionState::Idle
    });
    assert_eq!(h.log("send_follow_up")[0].actor, ActorKind::Agent);
    assert_eq!(
        h.log("send_follow_up")[0].actor_session_id,
        Some(coordinator.id)
    );

    // Fail a turn and retry it via retry_session.
    let _failed_start = body(&tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": worker_id, "text": "fail"}),
    ));
    let _failed = h.wait_for_state(worker_id, SessionState::Failed);
    let retried = body(&tool(
        &socket,
        &token,
        "retry_session",
        &json!({"sessionId": worker_id}),
    ));
    assert_eq!(retried["sessionId"], worker_id.to_string());
    wait_until("retry turn finishes", || {
        let detail = h.session(worker_id);
        detail.turns.len() == 4 && detail.summary.session.state == SessionState::Idle
    });
    assert_eq!(h.log("retry_session")[0].actor, ActorKind::Agent);

    // Hang a turn: send_follow_up and end_session fail while busy; queue/cancel, interrupt, and end succeed.
    let _hung = body(&tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": worker_id, "text": "hang"}),
    ));
    let _working = h.wait_for_state(worker_id, SessionState::Working);

    let busy_follow_up = tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": worker_id, "text": "reply too soon"}),
    );
    assert_eq!(busy_follow_up["result"]["isError"], true);

    let busy_end = tool(
        &socket,
        &token,
        "end_session",
        &json!({"sessionId": worker_id}),
    );
    assert_eq!(busy_end["result"]["isError"], true);

    let interrupted = body(&tool(
        &socket,
        &token,
        "interrupt_session",
        &json!({"sessionId": worker_id}),
    ));
    assert_eq!(interrupted["interrupted"], true);
    let _stopped = h.wait_for_state(worker_id, SessionState::Interrupted);
    assert_eq!(h.log("interrupt_session")[0].actor, ActorKind::Agent);

    let ended = body(&tool(
        &socket,
        &token,
        "end_session",
        &json!({"sessionId": worker_id}),
    ));
    assert_eq!(ended["ended"], true);
    assert!(ended["endedAt"].is_number());
    assert!(h.session(worker_id).summary.session.ended_at.is_some());
    assert_eq!(h.log("end_session")[0].actor, ActorKind::Agent);

    // Coordinators cannot control observation sessions even within their own subtree.
    let ActionOutcome::SessionStarted {
        session: observation,
        ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::Observation { tools: Vec::new() },
            provider: SessionProvider::Codex,
            stream_id: child_prompt,
            prompt: "reply Observing".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected Observation session");
    };
    let _obs_idle = h.wait_for_state(observation.id, SessionState::Idle);
    for (name, args) in [
        (
            "send_follow_up",
            json!({"sessionId": observation.id, "text": "reply no"}),
        ),
        (
            "queue_session_message",
            json!({"sessionId": observation.id, "text": "no"}),
        ),
        (
            "cancel_queued_message",
            json!({"sessionId": observation.id, "messageId": "missing"}),
        ),
        ("retry_session", json!({"sessionId": observation.id})),
        ("interrupt_session", json!({"sessionId": observation.id})),
        ("end_session", json!({"sessionId": observation.id})),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "controlling observation session via {name} must fail: {refused}"
        );
        let text = refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("");
        assert!(
            text.contains("observation session"),
            "expected observation session denial for {name}, got: {text}"
        );
    }

    // Self-targeting is always refused.
    for (name, args) in [
        (
            "start_session",
            json!({"streamId": root, "prompt": "reply self"}),
        ),
        (
            "send_follow_up",
            json!({"sessionId": coordinator.id, "text": "reply self"}),
        ),
        (
            "queue_session_message",
            json!({"sessionId": coordinator.id, "text": "self"}),
        ),
        (
            "cancel_queued_message",
            json!({"sessionId": coordinator.id, "messageId": "missing"}),
        ),
        ("retry_session", json!({"sessionId": coordinator.id})),
        ("interrupt_session", json!({"sessionId": coordinator.id})),
        ("end_session", json!({"sessionId": coordinator.id})),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "self-targeting {name} must fail: {refused}"
        );
    }

    // Explicit Full access escalation is refused everywhere.
    for (name, args) in [
        (
            "start_session",
            json!({
                "streamId": child_prompt,
                "prompt": "reply full",
                "approvalLevel": "codex_full_access"
            }),
        ),
        (
            "send_follow_up",
            json!({
                "sessionId": work_session_id,
                "text": "reply full",
                "approvalLevel": "codex_full_access"
            }),
        ),
        (
            "retry_session",
            json!({
                "sessionId": work_session_id,
                "approvalLevel": "codex_full_access"
            }),
        ),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "full access {name} must fail: {refused}"
        );
    }

    // Unknown model is rejected on start_session and send_follow_up.
    let bad_model_start = tool(
        &socket,
        &token,
        "start_session",
        &json!({"streamId": child_prompt, "prompt": "reply x", "model": "not-a-model"}),
    );
    assert_eq!(bad_model_start["result"]["isError"], true);
    let bad_model_follow = tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": work_session_id, "text": "reply x", "model": "not-a-model"}),
    );
    assert_eq!(bad_model_follow["result"]["isError"], true);

    // Omitting approvalLevel on start_session must not inherit Full access from Settings.
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let agy_started = body(&tool(
        &socket,
        &token,
        "start_session",
        &json!({
            "streamId": child_prompt,
            "prompt": "echo",
            "provider": "antigravity"
        }),
    ));
    let agy_id = SessionId::parse(agy_started["sessionId"].as_str().unwrap()).unwrap();
    assert_eq!(
        h.session(agy_id).summary.session.approval_level,
        Some(ApprovalLevel::AntigravityAuto)
    );
    let _agy_idle = h.wait_for_state(agy_id, SessionState::Idle);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test covers list_repositories, cross-repo child creation, top-level stream creation, and Full-access guards"
)]
fn orchestration_mcp_lists_repositories_selects_child_repo_and_creates_top_level_streams() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("repo-alpha");
    let repo_b = h.register_clone("repo-beta");
    let root = h.create("Root", Some(repo_a.repository), None);
    let outside = h.create("Outside", Some(repo_b.repository), None);

    let (coordinator, _) = h.start_session(root, "reply ready").unwrap();
    let _idle = h.wait_for_state(coordinator.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&coordinator));

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // list_repositories works even when cross-stream MCP access is off.
    let repos = body(&tool(&socket, &token, "list_repositories", &json!({})));
    let repo_ids: Vec<&str> = repos["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|repo| repo["id"].as_str().unwrap())
        .collect();
    assert!(repo_ids.contains(&repo_a.repository.to_string().as_str()));
    assert!(repo_ids.contains(&repo_b.repository.to_string().as_str()));

    // create_child_stream can select a different registered repository.
    let cross_repo_child = body(&tool(
        &socket,
        &token,
        "create_child_stream",
        &json!({
            "title": "API fix",
            "intent": "Fix API token refresh",
            "repositoryId": repo_b.repository
        }),
    ));
    let cross_repo_id = StreamId::parse(cross_repo_child["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        h.detail(cross_repo_id).summary.stream.repository_id,
        Some(repo_b.repository)
    );
    assert_eq!(
        cross_repo_child["repositoryId"],
        repo_b.repository.to_string()
    );

    // Omitting repositoryId still inherits parent's repository.
    let inherited_child = body(&tool(
        &socket,
        &token,
        "create_child_stream",
        &json!({"title": "App fix", "intent": "Update app retry"}),
    ));
    let inherited_id = StreamId::parse(inherited_child["id"].as_str().unwrap()).unwrap();
    assert_eq!(
        h.detail(inherited_id).summary.stream.repository_id,
        Some(repo_a.repository)
    );

    // Top-level stream creation is hidden and refused while cross-stream MCP access is off.
    assert!(
        !listed_tool_names(&socket, &token)
            .iter()
            .any(|name| name == "create_stream")
    );
    let denied_top = tool(
        &socket,
        &token,
        "create_stream",
        &json!({"title": "Standalone", "intent": "Plan release"}),
    );
    assert_eq!(denied_top["result"]["isError"], true);

    // Turn cross-stream MCP access on: create_stream becomes available and cross-stream parents work.
    h.set_cross_stream_and_automation_mcp(true);
    assert!(
        listed_tool_names(&socket, &token)
            .iter()
            .any(|name| name == "create_stream")
    );

    let top_repo = body(&tool(
        &socket,
        &token,
        "create_stream",
        &json!({
            "title": "Release checklist",
            "intent": "Verify release notes",
            "repositoryId": repo_b.repository,
            "startWork": true
        }),
    ));
    let top_repo_id = StreamId::parse(top_repo["id"].as_str().unwrap()).unwrap();
    let top_session_id = SessionId::parse(top_repo["sessionId"].as_str().unwrap()).unwrap();
    assert!(top_repo["startError"].is_null());
    assert_eq!(h.detail(top_repo_id).summary.stream.parent_id, None);
    assert_eq!(
        h.detail(top_repo_id).summary.stream.repository_id,
        Some(repo_b.repository)
    );
    let _top_idle = h.wait_for_state(top_session_id, SessionState::Idle);

    // Top-level stream without repository (cross-repo umbrella).
    let umbrella = body(&tool(
        &socket,
        &token,
        "create_stream",
        &json!({
            "title": "Q4 migration",
            "intent": "Coordinate cross-repo migration",
            "repositoryId": null
        }),
    ));
    let umbrella_id = StreamId::parse(umbrella["id"].as_str().unwrap()).unwrap();
    assert_eq!(h.detail(umbrella_id).summary.stream.parent_id, None);
    assert_eq!(h.detail(umbrella_id).summary.stream.repository_id, None);

    // Explicit Full-access on create_stream with startWork is refused.
    let full_denied = body(&tool(
        &socket,
        &token,
        "create_stream",
        &json!({
            "title": "No full access",
            "intent": "Should not start with full access",
            "repositoryId": repo_b.repository,
            "startWork": true,
            "approvalLevel": "codex_full_access"
        }),
    ));
    assert!(full_denied["sessionId"].is_null());
    assert!(
        full_denied["startError"]
            .as_str()
            .unwrap()
            .contains("cannot take this action")
    );

    // Cross-stream parent on create_child_stream and list_child_streams works when enabled.
    let outside_child = body(&tool(
        &socket,
        &token,
        "create_child_stream",
        &json!({
            "title": "Outside sub",
            "intent": "Work under outside stream",
            "parentStreamId": outside
        }),
    ));
    let outside_children = body(&tool(
        &socket,
        &token,
        "list_child_streams",
        &json!({"parentStreamId": outside}),
    ));
    assert_eq!(outside_children["children"][0]["id"], outside_child["id"]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end stream metadata, organization, lifecycle, subtree-vs-cross-stream scoping, and WorktreeOnly denial"
)]
fn orchestration_mcp_manages_stream_metadata_organization_lifecycle_and_scope() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("meta-repo-a");
    let repo_b = h.register_clone("meta-repo-b");
    let issue_ref = IssueRef {
        repo: RepoRef::new("acme", "meta-repo-a").unwrap(),
        number: 42,
    };
    h.github.add_issue(&issue_ref, "Fix stream metadata");
    let outside_issue_ref = IssueRef {
        repo: RepoRef::new("acme", "meta-repo-b").unwrap(),
        number: 77,
    };
    h.github.add_issue(&outside_issue_ref, "Outside issue");

    let root = h.create("Root", Some(repo_a.repository), None);
    let child = h.create("Child", Some(repo_a.repository), Some(root));
    let grandchild = h.create("Grandchild", Some(repo_a.repository), Some(child));
    let empty_child = h.create("Empty", Some(repo_a.repository), Some(root));
    let outside = h.create("Outside", Some(repo_b.repository), None);
    let (outside_session, _) = h.start_session(outside, "reply Outside").unwrap();
    let _outside_idle = h.wait_for_state(outside_session.id, SessionState::Idle);

    let (coordinator, _) = h.start_session(root, "reply Coordinator").unwrap();
    let _coord_idle = h.wait_for_state(coordinator.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&coordinator));

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // --- Metadata on child stream ---
    let renamed = body(&tool(
        &socket,
        &token,
        "rename_stream",
        &json!({"streamId": child, "title": "Child v2"}),
    ));
    assert_eq!(renamed["title"], "Child v2");

    // Agents still cannot bypass edit_context via EditStream { intent: Some(_) }.
    let intent_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: coordinator.id,
            },
            Action::EditStream {
                stream_id: child,
                title: None,
                intent: Some("Bypassed intent".to_owned()),
            },
        )
        .unwrap_err();
    assert!(
        intent_denied
            .to_string()
            .contains("cannot take this action")
    );

    let _noted = body(&tool(
        &socket,
        &token,
        "set_stream_note",
        &json!({"streamId": child, "text": "Waiting on QA"}),
    ));
    assert_eq!(
        h.detail(child).summary.stream.note.as_ref().unwrap().text,
        "Waiting on QA"
    );
    let _cleared_note = body(&tool(
        &socket,
        &token,
        "set_stream_note",
        &json!({"streamId": child, "text": ""}),
    ));
    assert!(h.detail(child).summary.stream.note.is_none());

    let _typed = body(&tool(
        &socket,
        &token,
        "set_stream_work_type",
        &json!({"streamId": child, "workType": "Epic"}),
    ));
    assert_eq!(
        h.detail(child).summary.stream.work_type.as_deref(),
        Some("Epic")
    );

    let kind = body(&tool(
        &socket,
        &token,
        "set_stream_kind",
        &json!({"streamId": child, "kind": "issue"}),
    ));
    assert_eq!(kind["kind"], "issue");
    assert_eq!(
        h.detail(child).summary.stream.kind,
        mergetray_core::domain::StreamKind::Issue
    );
    let fetched = body(&tool(
        &socket,
        &token,
        "get_stream",
        &json!({"streamId": child}),
    ));
    assert_eq!(fetched["stream"]["kind"], "issue", "{fetched}");

    let _inv = body(&tool(
        &socket,
        &token,
        "set_stream_involvement",
        &json!({"streamId": child, "involvement": "team"}),
    ));
    assert_eq!(
        h.detail(child).summary.status.involvement,
        Involvement::Team
    );
    let _inv_clear = body(&tool(
        &socket,
        &token,
        "set_stream_involvement",
        &json!({"streamId": child, "involvement": null}),
    ));

    // Attach and unlink an issue on child stream.
    let attached = body(&tool(
        &socket,
        &token,
        "attach_issue",
        &json!({"streamId": child, "reference": "acme/meta-repo-a#42"}),
    ));
    let link_id = LinkId::parse(attached["linkId"].as_str().unwrap()).unwrap();
    assert_eq!(h.detail(child).links.len(), 1);
    let _unlinked = body(&tool(
        &socket,
        &token,
        "unlink_issue",
        &json!({"streamId": child, "linkId": link_id}),
    ));
    assert!(h.detail(child).links.is_empty());

    // --- Organization inside subtree ---
    let moved = body(&tool(
        &socket,
        &token,
        "move_stream",
        &json!({"streamId": child, "repositoryId": repo_b.repository}),
    ));
    assert_eq!(moved["repositoryId"], repo_b.repository.to_string());
    assert_eq!(
        h.detail(child).summary.stream.repository_id,
        Some(repo_b.repository)
    );

    // Reparent grandchild directly under root (inside subtree).
    let _reparented = body(&tool(
        &socket,
        &token,
        "set_stream_parent",
        &json!({"streamIds": [grandchild], "parentStreamId": root}),
    ));
    assert_eq!(h.detail(grandchild).summary.stream.parent_id, Some(root));
    // Move grandchild back under child to test completion blockers.
    let _back = body(&tool(
        &socket,
        &token,
        "set_stream_parent",
        &json!({"streamIds": [grandchild], "parentStreamId": child}),
    ));
    assert_eq!(h.detail(grandchild).summary.stream.parent_id, Some(child));

    // Promoting to top-level or touching outside streams is refused while cross-stream is off.
    let promote_denied = tool(
        &socket,
        &token,
        "set_stream_parent",
        &json!({"streamIds": [grandchild], "parentStreamId": null}),
    );
    assert_eq!(promote_denied["result"]["isError"], true);

    // --- Lifecycle inside subtree ---
    let future = mergetray_core::time::Clock::now(&*h.clock)
        .plus_millis(HOUR)
        .as_millis();
    let snoozed = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "snoozed", "until": future, "scope": "branch"}),
    ));
    assert_eq!(snoozed["attention"], "snoozed");
    assert_eq!(
        h.detail(child).summary.stream.snooze_scope,
        Some(SnoozeScope::Branch)
    );

    // Passing snooze parameters on non-snoozed state is rejected.
    let bad_active = tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "active", "until": future}),
    );
    assert_eq!(bad_active["result"]["isError"], true);

    // Wake/reopen child.
    let woken = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "active"}),
    ));
    assert_eq!(woken["attention"], "active");

    // Marking child done while grandchild is open is blocked by existing completion checks.
    let blocked_done = tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "done"}),
    );
    assert_eq!(blocked_done["result"]["isError"], true);
    assert!(
        blocked_done
            .to_string()
            .contains("1 sub-stream is still open")
    );

    // Cancel/archive grandchild, then mark child done, then reopen child.
    let cancelled_gc = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": grandchild, "state": "cancelled"}),
    ));
    assert_eq!(cancelled_gc["attention"], "done");
    assert_eq!(
        h.detail(grandchild).summary.stream.closure.unwrap().reason,
        Some(ClosureReason::Cancelled)
    );
    // Ensure retiring a completed child worktree does not log spurious failed retire_environment.
    assert!(
        h.log("retire_environment")
            .iter()
            .all(|entry| entry.status == ActionStatus::Succeeded)
    );

    let done_child = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "done"}),
    ));
    assert_eq!(done_child["attention"], "done");
    assert_eq!(
        h.detail(child).summary.stream.closure.unwrap().reason,
        Some(ClosureReason::Resolved)
    );

    let reopened = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": child, "state": "active"}),
    ));
    assert_eq!(reopened["attention"], "active");
    assert_eq!(h.detail(child).summary.stream.attention, Attention::Active);

    // Discard empty child succeeds; discarding non-empty child or own stream fails.
    let discarded = body(&tool(
        &socket,
        &token,
        "discard_stream",
        &json!({"streamId": empty_child}),
    ));
    assert_eq!(discarded["discarded"], true);
    assert!(h.core.stream_detail(empty_child).is_err());

    let non_empty_discard = tool(
        &socket,
        &token,
        "discard_stream",
        &json!({"streamId": child}),
    );
    assert_eq!(non_empty_discard["result"]["isError"], true);

    let own_discard = tool(
        &socket,
        &token,
        "discard_stream",
        &json!({"streamId": root}),
    );
    assert_eq!(own_discard["result"]["isError"], true);

    // --- Outside-subtree actions are all denied while cross-stream MCP access is off ---
    let ActionOutcome::SourceLinked {
        link: outside_link, ..
    } = h
        .dispatch(Action::LinkSource {
            stream_id: outside,
            source: SourceInput::GithubIssue {
                issue: outside_issue_ref,
            },
        })
        .unwrap()
    else {
        panic!("expected SourceLinked");
    };
    for (name, args) in [
        (
            "rename_stream",
            json!({"streamId": outside, "title": "Nope"}),
        ),
        (
            "attach_issue",
            json!({"streamId": outside, "reference": "acme/meta-repo-b#88"}),
        ),
        (
            "unlink_issue",
            json!({"streamId": outside, "linkId": outside_link.id}),
        ),
        (
            "set_stream_note",
            json!({"streamId": outside, "text": "Nope"}),
        ),
        (
            "set_stream_work_type",
            json!({"streamId": outside, "workType": "Bug"}),
        ),
        (
            "set_stream_involvement",
            json!({"streamId": outside, "involvement": "team"}),
        ),
        (
            "move_stream",
            json!({"streamId": outside, "repositoryId": null}),
        ),
        (
            "set_stream_parent",
            json!({"streamIds": [outside], "parentStreamId": root}),
        ),
        (
            "set_stream_attention",
            json!({"streamId": outside, "state": "cancelled"}),
        ),
        ("discard_stream", json!({"streamId": outside})),
        (
            "start_session",
            json!({"streamId": outside, "prompt": "reply no"}),
        ),
        (
            "send_follow_up",
            json!({"sessionId": outside_session.id, "text": "reply no"}),
        ),
        (
            "queue_session_message",
            json!({"sessionId": outside_session.id, "text": "reply no"}),
        ),
        (
            "cancel_queued_message",
            json!({"sessionId": outside_session.id, "messageId": "msg-outside"}),
        ),
        ("retry_session", json!({"sessionId": outside_session.id})),
        (
            "interrupt_session",
            json!({"sessionId": outside_session.id}),
        ),
        ("end_session", json!({"sessionId": outside_session.id})),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "outside {name} must fail when cross-stream is off: {refused}"
        );
    }

    // --- Turning cross-stream MCP access ON expands scope to outside streams ---
    h.set_cross_stream_and_automation_mcp(true);
    let outside_renamed = body(&tool(
        &socket,
        &token,
        "rename_stream",
        &json!({"streamId": outside, "title": "Outside v2"}),
    ));
    assert_eq!(outside_renamed["title"], "Outside v2");

    let promoted = body(&tool(
        &socket,
        &token,
        "set_stream_parent",
        &json!({"streamIds": [grandchild], "parentStreamId": null}),
    ));
    assert_eq!(promoted["parentStreamId"], Value::Null);
    assert_eq!(h.detail(grandchild).summary.stream.parent_id, None);

    let outside_follow = body(&tool(
        &socket,
        &token,
        "send_follow_up",
        &json!({"sessionId": outside_session.id, "text": "reply Cross-stream follow-up"}),
    ));
    assert_eq!(outside_follow["sessionId"], outside_session.id.to_string());
    wait_until("outside follow-up finishes", || {
        let detail = h.session(outside_session.id);
        detail.turns.len() == 2 && detail.summary.session.state == SessionState::Idle
    });
    let _outside_ended = body(&tool(
        &socket,
        &token,
        "end_session",
        &json!({"sessionId": outside_session.id}),
    ));
    let _outside_done = body(&tool(
        &socket,
        &token,
        "set_stream_attention",
        &json!({"streamId": outside, "state": "done"}),
    ));
    assert_eq!(h.detail(outside).summary.stream.attention, Attention::Done);

    // --- WorktreeOnly sessions never see or can call orchestration tools even when opted in ---
    let ActionOutcome::SessionStarted {
        session: worktree_only,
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
    let auto_token = read_thread_token(&sessions::thread_start_params(&worktree_only));
    let auto_tools = listed_tool_names(&socket, &auto_token);
    for forbidden in [
        "start_session",
        "send_follow_up",
        "queue_session_message",
        "cancel_queued_message",
        "retry_session",
        "interrupt_session",
        "end_session",
        "list_repositories",
        "create_stream",
        "set_stream_note",
        "set_stream_work_type",
        "set_stream_kind",
        "set_stream_involvement",
        "unlink_issue",
        "move_stream",
        "set_stream_parent",
        "set_stream_attention",
        "discard_stream",
    ] {
        assert!(
            !auto_tools.iter().any(|name| name == forbidden),
            "WorktreeOnly must not list {forbidden}"
        );
        let refused = tool(&socket, &auto_token, forbidden, &json!({}));
        assert_eq!(
            refused["result"]["isError"], true,
            "WorktreeOnly must refuse {forbidden}: {refused}"
        );
    }
    // WorktreeOnly must not probe outside streams via attach_issue even when cross-stream MCP access is on.
    let auto_outside_attach = tool(
        &socket,
        &auto_token,
        "attach_issue",
        &json!({"streamId": outside, "reference": "not-a-valid-ref"}),
    );
    assert_eq!(auto_outside_attach["result"]["isError"], true);
    let auto_attach_error = auto_outside_attach["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(
        auto_attach_error.contains("stream tree"),
        "expected stream-tree scope denial for WorktreeOnly attach_issue, got: {auto_attach_error}"
    );
    let _auto_idle = h.wait_for_state(worktree_only.id, SessionState::Idle);
}
