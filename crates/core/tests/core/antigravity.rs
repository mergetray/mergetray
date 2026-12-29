//! Antigravity sessions inside MergeTray: a supervised `agy acp` process,
//! against the fake `agy`, which is scripted by the prompt's last line.

use mergetray_core::ids::SessionId;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalLevel, ApprovalStatus, ExecutionPolicy, ItemStatus,
    Session, SessionItem, SessionProvider, SessionState, TurnStatus,
};

use super::*;

impl Harness {
    fn start_antigravity(
        &self,
        stream_id: StreamId,
        prompt: &str,
        approval_level: Option<ApprovalLevel>,
    ) -> Result<Session, CoreError> {
        match self.dispatch(Action::StartSession {
            approval_level,
            execution_policy: ExecutionPolicy::Ordinary,
            provider: SessionProvider::Antigravity,
            stream_id,
            prompt: prompt.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: Some("fake-gemini".into()),
            effort: Some("low".into()),
        })? {
            ActionOutcome::SessionStarted { session, .. } => Ok(*session),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn antigravity(&self, session_id: SessionId) -> SessionDetail {
        self.core.session_detail(session_id).unwrap()
    }

    /// Waits until the session has finished `turns` turns and is no longer working.
    fn wait_for_antigravity_turns(&self, session_id: SessionId, turns: usize) -> SessionDetail {
        wait_until(&format!("{turns} finished Antigravity turns"), || {
            let detail = self.antigravity(session_id);
            !detail.summary.session.state.is_active()
                && detail.turns.len() == turns
                && detail
                    .turns
                    .iter()
                    .all(|turn| turn.status != TurnStatus::InProgress)
        });
        self.antigravity(session_id)
    }

    fn wait_for_antigravity_state(&self, session_id: SessionId, state: SessionState) {
        wait_until(&format!("Antigravity to be {state}"), || {
            self.antigravity(session_id).summary.session.state == state
        });
    }

    fn resolve_pending_antigravity_approval(
        &self,
        session_id: SessionId,
        decision: ApprovalDecision,
    ) -> mergetray_core::sessions::Approval {
        self.wait_for_antigravity_state(session_id, SessionState::WaitingForApproval);
        let approval = self
            .antigravity(session_id)
            .approvals
            .into_iter()
            .find(|approval| approval.status == ApprovalStatus::Pending)
            .unwrap();
        let _resolved = self
            .dispatch(Action::ResolveApproval {
                approval_id: approval.id,
                decision,
            })
            .unwrap();
        approval
    }
}

/// A stream in a trusted repository. A title containing "Needs sign in"
/// makes the fake refuse `session/new` as signed out.
fn antigravity_stream(h: &Harness, title: &str) -> (CloneFixture, StreamId) {
    let fixture = h.register_clone(&title.to_lowercase().replace(' ', "-"));
    let stream = h.create(title, Some(fixture.repository), None);
    let _saved = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    (fixture, stream)
}

fn answers(detail: &SessionDetail) -> Vec<String> {
    detail
        .items
        .iter()
        .filter_map(|entry| match &entry.item {
            SessionItem::AgentMessage { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn has_user_message(detail: &SessionDetail, expected: &str) -> bool {
    detail
        .items
        .iter()
        .any(|entry| matches!(&entry.item, SessionItem::UserMessage { text } if text == expected))
}

fn tool_statuses(detail: &SessionDetail) -> Vec<ItemStatus> {
    detail
        .items
        .iter()
        .filter_map(|entry| match &entry.item {
            SessionItem::ToolCall { status, .. } => Some(*status),
            _ => None,
        })
        .collect()
}

fn logged(h: &Harness, kind: &str) -> Vec<mergetray_core::actions::ActionRecord> {
    h.core
        .action_log(50)
        .unwrap()
        .into_iter()
        .filter(|record| record.kind == kind)
        .collect()
}

#[test]
fn antigravity_requires_trust_and_resumes_with_its_permissions_and_transcript() {
    let h = harness();
    let fixture = h.register_clone("antigravity");
    let stream = h.create("ACP session", Some(fixture.repository), None);
    let refusal = h
        .start_antigravity(stream, "ask", None)
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("trust"), "{refusal}");
    let _saved = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let models = h.core.list_models(SessionProvider::Antigravity).unwrap();
    let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["fake-gemini", "fake-gemini-pro"]);
    assert!(models[0].is_default);
    assert_eq!(models[0].efforts, ["low", "high"]);

    let session = h.start_antigravity(stream, "ask", None).unwrap();
    let approval = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Accept);
    // The card shows the command that will run, not the tool call's title.
    assert_eq!(approval.kind, ApprovalKind::Command);
    assert_eq!(approval.request.command.as_deref(), Some("ls -la"));
    h.wait_for_antigravity_state(session.id, SessionState::Idle);

    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    h.wait_for_antigravity_state(session.id, SessionState::Interrupted);
    let _sent = h.follow_up(session.id, "again").unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 3);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert_eq!(
        detail.summary.session.provider_thread_id,
        session.provider_thread_id
    );
    assert_eq!(answers(&detail), ["Approved", "Resumed"]);

    // The untrusted attempt is logged as failed, the trusted one as started.
    let mut starts: Vec<_> = logged(&h, "start_session")
        .into_iter()
        .map(|record| (record.status, record.arguments["provider"].clone()))
        .collect();
    starts.sort_by_key(|(status, _)| *status == ActionStatus::Succeeded);
    assert_eq!(
        starts,
        [
            (ActionStatus::Failed, "antigravity".into()),
            (ActionStatus::Succeeded, "antigravity".into()),
        ]
    );
    for kind in ["resolve_approval", "interrupt_session"] {
        let [record] = logged(&h, kind).try_into().unwrap();
        assert_eq!(record.status, ActionStatus::Succeeded, "{kind}");
    }
    let follow_ups = logged(&h, "send_follow_up");
    assert_eq!(follow_ups.len(), 2);
    assert!(
        follow_ups
            .iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );

    // Revoking repository trust refuses further follow-ups on the session too.
    let _untrusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: false,
        })
        .unwrap();
    let follow_up_refusal = h.follow_up(session.id, "again").unwrap_err().to_string();
    assert!(follow_up_refusal.contains("trust"), "{follow_up_refusal}");
}

#[test]
fn antigravity_failures_and_crashes_are_reported_and_the_next_turn_recovers() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Fragile");
    let session = h.start_antigravity(stream, "fail", None).unwrap();
    let failed = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(failed.summary.session.state, SessionState::Failed);
    assert_eq!(
        failed.summary.session.state_detail.as_deref(),
        Some("Model overloaded")
    );
    assert_eq!(failed.turns[0].status, TurnStatus::Failed);
    assert_eq!(failed.turns[0].error.as_deref(), Some("Model overloaded"));

    // `agy` exits mid-turn: the turn fails and the running tool call with it.
    let _sent = h.follow_up(session.id, "crash").unwrap();
    let crashed = h.wait_for_antigravity_turns(session.id, 2);
    assert_eq!(crashed.summary.session.state, SessionState::Failed);
    let detail = crashed.summary.session.state_detail.clone().unwrap();
    assert!(detail.starts_with("Antigravity stopped"), "{detail}");
    assert!(detail.contains("fake agy crashed"), "{detail}");
    assert_eq!(tool_statuses(&crashed), [ItemStatus::Failed]);
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| event.payload.kind() == "session_failed")
    );

    // A new process resumes the conversation.
    let _sent = h.follow_up(session.id, "again").unwrap();
    let recovered = h.wait_for_antigravity_turns(session.id, 3);
    assert_eq!(recovered.summary.session.state, SessionState::Idle);
    assert_eq!(answers(&recovered), ["Resumed"]);
}

#[test]
fn antigravity_sends_the_brief_once_and_keeps_the_runtimes_model_settings() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Settings");
    let session = h.start_antigravity(stream, "echo", None).unwrap();
    let first = h.wait_for_antigravity_turns(session.id, 1);
    let [opening] = answers(&first).try_into().unwrap();
    assert!(opening.ends_with("\n\necho"), "{opening}");
    assert_ne!(opening, "echo", "the brief leads the first prompt");

    let _sent = h.follow_up(session.id, "echo").unwrap();
    let second = h.wait_for_antigravity_turns(session.id, 2);
    assert_eq!(
        answers(&second)[1],
        "echo",
        "only the first prompt has the brief"
    );

    // A model or effort change restarts `agy` on the same conversation.
    let _sent = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: session.id,
            text: "whoami".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: Some("fake-gemini-pro".to_owned()),
            effort: Some("high".to_owned()),
        })
        .unwrap();
    let changed = h.wait_for_antigravity_turns(session.id, 3);
    assert_eq!(
        answers(&changed)[2],
        "resumed=true model=fake-gemini-pro effort=high mode=auto skip_permissions=false mcp=mergetray"
    );
    assert_eq!(
        changed.summary.session.provider_thread_id,
        session.provider_thread_id
    );
    assert_eq!(
        changed.summary.session.model.as_deref(),
        Some("fake-gemini-pro")
    );
    assert_eq!(
        changed.summary.session.reasoning_effort.as_deref(),
        Some("high")
    );

    // Antigravity changes its own settings mid-session; MergeTray follows.
    let _sent = h.follow_up(session.id, "config").unwrap();
    let reported = h.wait_for_antigravity_turns(session.id, 4);
    assert_eq!(
        reported.summary.session.model.as_deref(),
        Some("fake-gemini")
    );
    assert_eq!(
        reported.summary.session.reasoning_effort.as_deref(),
        Some("low")
    );

    // Each completed turn records ACP token usage against the model that ran it.
    let metrics = metrics::metrics(&h, 7, None);
    assert_eq!(metrics.current.turns_finished, 4);
    let tokens = metrics.current.tokens;
    assert_eq!(
        (
            tokens.input,
            tokens.cached_input,
            tokens.output,
            tokens.reasoning,
        ),
        (4000, 2400, 160, 60)
    );
    assert_eq!(metrics.models.len(), 2, "{:?}", metrics.models);
    assert_eq!(metrics.models[0].provider, SessionProvider::Antigravity);
    assert_eq!(metrics.models[0].model, "fake-gemini");
    assert_eq!(
        (
            metrics.models[0].tokens.input,
            metrics.models[0].tokens.cached_input,
            metrics.models[0].tokens.output,
            metrics.models[0].tokens.reasoning,
        ),
        (3000, 1800, 120, 45)
    );
    assert_eq!(metrics.models[1].provider, SessionProvider::Antigravity);
    assert_eq!(metrics.models[1].model, "fake-gemini-pro");
    assert_eq!(
        (
            metrics.models[1].tokens.input,
            metrics.models[1].tokens.cached_input,
            metrics.models[1].tokens.output,
            metrics.models[1].tokens.reasoning,
        ),
        (1000, 600, 40, 15)
    );
}

#[test]
fn antigravity_modes_are_requested_only_when_chosen_and_offered() {
    let h = harness();
    // Unset approval defaults to Auto mode; explicit Default leaves the runtime's mode alone.
    let (_fixture, stream) = antigravity_stream(&h, "Unset mode");
    let session = h.start_antigravity(stream, "whoami", None).unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(
        answers(&detail),
        [
            "resumed=false model=fake-gemini effort=low mode=auto skip_permissions=false mcp=mergetray"
        ]
    );

    let (_fixture, stream) = antigravity_stream(&h, "Default mode");
    let session = h
        .start_antigravity(stream, "whoami", Some(ApprovalLevel::AntigravityDefault))
        .unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(
        answers(&detail),
        [
            "resumed=false model=fake-gemini effort=low mode=default skip_permissions=false mcp=mergetray"
        ]
    );

    for (level, mode) in [
        ("antigravity_accept_edits", "accept-edits"),
        ("antigravity_auto", "auto"),
    ] {
        let (_fixture, stream) = antigravity_stream(&h, mode);
        let level = serde_json::from_value(serde_json::json!(level)).unwrap();
        let session = h.start_antigravity(stream, "whoami", Some(level)).unwrap();
        let detail = h.wait_for_antigravity_turns(session.id, 1);
        assert_eq!(
            answers(&detail),
            [format!(
                "resumed=false model=fake-gemini effort=low mode={mode} skip_permissions=false mcp=mergetray"
            )]
        );
    }

    // Full access launches `agy acp` with `--dangerously-skip-permissions` and
    // switching away on follow-up restarts without it.
    let (_fixture, stream) = antigravity_stream(&h, "Full access");
    let session = h
        .start_antigravity(stream, "whoami", Some(ApprovalLevel::AntigravityFullAccess))
        .unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(
        answers(&detail),
        [
            "resumed=false model=fake-gemini effort=low mode=default skip_permissions=true mcp=mergetray"
        ]
    );
    let _sent = h
        .dispatch(Action::SendFollowUp {
            approval_level: Some(ApprovalLevel::AntigravityDefault),
            session_id: session.id,
            text: "whoami".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap();
    let switched = h.wait_for_antigravity_turns(session.id, 2);
    assert_eq!(
        answers(&switched)[1],
        "resumed=true model=fake-gemini effort=low mode=default skip_permissions=false mcp=mergetray"
    );

    // The fake doesn't offer plan mode, so the session says so.
    let (_fixture, stream) = antigravity_stream(&h, "Plan");
    let error = h
        .start_antigravity(stream, "whoami", Some(ApprovalLevel::AntigravityPlan))
        .unwrap_err()
        .to_string();
    assert!(error.contains("plan mode"), "{error}");
}

#[test]
fn antigravity_queues_follow_ups_while_active_and_runs_them_in_order() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Queued ACP");
    let session = h.start_antigravity(stream, "ask", None).unwrap();
    h.wait_for_antigravity_state(session.id, SessionState::WaitingForApproval);

    // Antigravity does not support mid-turn steering; it directs people to queue.
    let steer_error = h
        .dispatch(Action::SteerSession {
            session_id: session.id,
            text: "Steer me".to_owned(),
            spoken: false,
            files: Vec::new(),
        })
        .unwrap_err()
        .to_string();
    assert!(
        steer_error.to_lowercase().contains("queue"),
        "{steer_error}"
    );
    assert!(!has_user_message(&h.antigravity(session.id), "Steer me"));

    let _first = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "first queued\necho".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _second = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "cancelled queued\necho".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let detail = h.antigravity(session.id);
    assert_eq!(detail.queued_messages.len(), 2);
    assert_eq!(detail.queued_messages[0].text, "first queued\necho");
    assert_eq!(detail.queued_messages[1].text, "cancelled queued\necho");

    // Removing one queued message leaves the rest in order.
    let cancelled_id = detail.queued_messages[1].id.clone();
    let _cancelled = h
        .dispatch(Action::CancelQueuedMessage {
            session_id: session.id,
            message_id: cancelled_id.clone(),
        })
        .unwrap();
    assert!(
        h.dispatch(Action::CancelQueuedMessage {
            session_id: session.id,
            message_id: cancelled_id,
        })
        .is_err(),
        "cancelling the same queued message twice must fail"
    );
    let _third = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "second queued\necho".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    assert_eq!(
        h.antigravity(session.id)
            .queued_messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>(),
        vec!["first queued\necho", "second queued\necho"]
    );

    // Finishing the active turn drains the queued messages one turn at a time.
    let _approval = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Accept);
    h.wait_for_antigravity_state(session.id, SessionState::Idle);
    let _pass = h.core.run_workflows();
    let after_second = h.wait_for_antigravity_turns(session.id, 2);
    assert_eq!(after_second.queued_messages.len(), 1);
    assert_eq!(after_second.queued_messages[0].text, "second queued\necho");

    let _pass = h.core.run_workflows();
    let after_third = h.wait_for_antigravity_turns(session.id, 3);
    assert!(after_third.queued_messages.is_empty());
    assert_eq!(
        answers(&after_third),
        vec!["Approved", "first queued\necho", "second queued\necho"]
    );

    // Queueing on an idle session is rejected and logged as failed.
    assert!(
        h.dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "too late".to_owned(),
            files: Vec::new(),
        })
        .is_err()
    );
    assert!(
        logged(&h, "queue_session_message")
            .iter()
            .any(|record| record.status == ActionStatus::Failed)
    );
    assert_eq!(
        logged(&h, "send_queued_message")
            .iter()
            .filter(|record| record.status == ActionStatus::Succeeded)
            .count(),
        2
    );
}

#[test]
fn idle_antigravity_process_is_reaped_after_timeout_and_resumes_on_follow_up() {
    use mergetray_core::sessions::HEADLESS_IDLE_TIMEOUT_MILLIS;

    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Idle Antigravity");
    let session = h.start_antigravity(stream, "pid", None).unwrap();
    let first = h.wait_for_antigravity_turns(session.id, 1);
    let pid1 = answers(&first)[0].clone();

    // Before the idle timeout, follow-ups stay on the same process.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS - 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let _sent = h.follow_up(session.id, "pid").unwrap();
    let second = h.wait_for_antigravity_turns(session.id, 2);
    assert_eq!(answers(&second)[1], pid1);

    // After the timeout, the process is reaped without changing session state.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    assert_eq!(h.core.reap_idle_headless_processes(), 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let after_reap = h.antigravity(session.id);
    assert_eq!(after_reap.summary.session.state, SessionState::Idle);
    assert!(after_reap.summary.session.ended_at.is_none());

    // The next follow-up resumes the ACP conversation in a new process.
    let _sent = h.follow_up(session.id, "whoami").unwrap();
    let third = h.wait_for_antigravity_turns(session.id, 3);
    assert!(
        answers(&third)[2].starts_with("resumed=true "),
        "{:?}",
        answers(&third)
    );
    let _sent = h.follow_up(session.id, "pid").unwrap();
    let fourth = h.wait_for_antigravity_turns(session.id, 4);
    assert_ne!(answers(&fourth)[3], pid1);
    assert_eq!(
        fourth.summary.session.provider_thread_id,
        first.summary.session.provider_thread_id
    );
    assert!(fourth.summary.session.ended_at.is_none());
    let kinds: Vec<&str> = h
        .detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind())
        .collect();
    assert!(!kinds.contains(&"session_failed"), "{kinds:?}");
    assert!(!kinds.contains(&"session_reopened"), "{kinds:?}");
}

#[test]
fn antigravity_ignores_mismatched_jsonrpc_response_ids_during_startup_and_prompts() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Spurious startup id");
    let session = h.start_antigravity(stream, "spurious-id", None).unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert_eq!(answers(&detail), ["Matched"]);
}

#[test]
fn antigravity_rpc_and_process_errors_map_to_tool_api_error_kind() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Needs sign in");
    let error = h.start_antigravity(stream, "echo", None).unwrap_err();
    assert!(
        matches!(error, CoreError::Antigravity(_)),
        "expected CoreError::Antigravity, got {error:?}"
    );
    let api = ApiError::from(error);
    assert_eq!(api.kind, ApiErrorKind::Tool);
    assert!(
        api.message.contains("agy acp --login"),
        "preserves sign-in guidance: {}",
        api.message
    );

    // Validation errors (unsupported mode / untrusted repo) remain Invalid.
    let (_fixture, plan_stream) = antigravity_stream(&h, "Plan invalid");
    let mode_error = h
        .start_antigravity(plan_stream, "whoami", Some(ApprovalLevel::AntigravityPlan))
        .unwrap_err();
    assert!(
        matches!(mode_error, CoreError::Invalid(_)),
        "expected CoreError::Invalid, got {mode_error:?}"
    );
    assert_eq!(ApiError::from(mode_error).kind, ApiErrorKind::Invalid);
}

#[test]
fn antigravity_full_access_auto_approves_acp_permission_requests() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Full access auto approve");
    let session = h
        .start_antigravity(
            stream,
            "ask-mcp mcp_mergetray_list_streams",
            Some(ApprovalLevel::AntigravityFullAccess),
        )
        .unwrap();
    let detail = h.wait_for_antigravity_turns(session.id, 1);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert!(
        detail.approvals.is_empty(),
        "Full access should auto-approve ACP permission prompts without creating approval cards: {:?}",
        detail.approvals
    );
    assert!(
        answers(&detail)
            .iter()
            .any(|text| text.contains("Approved")),
        "expected approved completion, got {:?}",
        answers(&detail)
    );
}

#[test]
fn antigravity_emulates_approve_for_session_for_commands_and_tools() {
    let h = harness();
    let (_fixture, stream) = antigravity_stream(&h, "Session approval");

    // Approve once does NOT suppress the next matching request.
    let session = h
        .start_antigravity(stream, "ask-cmd git status", None)
        .unwrap();
    let first = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Accept);
    assert_eq!(first.request.command.as_deref(), Some("git status"));
    let _first_turn = h.wait_for_antigravity_turns(session.id, 1);

    let _sent = h.follow_up(session.id, "ask-cmd git status").unwrap();
    let second =
        h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::AcceptForSession);
    assert_eq!(second.request.command.as_deref(), Some("git status"));
    let _second_turn = h.wait_for_antigravity_turns(session.id, 2);

    // Matching command prefix is now auto-approved without prompting.
    let _sent = h.follow_up(session.id, "ask-cmd git status -s").unwrap();
    let third = h.wait_for_antigravity_turns(session.id, 3);
    assert_eq!(third.summary.session.state, SessionState::Idle);
    assert_eq!(third.approvals.len(), 2);
    assert_eq!(answers(&third)[2], "Approved");

    // Different subcommand and chained shell command STILL prompt.
    let _sent = h.follow_up(session.id, "ask-cmd git push --force").unwrap();
    let push = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Decline);
    assert_eq!(push.request.command.as_deref(), Some("git push --force"));
    let _fourth_turn = h.wait_for_antigravity_turns(session.id, 4);

    let _sent = h
        .follow_up(session.id, "ask-cmd git status && rm -rf /")
        .unwrap();
    let chained = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Decline);
    assert_eq!(
        chained.request.command.as_deref(),
        Some("git status && rm -rf /")
    );
    let _fifth_turn = h.wait_for_antigravity_turns(session.id, 5);

    // Non-command tools match by tool name and do not approve other tools.
    let _sent = h
        .follow_up(session.id, "ask-mcp mcp_mergetray_read_context")
        .unwrap();
    let _mcp_read =
        h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::AcceptForSession);
    let _sixth_turn = h.wait_for_antigravity_turns(session.id, 6);

    let _sent = h
        .follow_up(session.id, "ask-mcp mcp_mergetray_read_context")
        .unwrap();
    let seventh = h.wait_for_antigravity_turns(session.id, 7);
    assert_eq!(seventh.approvals.len(), 5);
    assert_eq!(answers(&seventh)[6], "Approved");

    let _sent = h
        .follow_up(session.id, "ask-mcp mcp_mergetray_edit_context")
        .unwrap();
    let _mcp_edit = h.resolve_pending_antigravity_approval(session.id, ApprovalDecision::Decline);
    let _eighth_turn = h.wait_for_antigravity_turns(session.id, 8);

    // Session approvals survive an `agy` process restart on resume.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let _sent = h.follow_up(session.id, "ask-cmd git status -s").unwrap();
    let resumed = h.wait_for_antigravity_turns(session.id, 9);
    assert_eq!(resumed.summary.session.state, SessionState::Idle);
    assert_eq!(resumed.approvals.len(), 6);
    assert_eq!(answers(&resumed)[8], "Approved");

    // A separate session does not inherit the first session's approvals.
    let other = h
        .start_antigravity(stream, "ask-cmd git status -s", None)
        .unwrap();
    let _other_prompt = h.resolve_pending_antigravity_approval(other.id, ApprovalDecision::Decline);
    let _other_turn = h.wait_for_antigravity_turns(other.id, 1);
}
