//! Pi sessions inside MergeTray: a supervised `pi --mode rpc` process, against
//! the fake `pi`, which also plays MergeTray's Pi extension (approvals).

use mergetray_core::ids::SessionId;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    Approval, ApprovalDecision, ApprovalKind, ApprovalStatus, ExecutionPolicy, Session,
    SessionItem, SessionProvider, SessionState, TurnStatus, policy::SessionCommands,
};
use serde_json::Value;

use super::*;

impl Harness {
    pub(super) fn start_pi(&self, stream_id: StreamId, prompt: &str) -> Result<Session, CoreError> {
        match self.dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::Ordinary,
            provider: SessionProvider::Pi,
            stream_id,
            prompt: prompt.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })? {
            ActionOutcome::SessionStarted { session, .. } => Ok(*session),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn pi_session(&self, session_id: SessionId) -> SessionDetail {
        self.core.session_detail(session_id).unwrap()
    }

    /// Waits until the session has finished `turns` turns and is no longer working.
    pub(super) fn wait_for_pi_turns(&self, session_id: SessionId, turns: usize) -> SessionDetail {
        wait_until(&format!("{turns} finished Pi turns"), || {
            let detail = self.pi_session(session_id);
            !detail.summary.session.state.is_active()
                && detail.turns.len() == turns
                && detail
                    .turns
                    .iter()
                    .all(|turn| turn.status != TurnStatus::InProgress)
        });
        self.pi_session(session_id)
    }

    fn wait_for_pi_state(&self, session_id: SessionId, state: SessionState) -> SessionDetail {
        wait_until(&format!("Pi to be {state}"), || {
            self.pi_session(session_id).summary.session.state == state
        });
        self.pi_session(session_id)
    }

    /// The request the session is waiting on.
    fn pending_pi_approval(&self, session_id: SessionId) -> Approval {
        self.wait_for_pi_state(session_id, SessionState::WaitingForApproval)
            .approvals
            .into_iter()
            .find(|approval| approval.status == ApprovalStatus::Pending)
            .unwrap()
    }

    fn decide(&self, approval: &Approval, decision: ApprovalDecision) {
        let _resolved = self
            .dispatch(Action::ResolveApproval {
                approval_id: approval.id,
                decision,
            })
            .unwrap();
    }
}

fn fake_pi_dir() -> PathBuf {
    fake_state_dir("mergetray-fake-pi")
}

/// What the fake was launched with, one record per process: its arguments
/// and the MCP server MergeTray handed its extension.
pub(super) fn pi_launches(session: &Session) -> Vec<Value> {
    std::fs::read_to_string(
        fake_pi_dir().join(format!("{}.launches.jsonl", session.provider_thread_id)),
    )
    .unwrap_or_default()
    .lines()
    .map(|line| serde_json::from_str(line).unwrap())
    .collect()
}

pub(super) fn args_of(launch: &Value) -> Vec<String> {
    serde_json::from_value(launch["args"].clone()).unwrap()
}

/// The value after `flag` in a launch's arguments.
pub(super) fn flag(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn pi_transcript(detail: &SessionDetail) -> Vec<String> {
    detail
        .items
        .iter()
        .filter_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(format!("user: {text}")),
            SessionItem::AgentMessage { text, final_answer } => Some(format!(
                "{}: {text}",
                if *final_answer { "answer" } else { "agent" }
            )),
            SessionItem::Command {
                command, status, ..
            } => Some(format!("command ({status}): {command}")),
            SessionItem::FileChange { changes, status } => Some(format!(
                "edit ({status}): {}",
                changes
                    .iter()
                    .map(|change| format!("{} {}", change.kind, change.path))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            SessionItem::Reasoning { summary } => Some(format!("thinking: {summary}")),
            SessionItem::ToolCall {
                name,
                status,
                detail,
            } => Some(format!(
                "tool ({status}): {name} {}",
                detail.clone().unwrap_or_default()
            )),
            _ => None,
        })
        .collect()
}

fn pi_stream(h: &Harness, title: &str) -> (CloneFixture, StreamId) {
    let fixture = h.register_clone("widgets");
    let stream = h.create(title, Some(fixture.repository), None);
    (fixture, stream)
}

/// One process: RPC mode, the session's id and brief, and MergeTray's
/// extension with MergeTray's MCP server.
fn assert_launched_in_rpc_mode_with_the_extension(session: &Session) {
    let [launch] = pi_launches(session).try_into().unwrap();
    let args = args_of(&launch);
    assert_eq!(flag(&args, "--mode").as_deref(), Some("rpc"));
    assert_eq!(
        flag(&args, "--session-id").as_ref(),
        Some(&session.provider_thread_id)
    );
    assert!(!args.contains(&session.brief));
    let brief_file = flag(&args, "--append-system-prompt").unwrap();
    assert_eq!(std::fs::read_to_string(brief_file).unwrap(), session.brief);
    assert!(
        args.contains(&"--no-approve".to_owned()),
        "headless launches explicitly decline project trust"
    );
    let extension = flag(&args, "-e").unwrap();
    assert!(
        std::fs::read_to_string(&extension)
            .unwrap()
            .contains("mergetray:approval"),
        "MergeTray's extension is loaded from {extension}"
    );
    // MergeTray's tools reach Pi through the extension.
    assert_eq!(launch.get("inlineMcp"), Some(&Value::Bool(false)));
    let env = launch.pointer("/mcp/env").unwrap();
    assert!(env.get("MERGETRAY_CONTROL_TOKEN").is_none());
    assert!(!external_actions::read_token(env).is_empty());
}

#[test]
fn pi_runs_inside_mergetray_and_commands_run_without_a_question() {
    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Pi");
    let session = h.start_pi(stream, "run echo hello").unwrap();
    assert_eq!(session.provider, SessionProvider::Pi);
    assert_eq!(session.title, "run echo hello");

    // Commands run without a question, like Claude Code's auto mode.
    let detail = h.wait_for_pi_turns(session.id, 1);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert!(detail.approvals.is_empty(), "{:?}", detail.approvals);
    assert!(detail.terminal.is_none(), "no terminal runs it");
    assert_eq!(
        pi_transcript(&detail),
        [
            "user: run echo hello",
            "command (completed): echo hello",
            "answer: Ran echo hello"
        ]
    );
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    let Some(SessionItem::Command {
        output,
        cwd,
        exit_code,
        ..
    }) = detail
        .items
        .iter()
        .map(|record| &record.item)
        .find(|item| matches!(item, SessionItem::Command { .. }))
    else {
        panic!("expected a command");
    };
    assert_eq!(output, "hello\n");
    assert_eq!(cwd, &worktree);
    assert_eq!(*exit_code, Some(0));
    assert_eq!(detail.turns.first().unwrap().status, TurnStatus::Completed);
    // Pi reports the model and thinking level it runs with.
    assert_eq!(
        detail.summary.session.model.as_deref(),
        Some("fake/pi-model-1")
    );
    assert_eq!(
        detail.summary.session.reasoning_effort.as_deref(),
        Some("medium")
    );

    assert_launched_in_rpc_mode_with_the_extension(&session);

    let log = h.core.action_log(20).unwrap();
    let started = log
        .iter()
        .find(|record| record.kind == "start_session")
        .unwrap();
    assert_eq!(started.status, ActionStatus::Succeeded);
    assert_eq!(started.arguments["provider"], "pi");
    let kinds: Vec<&str> = h
        .detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind())
        .collect();
    for kind in [
        "session_started",
        "session_turn_started",
        "session_turn_finished",
    ] {
        assert!(kinds.contains(&kind), "{kind} in {kinds:?}");
    }
    assert!(!kinds.contains(&"approval_requested"), "{kinds:?}");
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Continue planning or build it"
    );
}

/// Semi-automatic Pi sessions do not block `gh pr create` or other commands.
#[test]
fn semi_automatic_pi_sessions_allow_pull_request_commands() {
    let h = harness();
    let (fixture, _manual) = pi_stream(&h, "Manual");
    let semi = h.create("Semi-automatic", Some(fixture.repository), None);
    h.attach_semi_automatic(semi);

    let session = h.start_pi(semi, "run gh pr create --fill").unwrap();
    let done = h.wait_for_pi_turns(session.id, 1);
    assert!(
        !pi_transcript(&done).contains(&"command (declined): gh pr create --fill".to_owned()),
        "{:?}",
        pi_transcript(&done)
    );
    assert!(done.approvals.is_empty());
    let _sent = h.follow_up(session.id, "run echo hello").unwrap();
    let done = h.wait_for_pi_turns(session.id, 2);
    assert!(
        pi_transcript(&done).contains(&"command (completed): echo hello".to_owned()),
        "{:?}",
        pi_transcript(&done)
    );
}

#[test]
fn declined_and_blocked_pi_calls_never_run() {
    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Declines");
    // Writing outside the worktree asks for permission, naming the tool.
    let outside = tempfile::tempdir().unwrap();
    let declined = outside.path().join("declined.txt");
    let session = h
        .start_pi(stream, &format!("outside {}", declined.display()))
        .unwrap();
    let approval = h.pending_pi_approval(session.id);
    assert_eq!(approval.kind, ApprovalKind::Permissions);
    let permissions = approval.request.permissions.clone().unwrap();
    assert_eq!(permissions["tool"], "write");
    assert_eq!(
        permissions["input"]["path"],
        declined.display().to_string().as_str()
    );
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Approve Pi's request"
    );
    let unsupported = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::AcceptForSession,
        })
        .unwrap_err();
    assert!(
        unsupported.to_string().contains("one request at a time"),
        "{unsupported}"
    );
    h.decide(&approval, ApprovalDecision::Decline);
    let done = h.wait_for_pi_turns(session.id, 1);
    assert!(!declined.exists());
    assert_eq!(
        pi_transcript(&done),
        [
            format!("user: outside {}", declined.display()),
            format!("edit (declined): update {}", declined.display()),
            "answer: I couldn't write it".to_owned()
        ]
    );
    assert_eq!(
        done.approvals.first().unwrap().status,
        ApprovalStatus::Declined
    );
    let duplicate = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap_err();
    assert!(duplicate.to_string().contains("already answered"));
    let log = h.core.action_log(20).unwrap();
    assert!(
        log.iter()
            .any(|r| r.kind == "resolve_approval" && r.status == ActionStatus::Succeeded)
    );

    // An approved write outside the worktree goes ahead.
    let target = outside.path().join("outside.txt");
    let _sent = h
        .follow_up(session.id, &format!("outside {}", target.display()))
        .unwrap();
    let approval = h.pending_pi_approval(session.id);
    assert_eq!(approval.kind, ApprovalKind::Permissions);
    assert!(!target.exists());
    h.decide(&approval, ApprovalDecision::Accept);
    let done = h.wait_for_pi_turns(session.id, 2);
    assert!(target.exists());
    assert!(
        pi_transcript(&done).contains(&format!("edit (completed): update {}", target.display())),
        "{:?}",
        pi_transcript(&done)
    );

    // A call another extension blocks is shown as declined, without a question.
    let _sent = h.follow_up(session.id, "deny git push").unwrap();
    let done = h.wait_for_pi_turns(session.id, 3);
    assert!(
        pi_transcript(&done).contains(&"command (declined): git push".to_owned()),
        "{:?}",
        pi_transcript(&done)
    );
    assert_eq!(done.approvals.len(), 2);
    let events = h.detail(stream).events;
    for kind in ["approval_requested", "approval_resolved"] {
        assert_eq!(
            events.iter().filter(|e| e.payload.kind() == kind).count(),
            2,
            "{kind}"
        );
    }
}

#[test]
fn pi_follow_ups_reuse_the_process_and_resume_the_same_session() {
    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Conversation");
    let session = h.start_pi(stream, "reply one").unwrap();
    let _first = h.wait_for_pi_turns(session.id, 1);
    let _sent = h.follow_up(session.id, "create notes.txt").unwrap();
    let _second = h.wait_for_pi_turns(session.id, 2);
    assert_eq!(pi_launches(&session).len(), 1, "the same process took it");

    // Ending a session stops its process; a follow-up resumes the same Pi session.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let _sent = h.follow_up(session.id, "reply three").unwrap();
    let third = h.wait_for_pi_turns(session.id, 3);
    assert!(third.summary.session.ended_at.is_none());
    assert_eq!(third.summary.session.state, SessionState::Idle);
    let launched = pi_launches(&session);
    assert_eq!(launched.len(), 2);
    let resume = args_of(launched.last().unwrap());
    assert_eq!(
        flag(&resume, "--session-id").as_ref(),
        Some(&session.provider_thread_id)
    );
    assert_eq!(
        flag(&resume, "--model").as_deref(),
        Some("fake/pi-model-1"),
        "keeps the model"
    );
    assert_eq!(flag(&resume, "--thinking").as_deref(), Some("medium"));
    // Pi builds its system prompt per process, so the brief comes along again.
    assert_eq!(
        std::fs::read_to_string(flag(&resume, "--append-system-prompt").unwrap()).unwrap(),
        session.brief
    );
    assert_eq!(
        pi_transcript(&third),
        [
            "user: reply one",
            "answer: one",
            "user: create notes.txt",
            "edit (completed): update notes.txt",
            "answer: Wrote notes.txt",
            "user: reply three",
            "answer: three",
        ]
    );

    // Each assistant message counts, for the model that wrote it.
    let metrics = metrics::metrics(&h, 7, None);
    assert_eq!(metrics.current.turns_finished, 3);
    let tokens = metrics.current.tokens;
    assert_eq!(
        (tokens.input, tokens.cached_input, tokens.output),
        (4000, 2400, 160)
    );
    let [model] = metrics.models.as_slice() else {
        panic!("one model: {:?}", metrics.models);
    };
    assert_eq!(model.provider, SessionProvider::Pi);
    assert_eq!(model.model, "fake/pi-model-1");
}

#[test]
fn pi_sign_in_failures_say_how_to_sign_in_outside_mergetray() {
    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Signed out");

    // Pi's own advice is to run /login, which only works in its terminal app.
    let error = h.start_pi(stream, "signed_out").unwrap_err().to_string();
    assert!(error.starts_with("Pi isn't signed in"), "{error}");
    assert!(error.contains("run `pi` in a terminal"), "{error}");
    assert!(error.contains("No API key found"), "{error}");
    // Pi keeps the missing model it started with, so this session can't recover.
    assert!(error.contains("start a new session"), "{error}");

    // The session keeps the same guidance after the action's error is gone.
    let session = h.start_pi(stream, "reply hi").unwrap();
    let _idle = h.wait_for_pi_state(session.id, SessionState::Idle);
    let error = h.follow_up(session.id, "expired").unwrap_err().to_string();
    assert!(error.starts_with("Pi's sign-in was rejected"), "{error}");
    assert!(error.contains("send your message again"), "{error}");
    let failed = h.wait_for_pi_state(session.id, SessionState::Failed);
    assert_eq!(
        failed.summary.session.state_detail.as_deref(),
        Some(error.as_str())
    );
}

#[test]
fn pi_failures_and_crashes_are_reported_and_the_next_turn_recovers() {
    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Fragile");
    let session = h.start_pi(stream, "fail").unwrap();
    let failed = h.wait_for_pi_turns(session.id, 1);
    assert_eq!(failed.summary.session.state, SessionState::Failed);
    assert_eq!(
        failed.summary.session.state_detail.as_deref(),
        Some("Provider error: 529 overloaded")
    );
    let turn = failed.turns.first().unwrap();
    assert_eq!(turn.status, TurnStatus::Failed);
    assert_eq!(
        turn.error.as_deref(),
        Some("Provider error: 529 overloaded")
    );

    // A retried provider error doesn't fail the turn.
    let _sent = h.follow_up(session.id, "retry").unwrap();
    let retried = h.wait_for_pi_turns(session.id, 2);
    assert_eq!(retried.summary.session.state, SessionState::Idle);
    assert!(pi_transcript(&retried).contains(&"answer: Recovered".to_owned()));

    // The process is still up; a crash mid-turn fails the turn with Pi's stderr.
    let _sent = h.follow_up(session.id, "crash").unwrap();
    let crashed = h.wait_for_pi_turns(session.id, 3);
    assert_eq!(crashed.summary.session.state, SessionState::Failed);
    assert_eq!(
        crashed.summary.session.state_detail.as_deref(),
        Some("Pi stopped: fake pi crashed")
    );
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| event.payload.kind() == "session_failed")
    );
    // The pending command is retained as failed, not left running.
    assert!(
        pi_transcript(&crashed).contains(&"command (failed): make".to_owned()),
        "{:?}",
        pi_transcript(&crashed)
    );

    let _sent = h.follow_up(session.id, "reply back").unwrap();
    let recovered = h.wait_for_pi_turns(session.id, 4);
    assert_eq!(recovered.summary.session.state, SessionState::Idle);
    assert_eq!(pi_launches(&session).len(), 2, "a new process resumed it");
}

#[test]
fn repository_agent_config_trust_is_human_only_and_applies_to_pi_launches() {
    let h = harness();
    let (fixture, stream) = pi_stream(&h, "Trusted project");
    let action = Action::SetRepositoryAgentConfigTrust {
        repository_id: fixture.repository,
        trusted: true,
    };
    let first = h.start_pi(stream, "reply before trust").unwrap();
    let _done = h.wait_for_pi_turns(first.id, 1);
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: first.id
                },
                action.clone()
            )
            .is_err()
    );

    let _saved = h.dispatch(action).unwrap();
    let records = h.core.action_log(2).unwrap();
    assert_eq!(records[0].kind, "set_repository_agent_config_trust");
    assert!(records[0].outcome.is_some());
    assert!(records[1].error.is_some());
    let second = h.start_pi(stream, "reply after trust").unwrap();
    let _done = h.wait_for_pi_turns(second.id, 1);
    let args = args_of(pi_launches(&second).first().unwrap());
    assert!(args.iter().any(|arg| arg == "--approve"));
    assert!(!args.iter().any(|arg| arg == "--no-approve"));
}

#[test]
fn idle_pi_process_is_reaped_after_timeout_and_resumes_on_follow_up() {
    use mergetray_core::sessions::HEADLESS_IDLE_TIMEOUT_MILLIS;

    let h = harness();
    let (_fixture, stream) = pi_stream(&h, "Idle Pi");
    let session = h.start_pi(stream, "reply one").unwrap();
    let _first = h.wait_for_pi_turns(session.id, 1);

    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS - 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let _sent = h.follow_up(session.id, "reply two").unwrap();
    let _second = h.wait_for_pi_turns(session.id, 2);
    assert_eq!(pi_launches(&session).len(), 1);

    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    assert_eq!(h.core.reap_idle_headless_processes(), 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let after_reap = h.pi_session(session.id);
    assert_eq!(after_reap.summary.session.state, SessionState::Idle);
    assert!(after_reap.summary.session.ended_at.is_none());

    let _sent = h.follow_up(session.id, "reply three").unwrap();
    let third = h.wait_for_pi_turns(session.id, 3);
    assert_eq!(third.summary.session.state, SessionState::Idle);
    assert!(third.summary.session.ended_at.is_none());
    let launched = pi_launches(&session);
    assert_eq!(launched.len(), 2);
    assert_eq!(
        flag(&args_of(&launched[1]), "--session-id").as_deref(),
        Some(session.provider_thread_id.as_str())
    );
    assert_eq!(
        pi_transcript(&third),
        [
            "user: reply one",
            "answer: one",
            "user: reply two",
            "answer: two",
            "user: reply three",
            "answer: three",
        ]
    );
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
fn automatic_pi_sessions_run_commands_through_mergetrays_sandbox() {
    let start = |h: &Harness, stream| match h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Pi,
            stream_id: stream,
            prompt: "reply done".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("unexpected outcome {other:?}"),
    };
    let tools = |launch: &Value| {
        flag(&args_of(launch), "--tools")
            .unwrap()
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };

    let h = harness_with_tools(|tools| {
        tools.sandbox_exec = Some("/usr/bin/sandbox-exec".into());
    });
    let fixture = h.register_clone("pi-sandbox");
    let stream = h.create("Sandboxed Pi", Some(fixture.repository), None);
    let session = start(&h, stream);
    let detail = h.wait_for_pi_turns(session.id, 1);
    assert_eq!(detail.commands, SessionCommands::Available);
    let launch = &pi_launches(&session)[0];
    let offered = tools(launch);
    assert!(offered.contains(&"mergetray_run".to_owned()), "{offered:?}");
    assert!(!offered.contains(&"bash".to_owned()), "{offered:?}");
    let prefix: Vec<String> = serde_json::from_value(launch["sandbox"].clone()).unwrap();
    // A shell outside the sandbox reports the exit code; `sandbox-exec` runs
    // the rest.
    assert_eq!(prefix.first().map(String::as_str), Some("/bin/zsh"));
    assert!(
        prefix.iter().any(|arg| arg == "/usr/bin/sandbox-exec"),
        "{prefix:?}"
    );
    assert_eq!(prefix.last().map(String::as_str), Some("mergetray-sandbox"));
    let brief = flag(&args_of(launch), "--append-system-prompt").unwrap();
    assert!(
        std::fs::read_to_string(brief)
            .unwrap()
            .contains("MergeTray's sandbox")
    );

    let h = harness_with_tools(|tools| tools.sandbox_exec = None);
    let fixture = h.register_clone("pi-no-sandbox");
    let stream = h.create("Pi without a sandbox", Some(fixture.repository), None);
    let session = start(&h, stream);
    let detail = h.wait_for_pi_turns(session.id, 1);
    assert!(matches!(
        detail.commands,
        SessionCommands::Unavailable { .. }
    ));
    let launch = &pi_launches(&session)[0];
    assert!(!tools(launch).contains(&"mergetray_run".to_owned()));
    assert!(launch["sandbox"].is_null());
}
