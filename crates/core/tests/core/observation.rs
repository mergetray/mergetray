use super::*;
use mergetray_core::sessions::{ExecutionPolicy, Session, SessionState};

fn policy(h: &Harness) -> ExecutionPolicy {
    let tools = h.core.observation_tools().unwrap();
    assert_eq!(tools.len(), 1, "mutating query must not be selectable");
    ExecutionPolicy::Observation { tools }
}

fn start(h: &Harness, stream_id: StreamId, execution_policy: ExecutionPolicy) -> Session {
    match h
        .dispatch(Action::StartSession {
            approval_level: None,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            stream_id,
            execution_policy,
            prompt: "reply observed".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("{other:?}"),
    }
}

fn provider_file(session: &Session, suffix: &str) -> PathBuf {
    fake_state_dir("mergetray-fake-codex").join(format!("{}{suffix}", session.provider_thread_id))
}

fn settings(session: &Session, suffix: &str) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(provider_file(session, suffix)).unwrap()).unwrap()
}

#[test]
fn observation_policy_survives_end_reopen_restart_and_follow_up_and_denies_agent_writes() {
    use super::tasks::reopen;
    let mut h = harness();
    let database = h.worktrees.path().join("observation.sqlite");
    reopen(&mut h, &database);
    let fixture = h.register_clone("observation");
    let stream = h.create("Observe", Some(fixture.repository), None);
    let policy = policy(&h);
    let session = start(&h, stream, policy.clone());
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let launch = settings(&session, ".start.json");
    assert_eq!(launch["sandbox"], "read-only");
    assert_eq!(launch["approvalPolicy"], "never");
    assert!(launch["config"].get("mcp_servers.mergetray").is_none());
    assert!(
        launch["config"]
            .get("sandbox_workspace_write.writable_roots")
            .is_none()
    );
    for key in [
        "features.shell_tool",
        "features.unified_exec",
        "features.apps",
        "features.plugins",
        "features.browser_use",
        "features.hooks",
        "mcp_servers.writer.enabled",
    ] {
        assert_eq!(launch["config"][key], false, "{key}");
    }
    assert_eq!(
        launch["config"]["mcp_servers.reader.enabled_tools"],
        serde_json::json!(["health"])
    );
    let inventory = settings(&session, ".inventory.json");
    assert_eq!(inventory["threadId"], session.provider_thread_id);
    assert_eq!(inventory["cursor"], "second");
    let _working = h.follow_up(session.id, "hang").unwrap();
    let _active = h.wait_for_state(session.id, SessionState::Working);
    let error = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::CreateStream {
                title: "Forbidden child".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: Some(stream),
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Observation sessions cannot change")
    );
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Interrupted);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    reopen(&mut h, &database);
    assert_eq!(
        h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .execution_policy,
        policy
    );
    let _follow_up = h.follow_up(session.id, "reply resumed").unwrap();
    let resumed = h
        .wait_for_state(session.id, SessionState::Idle)
        .summary
        .session;
    assert_eq!(resumed.execution_policy, policy);
    assert!(resumed.ended_at.is_none());
    let resume = settings(&session, ".resume.json");
    assert_eq!(resume["config"], launch["config"]);
    assert_eq!(resume["sandbox"], "read-only");
    let _again = h.follow_up(session.id, "reply again").unwrap();
    assert_eq!(
        h.wait_for_state(session.id, SessionState::Idle)
            .summary
            .session
            .execution_policy,
        policy
    );
}

#[test]
fn unsafe_or_unavailable_catalog_blocks_follow_up_before_the_provider_receives_a_turn() {
    let h = harness();
    let fixture = h.register_clone("catalog");
    let stream = h.create("Catalog", Some(fixture.repository), None);
    let selected = policy(&h);
    let session = start(&h, stream, selected.clone());
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let original_turn = settings(&session, ".turn.json");
    let ExecutionPolicy::Observation { tools } = &selected else {
        panic!("observation");
    };
    let tool = tools.first().unwrap();
    let valid = serde_json::json!({ "name":"reader", "pluginId":null, "httpOrigin":"https://reader.example", "tools": { "health":tool.descriptor }, "resources":[], "resourceTemplates":[] });
    let mut mutated = valid.clone();
    mutated["tools"]["health"]["annotations"]["readOnlyHint"] = serde_json::json!(false);
    let mut unexpected = valid.clone();
    unexpected["tools"]["query"] =
        serde_json::json!({ "name":"query", "annotations": { "readOnlyHint":true } });
    let mut changed_schema = valid.clone();
    changed_schema["tools"]["health"]["inputSchema"] = serde_json::json!({"type":"string"});
    let mut unselected = valid.clone();
    unselected["name"] = serde_json::json!("writer");
    let mut unavailable = valid;
    unavailable["tools"] = serde_json::json!({});
    for (catalog, message) in [
        (mutated, "Unsafe observation catalog"),
        (unexpected, "Unsafe observation catalog"),
        (changed_schema, "Unsafe observation catalog"),
        (unselected, "Unsafe observation catalog"),
        (unavailable, "Observation access unavailable"),
    ] {
        std::fs::write(
            provider_file(&session, ".catalog.json"),
            serde_json::json!([catalog]).to_string(),
        )
        .unwrap();
        let error = h.follow_up(session.id, "reply must not run").unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        assert_eq!(settings(&session, ".turn.json"), original_turn);
    }
}

#[test]
fn observation_cannot_accept_an_unexpected_provider_approval() {
    use mergetray_core::sessions::ApprovalDecision;
    let h = harness();
    let fixture = h.register_clone("no-escalation");
    let stream = h.create("No escalation", Some(fixture.repository), None);
    let session = start(&h, stream, policy(&h));
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _sent = h
        .follow_up(session.id, "run touch observation-write")
        .unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
    let approval = waiting.approvals.first().unwrap();
    for decision in [ApprovalDecision::Accept, ApprovalDecision::AcceptForSession] {
        let error = h
            .dispatch(Action::ResolveApproval {
                approval_id: approval.id,
                decision,
            })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("cannot grant additional permissions")
        );
    }
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let path = h.detail(stream).environment.unwrap().environment.path;
    assert!(!Path::new(&path).join("observation-write").exists());
}
