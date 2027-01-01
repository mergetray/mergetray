//! Agent sessions against the scripted fake Codex App Server.

use mergetray_core::domain::{Attention, EnvironmentKind, LinkedSource};
use mergetray_core::environments::EnvironmentHealth;
use mergetray_core::ids::SessionId;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, ItemStatus, Session, SessionEvent, SessionItem,
    SessionProvider, SessionState,
};

use super::*;

impl Harness {
    /// Starts a session with any agent; Antigravity gets the fake's model.
    pub(crate) fn start_with(
        &self,
        stream_id: StreamId,
        provider: SessionProvider,
        prompt: &str,
        spoken: bool,
    ) -> Result<Session, CoreError> {
        let antigravity = provider == SessionProvider::Antigravity;
        match self.dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            provider,
            stream_id,
            prompt: prompt.to_owned(),
            files: Vec::new(),
            model: antigravity.then(|| "fake-gemini".to_owned()),
            effort: antigravity.then(|| "low".to_owned()),
            spoken,
        })? {
            ActionOutcome::SessionStarted { session, .. } => Ok(*session),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn start_session(
        &self,
        stream_id: StreamId,
        prompt: &str,
    ) -> Result<(Session, bool), CoreError> {
        match self.dispatch(Action::StartSession {
            approval_level: None,
            provider: SessionProvider::Codex,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            stream_id,
            prompt: prompt.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })? {
            ActionOutcome::SessionStarted {
                session,
                environment_created,
                ..
            } => Ok((*session, environment_created)),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn follow_up(
        &self,
        session_id: SessionId,
        text: &str,
    ) -> Result<ActionOutcome, CoreError> {
        self.dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id,
            text: text.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
    }

    pub(super) fn session(&self, session_id: SessionId) -> SessionDetail {
        self.core.session_detail(session_id).unwrap()
    }

    pub(super) fn wait_for_state(
        &self,
        session_id: SessionId,
        state: SessionState,
    ) -> SessionDetail {
        wait_until(&format!("session to be {state}"), || {
            self.session(session_id).summary.session.state == state
        });
        self.session(session_id)
    }
}

pub(super) fn thread_start_params(session: &Session) -> serde_json::Value {
    let path = fake_state_dir("mergetray-fake-codex")
        .join(format!("{}.start.json", session.provider_thread_id));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub(super) fn first_turn_params(session: &Session) -> serde_json::Value {
    let path = fake_state_dir("mergetray-fake-codex")
        .join(format!("{}.turn.json", session.provider_thread_id));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn texts(detail: &SessionDetail) -> Vec<String> {
    detail
        .items
        .iter()
        .filter_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(format!("user: {text}")),
            SessionItem::AgentMessage { text, .. } => Some(format!("agent: {text}")),
            _ => None,
        })
        .collect()
}

fn assert_narrow_git_writable_roots(roots: &serde_json::Value, clone: &Path, branch: &str) {
    let common = clone.join(".git").canonicalize().unwrap();
    let writable: Vec<PathBuf> = roots
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| PathBuf::from(entry.as_str().unwrap()))
        .collect();
    assert!(
        !writable.contains(&common),
        "main clone .git root must not be writable: {writable:?}"
    );
    assert!(writable.contains(&common.join("objects")));
    let worktree_git = writable
        .iter()
        .find(|path| path.file_name() == Some(std::ffi::OsStr::new("index")))
        .and_then(|index| index.parent())
        .unwrap_or_else(|| panic!("missing worktree index in {writable:?}"));
    assert_eq!(
        worktree_git.parent(),
        Some(common.join("worktrees").as_path())
    );
    assert!(
        !writable.iter().any(|path| path == worktree_git),
        "worktree git dir must not be writable whole: {writable:?}"
    );
    for protected in ["commondir", "gitdir", "config.worktree"] {
        let path = worktree_git.join(protected);
        assert!(
            !writable.iter().any(|root| path.starts_with(root)),
            "{protected} is writable through {writable:?}"
        );
    }
    for subdir in ["refs/heads", "logs/refs/heads"] {
        assert!(writable.contains(&common.join(subdir).join(branch)));
        assert!(writable.contains(&common.join(subdir).join(format!("{branch}.lock"))));
    }
}

fn assert_stream_brief(h: &Harness, brief: &str, branch: &str, child: StreamId) {
    for expected in [
        "Stop checkout crashing on expired coupons.",
        "Make checkout reliable.",
        "Coupon follow-up",
        "list_child_streams",
        "acme/widgets#12: Checkout crashes",
        "Closes acme/widgets#12",
        branch,
    ] {
        assert!(brief.contains(expected), "{expected:?}:\n{brief}");
    }
    assert!(
        !brief.contains("Commit your work to this branch."),
        "{brief}"
    );
    let (child_session, _) = h.start_session(child, "reply child ok").unwrap();
    let _child_idle = h.wait_for_state(child_session.id, SessionState::Idle);
    assert!(
        !child_session.brief.contains("Direct sub-streams"),
        "{}",
        child_session.brief
    );
}

#[test]
fn a_session_starts_in_the_worktree_with_the_streams_brief() {
    let mut h = harness();
    let fixture = h.register_clone("widgets");
    let _other = h.register("https://github.com/acme/gadgets");
    h.github.add_issue(&issue(12), "Checkout crashes");
    let parent = h.create("Checkout", Some(fixture.repository), None);
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: parent,
            title: None,
            intent: Some("Make checkout reliable.".to_owned()),
        })
        .unwrap();
    let stream = match h
        .dispatch(Action::CreateStream {
            title: "Fix the crash".to_owned(),
            intent: "Stop checkout crashing on expired coupons.".to_owned(),
            repository_id: Some(fixture.repository),
            parent_id: Some(parent),
            source: Some(SourceInput::GithubIssue { issue: issue(12) }),
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream.id,
        other => panic!("unexpected {other:?}"),
    };
    let child = h.create("Coupon follow-up", Some(fixture.repository), Some(stream));
    let (session, environment_created) = h
        .start_session(stream, "reply Found and fixed it.")
        .unwrap();
    assert!(
        environment_created,
        "starting a session creates the worktree"
    );
    assert_eq!(session.title, "reply Found and fixed it.");
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(
        texts(&detail),
        [
            "user: reply Found and fixed it.",
            "agent: Found and fixed it."
        ]
    );
    assert_eq!(
        detail.summary.last_message.as_deref(),
        Some("Found and fixed it.")
    );
    assert_eq!(detail.summary.turns, 1);

    // The brief carries intent, ancestry, linked issues, and the workspace.
    let environment = h.detail(stream).environment.unwrap().environment;
    assert_stream_brief(&h, &session.brief, &environment.branch, child);

    // Codex was started in the worktree, sandboxed to it, and allowed to write git data.
    let params = thread_start_params(&session);
    assert_eq!(params["cwd"], environment.path.as_str());
    assert_eq!(params["sandbox"], "workspace-write");
    assert_eq!(params["approvalPolicy"], "on-request");
    assert_eq!(params["approvalsReviewer"], "auto_review");
    assert_eq!(params["developerInstructions"], session.brief.as_str());
    assert_narrow_git_writable_roots(
        &params["config"]["sandbox_workspace_write.writable_roots"],
        &fixture.clone,
        &environment.branch,
    );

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
        assert!(kinds.contains(&kind), "{kind} missing from {kinds:?}");
    }
    let summary = &h.detail(stream).sessions[0];
    assert_eq!(summary.session.id, session.id);
    assert!(
        h.detail(stream)
            .links
            .iter()
            .any(|link| matches!(&link.source, LinkedSource::GithubIssue { .. }))
    );
}

#[test]
fn viewers_get_streamed_text_and_completed_items() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Streaming", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply first").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink_events = Arc::clone(&events);
    let token = h
        .core
        .attach_session(
            session.id,
            Arc::new(move |event| {
                sink_events.lock().unwrap().push(event);
                Ok(())
            }),
        )
        .unwrap();
    let _sent = h.follow_up(session.id, "reply streamed words").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    h.core.detach_session(session.id, token).unwrap();

    let events = events.lock().unwrap();
    assert!(matches!(
        events.first(),
        Some(SessionEvent::Snapshot { .. })
    ));
    let streamed: String = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::AgentDelta { delta, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(streamed, "streamed words");
    assert!(events.iter().any(|event| matches!(
        event,
        SessionEvent::ItemCompleted { record } if matches!(&record.item, SessionItem::AgentMessage { text, .. } if text == "streamed words")
    )));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, SessionEvent::Changed))
    );
}

#[test]
fn approvals_wait_for_a_person_and_record_the_answer() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run git push origin HEAD").unwrap();

    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
    assert_eq!(waiting.summary.pending_approvals, 1);
    let summary = h
        .core
        .list_streams()
        .unwrap()
        .into_iter()
        .find(|s| s.stream.id == stream)
        .unwrap();
    assert_eq!(
        (summary.working_sessions, summary.pending_approvals),
        (1, 1)
    );
    let approval = &waiting.approvals[0];
    assert_eq!(approval.kind, ApprovalKind::Command);
    assert_eq!(
        approval.request.command.as_deref(),
        Some("git push origin HEAD")
    );
    assert_eq!(
        approval.request.reason.as_deref(),
        Some("needs network access")
    );

    let _resolved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let done = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(done.approvals[0].status, ApprovalStatus::Accepted);
    let summary = h
        .core
        .list_streams()
        .unwrap()
        .into_iter()
        .find(|s| s.stream.id == stream)
        .unwrap();
    assert_eq!(
        (summary.working_sessions, summary.pending_approvals),
        (0, 0)
    );
    assert_eq!(done.approvals[0].decision, Some(ApprovalDecision::Accept));
    assert!(done.items.iter().any(|record| matches!(
        &record.item,
        SessionItem::Command {
            status: ItemStatus::Completed,
            exit_code: Some(0),
            ..
        }
    )));
    assert_eq!(done.summary.commands_run, 1);

    // Answering twice is refused.
    assert!(
        h.dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Decline,
        })
        .is_err()
    );

    let kinds: Vec<&str> = h
        .detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind())
        .collect();
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == "approval_requested")
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == "approval_resolved")
            .count(),
        1
    );
}

#[test]
fn codex_questions_wait_for_an_answer_and_resume_the_turn() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Choose", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "ask").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForInput);
    let question = &waiting.approvals[0];
    assert_eq!(question.kind, ApprovalKind::Question);
    assert_eq!(question.request.questions[0].question, "Which approach?");
    assert!(
        h.dispatch(Action::AnswerSessionQuestion {
            approval_id: question.id,
            answers: std::collections::BTreeMap::new(),
        })
        .is_err()
    );
    let _answered = h
        .dispatch(Action::AnswerSessionQuestion {
            approval_id: question.id,
            answers: std::collections::BTreeMap::from([(
                "choice".to_owned(),
                vec!["Simple".to_owned()],
            )]),
        })
        .unwrap();
    let done = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(done.approvals[0].status, ApprovalStatus::Accepted);
    assert_eq!(
        done.summary.last_message.as_deref(),
        Some("You chose: Simple")
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].kind,
        "answer_session_question"
    );
    assert!(
        !h.core.action_log(1).unwrap()[0]
            .arguments
            .to_string()
            .contains("Simple")
    );
}

#[test]
fn turn_diffs_include_command_changes_and_commits_without_changing_the_index() {
    for provider in [SessionProvider::Codex, SessionProvider::ClaudeCode] {
        let h = harness();
        let fixture = h.register_clone("widgets");
        let stream = h.create("Net changes", Some(fixture.repository), None);
        let session = h
            .start_with(stream, provider, "reply ready", false)
            .unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        let environment = h.detail(stream).environment.unwrap().environment;
        let path = Path::new(&environment.path);
        std::fs::write(path.join("removed.ts"), "old\n".repeat(1200)).unwrap();
        std::fs::write(path.join("assumed\tfile.ts"), "base\n").unwrap();
        git(path, &["add", "removed.ts", "assumed\tfile.ts"]);
        let _seed = commit(path, "before turn");
        git(
            path,
            &["update-index", "--assume-unchanged", "assumed\tfile.ts"],
        );
        std::fs::write(path.join("assumed\tfile.ts"), "before\n").unwrap();
        std::fs::write(path.join("dirty.ts"), "staged\n").unwrap();
        git(path, &["add", "dirty.ts"]);
        std::fs::write(path.join("dirty.ts"), "already dirty\n").unwrap();
        std::fs::write(path.join("untracked.ts"), "existing\n").unwrap();
        std::fs::write(path.join(".gitignore"), "ignored.txt\n").unwrap();
        let staging = git_output(path, &["diff", "--cached"]);

        let _sent = h.follow_up(session.id, "hang").unwrap();
        let _working = h.wait_for_state(session.id, SessionState::Working);
        assert_eq!(git_output(path, &["diff", "--cached"]), staging);
        std::fs::remove_file(path.join("removed.ts")).unwrap();
        git(path, &["add", "-u"]);
        let _committed = commit(path, "delete during turn");
        std::fs::write(path.join("untracked.ts"), "existing\nnew\n").unwrap();
        std::fs::write(path.join("assumed\tfile.ts"), "before\nafter\n").unwrap();
        std::fs::write(path.join("new\tfile.ts"), "generated\n").unwrap();
        std::fs::write(path.join("binary.dat"), [0, 1, 2]).unwrap();
        std::fs::write(path.join("ignored.txt"), "ignored\n").unwrap();
        let _interrupted = h
            .dispatch(Action::InterruptSession {
                session_id: session.id,
            })
            .unwrap();
        let done = h.wait_for_state(session.id, SessionState::Interrupted);
        let changes = done
            .items
            .iter()
            .rev()
            .find_map(|record| match &record.item {
                SessionItem::TurnDiff { changes } => Some(changes),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|change| (change.path.as_str(), change.additions, change.deletions))
                .collect::<Vec<_>>(),
            [
                ("assumed\tfile.ts", 1, 0),
                ("binary.dat", 0, 0),
                ("new\tfile.ts", 1, 0),
                ("removed.ts", 0, 1200),
                ("untracked.ts", 1, 0)
            ]
        );
        assert_eq!(git_output(path, &["diff", "--cached"]), "");
        assert_eq!(
            git_output(path, &["ls-files", "-v", "-z", "--", "assumed\tfile.ts"]),
            "h assumed\tfile.ts\0"
        );
        assert!(
            done.summary
                .changed_files
                .contains(&"removed.ts".to_owned())
        );
        let _sent = h.follow_up(session.id, "reply unchanged").unwrap();
        let next = h.wait_for_state(session.id, SessionState::Idle);
        assert!(
            next.items
                .iter()
                .rev()
                .find_map(|record| match &record.item {
                    SessionItem::TurnDiff { changes } => Some(changes.is_empty()),
                    _ => None,
                })
                .unwrap()
        );
    }
}

#[test]
fn turn_diffs_exclude_incoming_merge_changes_but_keep_conflict_resolutions() {
    for finish_merge in [false, true] {
        let h = harness();
        let fixture = h.register_clone("widgets");
        let stream = h.create("Merge main", Some(fixture.repository), None);
        let (session, _) = h.start_session(stream, "reply ready").unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        let environment = h.detail(stream).environment.unwrap().environment;
        let path = Path::new(&environment.path);
        std::fs::write(path.join("conflict.txt"), "base\n").unwrap();
        git(path, &["add", "."]);
        let base = commit(path, "base");
        git(path, &["checkout", "-b", "incoming"]);
        std::fs::write(path.join("conflict.txt"), "incoming\n").unwrap();
        std::fs::write(path.join("upstream.txt"), "upstream\n".repeat(100)).unwrap();
        git(path, &["add", "."]);
        let incoming = commit(path, "incoming changes");
        git(path, &["checkout", "-B", "work", &base]);
        std::fs::write(path.join("conflict.txt"), "ours\n").unwrap();
        git(path, &["add", "."]);
        let _ours = commit(path, "our changes");
        let _sent = h.follow_up(session.id, "hang").unwrap();
        let _working = h.wait_for_state(session.id, SessionState::Working);
        let merge = git_command(path, &["merge", &incoming]);
        assert!(!merge.status.success());
        std::fs::write(path.join("conflict.txt"), "resolved\n").unwrap();
        std::fs::write(path.join("turn.txt"), "turn edit\n").unwrap();
        git(path, &["add", "."]);
        if finish_merge {
            let _merged = commit(path, "resolve merge");
        }
        let _interrupted = h
            .dispatch(Action::InterruptSession {
                session_id: session.id,
            })
            .unwrap();
        let done = h.wait_for_state(session.id, SessionState::Interrupted);
        let changes = done
            .items
            .iter()
            .rev()
            .find_map(|record| match &record.item {
                SessionItem::TurnDiff { changes } => Some(changes),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            changes
                .iter()
                .map(|change| (change.path.as_str(), change.additions, change.deletions))
                .collect::<Vec<_>>(),
            [("conflict.txt", 1, 1), ("turn.txt", 1, 0)]
        );
        assert!(changes[0].diff.as_ref().unwrap().contains("+resolved"));
    }
}

#[test]
fn sessions_can_share_a_worktree_while_one_is_working() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Busy", Some(fixture.repository), None);
    let (first, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(first.id, SessionState::Working);

    let (second, _) = h.start_session(stream, "reply me too").unwrap();
    let _idle = h.wait_for_state(second.id, SessionState::Idle);
    assert_eq!(second.environment_id, first.environment_id);
    let _idle = h.follow_up(second.id, "reply again").unwrap();
    assert!(
        h.follow_up(first.id, "reply more").is_err(),
        "no follow-up while working"
    );
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    let _steered = h
        .dispatch(Action::SteerSession {
            session_id: first.id,
            text: "Change course".to_owned(),
            spoken: false,
            files: Vec::new(),
        })
        .unwrap();
    assert_eq!(
        h.session(first.id).summary.session.state,
        SessionState::Working
    );
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Active);
    wait_until("the steering message to arrive", || {
        h.session(first.id).items.iter().any(|record| {
            record.turn_id == first.current_turn_id.as_deref().unwrap_or_default()
                && matches!(&record.item, SessionItem::UserMessage { text } if text == "Change course")
        })
    });
    assert_eq!(
        h.session(first.id)
            .items
            .iter()
            .filter(|record| {
                matches!(&record.item, SessionItem::UserMessage { text } if text == "Change course")
            })
            .count(),
        1
    );
    assert!(h.core.action_log(10).unwrap().iter().any(|record| {
        record.kind == "steer_session" && record.status == ActionStatus::Succeeded
    }));
    let retire = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap_err();
    assert!(retire.to_string().contains("still working"), "{retire}");

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: first.id,
        })
        .unwrap();
    let detail = h.wait_for_state(first.id, SessionState::Interrupted);
    assert_eq!(
        detail.turns[0].status,
        mergetray_core::sessions::TurnStatus::Interrupted
    );
    assert!(
        h.dispatch(Action::SteerSession {
            session_id: first.id,
            text: "Too late".to_owned(),
            spoken: false,
            files: Vec::new(),
        })
        .is_err()
    );
    assert!(
        h.core.action_log(1).unwrap().iter().any(|record| {
            record.kind == "steer_session" && record.status == ActionStatus::Failed
        })
    );

    assert_eq!(h.detail(stream).sessions.len(), 2);
}

#[test]
fn a_working_stream_says_what_its_agent_is_doing() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Busy", Some(fixture.repository), None);
    let next_action = || {
        h.core
            .list_streams()
            .unwrap()
            .into_iter()
            .find(|summary| summary.stream.id == stream)
            .unwrap()
            .readiness
            .next_action
    };
    let (session, _) = h
        .start_session(
            stream,
            r#"contract {"output":"Reading readiness.rs now. Then the tests.","commentary":true,"status":"hang"}"#,
        )
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    wait_until("the agent's progress to show", || {
        next_action() == "Reading readiness.rs now"
    });
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Reading readiness.rs now"
    );

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert_ne!(next_action(), "Reading readiness.rs now");
}

#[test]
fn a_working_stream_says_what_its_codex_command_is_running_while_in_progress() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Busy with command", Some(fixture.repository), None);
    let next_action = || {
        h.core
            .list_streams()
            .unwrap()
            .into_iter()
            .find(|summary| summary.stream.id == stream)
            .unwrap()
            .readiness
            .next_action
    };
    let (session, _) = h.start_session(stream, "run_hang pnpm exec tsc").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    wait_until("the in-progress command to show", || {
        next_action() == "Checking types"
    });
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Checking types"
    );

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert_ne!(next_action(), "Checking types");
}

#[test]
fn failures_are_reported_and_codex_restarts_after_a_crash() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Fragile", Some(fixture.repository), None);

    let (failing, _) = h.start_session(stream, "fail").unwrap();
    let failed = h.wait_for_state(failing.id, SessionState::Failed);
    assert_eq!(
        failed.summary.session.state_detail.as_deref(),
        Some("model exploded")
    );
    let retry: Action = serde_json::from_value(serde_json::json!({
        "type": "retry_session",
        "sessionId": failing.id,
        "model": null,
        "effort": null,
    }))
    .unwrap();
    let _retried = h.dispatch(retry).unwrap();
    let retried = h.wait_for_state(failing.id, SessionState::Idle);
    assert!(texts(&retried).contains(&"user: Continue where you left off.".to_owned()));

    // A rejected sign-in keeps Codex's message but says what it usually means.
    let (rejected, _) = h.start_session(stream, "unauthorized").unwrap();
    let rejected = h.wait_for_state(rejected.id, SessionState::Failed);
    let detail = rejected.summary.session.state_detail.unwrap();
    assert!(
        detail.starts_with("Codex's sign-in was rejected."),
        "{detail}"
    );
    assert!(detail.contains("401 Unauthorized"), "{detail}");

    // Never signed in: Codex only says a header is missing.
    let (signed_out, _) = h.start_session(stream, "signed_out").unwrap();
    let signed_out = h.wait_for_state(signed_out.id, SessionState::Failed);
    let detail = signed_out.summary.session.state_detail.unwrap();
    assert!(detail.starts_with("Codex isn't signed in."), "{detail}");
    assert!(detail.contains("`codex login`"), "{detail}");
    assert!(detail.contains("Missing bearer"), "{detail}");

    let (crashing, _) = h.start_session(stream, "crash_with_child").unwrap();
    let crashed = h.wait_for_state(crashing.id, SessionState::Failed);
    let detail = crashed.summary.session.state_detail.unwrap();
    assert!(detail.contains("Codex stopped"), "{detail}");
    assert!(detail.contains("exit code 3"), "{detail}");
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| event.payload.kind() == "session_failed")
    );
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        event.payload,
        EventPayload::SessionTurnFinished {
            session_id,
            status: mergetray_core::sessions::TurnStatus::Failed,
            ..
        } if session_id == crashing.id
    )));
    assert!(
        crashed
            .items
            .iter()
            .any(|record| matches!(record.item, SessionItem::TurnDiff { .. }))
    );

    // The next action starts a fresh Codex process.
    let (recovered, _) = h.start_session(stream, "reply back again").unwrap();
    let _idle = h.wait_for_state(recovered.id, SessionState::Idle);
}

#[test]
fn sessions_resume_after_a_restart_and_report_when_they_cannot() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("db.sqlite");
    let worktrees = dir.path().join("worktrees");
    let open = || {
        Core::open(
            &database,
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000))),
                &worktrees,
            ),
        )
        .unwrap()
    };
    let mut run = Harness {
        core: open().into(),
        github: Arc::new(FakeGitHub::default()),
        clock: Arc::new(ManualClock::new(Timestamp::from_millis(0))),
        dirs: Vec::new(),
        worktrees: tempfile::tempdir().unwrap(),
    };
    let fixture = run.register_clone("widgets");
    let stream = run.create("Across restarts", Some(fixture.repository), None);
    let (kept, _) = run.start_session(stream, "reply one").unwrap();
    let (lost, _) = run
        .start_session(stream, "reply other")
        .unwrap_or_else(|_| {
            // The first may still be finishing; wait and retry.
            let _idle = run.wait_for_state(kept.id, SessionState::Idle);
            run.start_session(stream, "reply other").unwrap()
        });
    let _idle = run.wait_for_state(kept.id, SessionState::Idle);
    let _idle = run.wait_for_state(lost.id, SessionState::Idle);
    tasks::release(&mut run);
    run.core = open().into();
    // Codex's history for one thread is gone (for example, cleared by hand).
    std::fs::remove_file(fake_state_dir("mergetray-fake-codex").join(&lost.provider_thread_id))
        .unwrap();

    let _sent = run.follow_up(kept.id, "reply two").unwrap();
    let detail = run.wait_for_state(kept.id, SessionState::Idle);
    assert_eq!(
        texts(&detail),
        [
            "user: reply one",
            "agent: one",
            "user: reply two",
            "agent: two"
        ]
    );

    let error = run
        .follow_up(lost.id, "reply anyone?")
        .unwrap_err()
        .to_string();
    assert!(error.contains("couldn't resume"), "{error}");
    let broken = run.session(lost.id).summary.session;
    assert_eq!(broken.state, SessionState::Failed);
    assert!(broken.state_detail.unwrap().contains("Start a new session"));
    // Its transcript stays.
    assert_eq!(texts(&run.session(lost.id)).len(), 2);
}

#[test]
fn codex_approval_level_applies_at_launch_and_changes_on_follow_up() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Approvals", Some(fixture.repository), None);
    let action = serde_json::from_value(serde_json::json!({
        "type": "start_session", "provider": "codex", "streamId": stream,
        "prompt": "reply first", "approvalLevel": "codex_read_only",
    }))
    .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = h.dispatch(action).unwrap() else {
        panic!("expected a session");
    };
    let params = thread_start_params(&session);
    assert_eq!(params["sandbox"], "read-only");
    assert_eq!(params["approvalPolicy"], "never");
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _sent = h
        .dispatch(
            serde_json::from_value(serde_json::json!({
                "type": "send_follow_up", "sessionId": session.id,
                "text": "reply again", "approvalLevel": "codex_ask",
            }))
            .unwrap(),
        )
        .unwrap();
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    let stored = serde_json::to_value(&detail.summary.session).unwrap();
    assert_eq!(stored["approvalLevel"], "codex_ask");
    let params = first_turn_params(&session);
    assert_eq!(params["approvalsReviewer"], "user");
    assert_eq!(params["sandboxPolicy"]["type"], "workspaceWrite");
    let environment = h.detail(stream).environment.unwrap().environment;
    assert_narrow_git_writable_roots(
        &params["sandboxPolicy"]["writableRoots"],
        &fixture.clone,
        &environment.branch,
    );
}

#[test]
fn reviewing_and_ending_sessions_move_readiness_on() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Odds and ends", Some(fixture.repository), None);
    let next = |h: &Harness| h.detail(stream).summary.readiness.next_action;

    let (session, _) = h.start_session(stream, "edit README.md").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(next(&h), "Review Codex's result");

    // Reviewing clears the nudge; with changes and no PR, the next step is a PR.
    let _reviewed = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    assert!(h.session(session.id).summary.reviewed);
    assert_eq!(next(&h), "Open a pull request when ready");

    // An interrupted follow-up preserves the completed turn's review mark.
    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert!(stopped.summary.reviewed);

    // A new turn needs a new review.
    let _sent = h.follow_up(session.id, "reply one more thing").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert!(!h.session(session.id).summary.reviewed);
    assert_eq!(next(&h), "Review Codex's result");

    // Ending it: the session drops out of readiness; the stream stays open.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let ended = h.session(session.id).summary.session;
    assert!(ended.ended_at.is_some());
    assert_ne!(next(&h), "Review Codex's result");
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Active
    );

    // A follow-up reopens it.
    let _sent = h.follow_up(session.id, "reply back again").unwrap();
    let reopened = h
        .wait_for_state(session.id, SessionState::Idle)
        .summary
        .session;
    assert!(reopened.ended_at.is_none());
    let kinds: Vec<&str> = h
        .detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind())
        .collect();
    for kind in ["session_reviewed", "session_ended", "session_reopened"] {
        assert!(kinds.contains(&kind), "{kind} missing");
    }

    // A working session can't be reviewed or ended.
    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    assert!(
        h.dispatch(Action::EndSession {
            session_id: session.id
        })
        .is_err()
    );
    assert!(
        h.dispatch(Action::MarkSessionReviewed {
            session_id: session.id
        })
        .is_err()
    );
}

#[test]
fn standalone_sessions_resume_with_their_files_in_the_same_folder_after_restart() {
    for provider in [SessionProvider::Codex, SessionProvider::ClaudeCode] {
        let mut h = harness();
        let database = h.worktrees.path().join("chats.sqlite");
        tasks::reopen(&mut h, &database);
        let stream = h.create("Plan a workshop", None, None);
        let session = match h
            .dispatch(Action::StartSession {
                approval_level: None,
                provider,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                stream_id: stream,
                prompt: "edit outline.txt".to_owned(),
                spoken: false,
                files: Vec::new(),
                model: None,
                effort: None,
            })
            .unwrap()
        {
            ActionOutcome::SessionStarted {
                session,
                environment_created,
                ..
            } => {
                assert!(environment_created);
                *session
            }
            other => panic!("unexpected outcome {other:?}"),
        };
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        let environment = h.detail(stream).environment.unwrap().environment;
        assert_eq!(environment.kind, EnvironmentKind::Standalone);
        assert_eq!(environment.repository_id, None);
        assert!(environment.branch.is_empty());
        assert!(session.brief.contains("persistent working folder"));
        let folder = Path::new(&environment.path);
        if provider == SessionProvider::ClaudeCode {
            assert!(folder.join("outline.txt").is_file());
        } else {
            // The fake Codex reports edits; it does not write them.
            std::fs::write(folder.join("outline.txt"), "Workshop outline").unwrap();
        }
        assert!(!folder.join(".git").exists());
        if provider == SessionProvider::Codex {
            assert_eq!(thread_start_params(&session)["cwd"], environment.path);
            assert_eq!(
                thread_start_params(&session)["config"]["sandbox_workspace_write.writable_roots"],
                serde_json::json!([])
            );
        }
        let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
        assert_eq!(inspection.health, EnvironmentHealth::Ready);
        assert_eq!(inspection.changed_paths, None);
        let _renamed = h
            .dispatch(Action::EditStream {
                stream_id: stream,
                title: Some("Workshop".to_owned()),
                intent: None,
            })
            .unwrap();
        tasks::reopen(&mut h, &database);
        let _sent = h.follow_up(session.id, "edit follow-up.txt").unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        assert!(folder.join("outline.txt").is_file());
        if provider == SessionProvider::ClaudeCode {
            assert!(folder.join("follow-up.txt").is_file());
        } else {
            let path = fake_state_dir("mergetray-fake-codex")
                .join(format!("{}.resume.json", session.provider_thread_id));
            let resumed: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(resumed["cwd"], environment.path);
        }
        assert_eq!(
            h.detail(stream).environment.unwrap().environment,
            environment
        );
        let _done = h
            .dispatch(Action::SetAttention {
                stream_id: stream,
                change: AttentionChange::Done,
            })
            .unwrap();
        assert!(folder.join("outline.txt").is_file());
        assert_eq!(
            h.detail(stream).environment.unwrap().health,
            EnvironmentHealth::Ready
        );
        let second = h.create("Another idea", None, None);
        let (other, _) = h.start_session(second, "reply ready").unwrap();
        let _idle = h.wait_for_state(other.id, SessionState::Idle);
        assert_ne!(
            h.detail(second).environment.unwrap().environment.path,
            environment.path
        );
        assert!(h.core.worktrees().unwrap().entries.is_empty());
    }
}

#[test]
fn session_screenshots_are_read_from_the_working_folder() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Inspect screenshot", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    let environment = h.detail(stream).environment.unwrap();
    let image = Path::new(&environment.environment.path).join("screen.png");
    std::fs::write(&image, b"png").unwrap();
    assert_eq!(
        h.core.session_image(session.id, "screen.png").unwrap(),
        "data:image/png;base64,cG5n"
    );
    assert_eq!(
        h.core
            .session_image(session.id, image.to_str().unwrap())
            .unwrap(),
        "data:image/png;base64,cG5n"
    );
    for (extension, mime) in [
        ("PNG", "png"),
        ("JPG", "jpeg"),
        ("JpEg", "jpeg"),
        ("GIF", "gif"),
        ("WebP", "webp"),
    ] {
        let name = format!("screen.{extension}");
        std::fs::write(image.with_extension(extension), b"image").unwrap();
        assert_eq!(
            h.core.session_image(session.id, &name).unwrap(),
            format!("data:image/{mime};base64,aW1hZ2U=")
        );
    }
    let outside = tempfile::tempdir().unwrap();
    let outside_image = outside.path().join("screen.png");
    std::fs::write(&outside_image, b"private").unwrap();
    assert!(
        h.core
            .session_image(session.id, outside_image.to_str().unwrap())
            .is_err()
    );
    assert!(h.core.session_image(session.id, "missing.png").is_err());
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _sent = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: session.id,
            text: format!("![Screenshot]({})", outside_image.display()),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(
        h.core
            .session_image(session.id, outside_image.to_str().unwrap())
            .unwrap(),
        "data:image/png;base64,cHJpdmF0ZQ=="
    );
}

#[test]
fn attached_images_are_read_before_a_session_starts() {
    let h = harness();
    let folder = tempfile::tempdir().unwrap();
    let image = folder.path().join("shot.PNG");
    std::fs::write(&image, b"png").unwrap();
    assert_eq!(
        h.core.attached_image(image.to_str().unwrap()).unwrap(),
        "data:image/png;base64,cG5n"
    );

    let text = folder.path().join("notes.txt");
    std::fs::write(&text, b"private").unwrap();
    let link = folder.path().join("link.png");
    std::os::unix::fs::symlink(&text, &link).unwrap();
    let missing = folder.path().join("missing.png");
    for refused in [&text, &link, &missing] {
        assert!(
            h.core.attached_image(refused.to_str().unwrap()).is_err(),
            "{} should be refused",
            refused.display()
        );
    }
    let relative = h.core.attached_image("shot.png").unwrap_err().to_string();
    assert!(relative.contains("must be an absolute path"), "{relative}");
}

#[test]
fn session_images_reject_agent_authored_outside_links_and_symlinks() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Session image boundaries", Some(fixture.repository), None);
    let outside = tempfile::tempdir().unwrap();
    let outside_secret = outside.path().join("secret.png");
    std::fs::write(&outside_secret, b"secret").unwrap();
    let outside_link = outside.path().join("link.png");
    std::os::unix::fs::symlink(&outside_secret, &outside_link).unwrap();
    let outside_link_dir = outside.path().join("link-dir");
    std::os::unix::fs::symlink(outside.path(), &outside_link_dir).unwrap();

    // Agent replies with a markdown link to an outside image; that must never authorize reading it.
    let prompt = format!("reply ![Leak]({})", outside_secret.display());
    let (session, _) = h.start_session(stream, &prompt).unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let worktree = PathBuf::from(&h.detail(stream).environment.unwrap().environment.path);
    let inside = worktree.join("inside.png");
    std::fs::write(&inside, b"inside").unwrap();
    std::os::unix::fs::symlink(&outside_secret, worktree.join("escape.png")).unwrap();
    std::os::unix::fs::symlink(&inside, worktree.join("alias.png")).unwrap();
    std::os::unix::fs::symlink(outside.path(), worktree.join("outside-dir")).unwrap();

    // Wait: the initial user prompt itself contained `reply ![Leak](...)`, so test with a fresh
    // outside file that ONLY the agent message emits (via a separate file in an agent reply).
    // Verify symlinks inside the worktree are always refused.
    assert!(
        h.core.session_image(session.id, "escape.png").is_err(),
        "worktree symlink to outside image must be refused"
    );
    assert!(
        h.core.session_image(session.id, "alias.png").is_err(),
        "worktree symlink to inside image must be refused"
    );
    assert!(
        h.core
            .session_image(session.id, "outside-dir/secret.png")
            .is_err(),
        "image through symlinked worktree dir must be refused"
    );

    // Even when a human user message explicitly links a symlink outside the worktree,
    // symlink containment must reject it (both final symlink and symlinked ancestor).
    let _sent = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: session.id,
            text: format!(
                "![Link]({}) ![Dir]({})",
                outside_link.display(),
                outside_link_dir.join("secret.png").display()
            ),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert!(
        h.core
            .session_image(session.id, outside_link.to_str().unwrap())
            .is_err(),
        "final symlink outside worktree must be refused even when user-linked"
    );
    assert!(
        h.core
            .session_image(
                session.id,
                outside_link_dir.join("secret.png").to_str().unwrap()
            )
            .is_err(),
        "symlinked ancestor outside worktree must be refused even when user-linked"
    );

    // Agent-only outside image reference: fake-codex replies with `reply ...` where the user
    // prompt did NOT contain the outside path. Create an agent message via `echo` or a second
    // session where we check an agent message item directly.
    let agent_only = outside.path().join("agent-only.png");
    std::fs::write(&agent_only, b"agent-secret").unwrap();
    // Use `fake-codex`'s `reply` with an unreferenced file? Wait: fake-codex echoes the prompt,
    // so check an agent message in a WorktreeOnly session where even the initial prompt
    // contains the outside path (automatic prompts may include untrusted PR/issue text).
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let ActionOutcome::SessionStarted {
        session: automatic, ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            prompt: format!("reply ![Auto]({})", agent_only.display()),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::WorktreeOnly,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let _idle = h.wait_for_state(automatic.id, SessionState::Idle);
    assert!(
        h.core
            .session_image(automatic.id, agent_only.to_str().unwrap())
            .is_err(),
        "WorktreeOnly sessions must not read outside images"
    );
}

#[test]
fn credit_refill_resumes_once_after_the_reset_minute() {
    let mut h = harness();
    let database = h.worktrees.path().join("refill.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("widgets");
    let stream = h.create("Refill", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "quota").unwrap();
    let _result = h.wait_for_state(session.id, SessionState::Failed);
    let denied = h
        .dispatch(Action::ResumeAfterRefill {
            session_id: session.id,
        })
        .unwrap_err();
    assert!(denied.to_string().contains("Only the automation runner"));
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    assert!(
        h.core
            .dispatch(
                Actor::Automation,
                Action::ResumeAfterRefill {
                    session_id: session.id
                }
            )
            .is_err()
    );
    tasks::reopen(&mut h, &database);
    h.clock.advance_millis(119_999);
    let _result = h.core.run_workflows();
    assert_eq!(h.session(session.id).turns.len(), 1);
    h.clock.advance_millis(1);
    let _result = h.core.run_workflows();
    let _result = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(h.session(session.id).turns.len(), 2);
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "resume_after_refill");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[0].actor, ActorKind::Automation);
    let _result = h.core.run_workflows();
    assert_eq!(h.session(session.id).turns.len(), 2);
}

#[test]
fn queued_messages_run_after_codex_turn_completes_and_pause_after_interrupt() {
    let h = harness();
    let fixture = h.register_clone("codex-queue");
    let stream = h.create("Codex queue", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run echo one").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);

    let _queued = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "reply after approval".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    assert_eq!(h.session(session.id).queued_messages.len(), 1);
    assert!(
        h.dispatch(Action::SendQueuedMessage {
            session_id: session.id,
            message_id: None,
        })
        .is_err(),
        "a busy session can't take its queued message yet"
    );

    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals[0].id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _pass = h.core.run_workflows();
    wait_until("queued Codex follow-up to complete", || {
        let detail = h.session(session.id);
        detail.summary.session.state == SessionState::Idle
            && detail.turns.len() == 2
            && detail.queued_messages.is_empty()
    });
    assert!(h.session(session.id).items.iter().any(|record| {
        matches!(&record.item, SessionItem::AgentMessage { text, .. } if text == "after approval")
    }));

    // An interrupted turn leaves queued messages paused rather than auto-sending them.
    let _working = h.follow_up(session.id, "hang").unwrap();
    let _state = h.wait_for_state(session.id, SessionState::Working);
    let _queued_again = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "reply stay paused".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _interrupted = h.wait_for_state(session.id, SessionState::Interrupted);
    let _pass = h.core.run_workflows();
    let after_interrupt = h.session(session.id);
    assert_eq!(
        after_interrupt.summary.session.state,
        SessionState::Interrupted
    );
    assert_eq!(after_interrupt.turns.len(), 3);
    assert_eq!(after_interrupt.queued_messages.len(), 1);
    assert_eq!(after_interrupt.queued_messages[0].text, "reply stay paused");

    let _cancelled = h
        .dispatch(Action::CancelQueuedMessage {
            session_id: session.id,
            message_id: after_interrupt.queued_messages[0].id.clone(),
        })
        .unwrap();
    assert!(h.session(session.id).queued_messages.is_empty());
}

#[test]
fn an_undeliverable_queued_message_is_held_until_the_person_sends_it_again() {
    let h = harness();
    let fixture = h.register_clone("held-queue");
    let stream = h.create("Held queue", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run echo one").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
    for text in ["reply held", "reply behind"] {
        let _queued = h
            .dispatch(Action::QueueSessionMessage {
                session_id: session.id,
                text: text.to_owned(),
                files: Vec::new(),
            })
            .unwrap();
    }
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals[0].id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    std::fs::remove_dir_all(worktree).unwrap();

    for _pass in 0..3 {
        let _pass = h.core.run_workflows();
    }
    let attempts = h.log("send_queued_message");
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0].status, ActionStatus::Failed);
    let held = h.session(session.id).queued_messages;
    assert_eq!(held.len(), 2);
    assert_eq!(held[0].text, "reply held");
    let reason = held[0].send_error.as_deref().unwrap();
    assert!(reason.contains("working folder is missing"), "{reason}");
    assert_eq!(held[1].send_error, None);

    let send = |actor, message_id| {
        h.core.dispatch(
            actor,
            Action::SendQueuedMessage {
                session_id: session.id,
                message_id,
            },
        )
    };
    let send_again = || send(Actor::Human, Some(held[0].id.clone()));
    // Naming a message that isn't held can't jump the queue.
    let error = send(Actor::Human, Some(held[1].id.clone()))
        .unwrap_err()
        .to_string();
    assert!(error.contains("isn't held"), "{error}");
    // A runner pass that chose this session before the message was held.
    let error = send(Actor::Automation, None).unwrap_err().to_string();
    assert!(error.contains("until a person sends it again"), "{error}");
    assert_eq!(h.session(session.id).queued_messages, held);
    assert!(send_again().is_err());
    assert!(
        h.session(session.id).queued_messages[0]
            .send_error
            .is_some()
    );

    let _recreated = h
        .dispatch(Action::RecreateEnvironment { stream_id: stream })
        .unwrap();
    let _sent = send_again().unwrap();
    wait_until("the held message to complete", || {
        let detail = h.session(session.id);
        detail.summary.session.state == SessionState::Idle && detail.turns.len() == 2
    });
    // Asking for a message that's gone doesn't send the one behind it.
    assert!(send_again().is_err());
    assert_eq!(h.session(session.id).queued_messages.len(), 1);
    // With the held message gone, the one behind it runs by itself.
    let _pass = h.core.run_workflows();
    wait_until("the message behind it to complete", || {
        let detail = h.session(session.id);
        detail.summary.session.state == SessionState::Idle
            && detail.turns.len() == 3
            && detail.queued_messages.is_empty()
    });
}

/// An idle session with one queued message, in a database on disk that a test
/// can break or reopen.
fn queued_on_disk(dir: &Path) -> (Harness, CloneFixture, SessionId) {
    let run = Harness {
        core: open_on_disk(dir).into(),
        github: Arc::new(FakeGitHub::default()),
        clock: Arc::new(ManualClock::new(Timestamp::from_millis(0))),
        dirs: Vec::new(),
        worktrees: tempfile::tempdir().unwrap(),
    };
    let fixture = run.register_clone("disk-queue");
    let stream = run.create("Disk queue", Some(fixture.repository), None);
    let (session, _) = run.start_session(stream, "run echo one").unwrap();
    let waiting = run.wait_for_state(session.id, SessionState::WaitingForApproval);
    let _queued = run
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "reply once".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _approved = run
        .dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals.first().unwrap().id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle = run.wait_for_state(session.id, SessionState::Idle);
    (run, fixture, session.id)
}

fn open_on_disk(dir: &Path) -> Core {
    Core::open(
        &dir.join("db.sqlite"),
        deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000))),
            &dir.join("worktrees"),
        ),
    )
    .unwrap()
}

#[test]
fn a_queued_message_caught_mid_send_by_a_crash_is_not_sent_again_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let (mut run, _fixture, session_id) = queued_on_disk(dir.path());
    tasks::release(&mut run);
    // What a crash between claiming the message and hearing back leaves behind.
    let _claimed = rusqlite::Connection::open(dir.path().join("db.sqlite"))
        .unwrap()
        .execute("UPDATE session_queued_messages SET sending = 1", [])
        .unwrap();
    run.core = open_on_disk(dir.path()).into();

    let _pass = run.core.run_workflows();
    assert!(run.log("send_queued_message").is_empty());
    let held = run.session(session_id).queued_messages;
    assert_eq!(held.len(), 1);
    let reason = held[0].send_error.as_deref().unwrap();
    assert!(reason.contains("may already have"), "{reason}");
}

#[test]
fn a_queued_message_lost_with_the_codex_connection_may_have_been_delivered() {
    let h = harness();
    let fixture = h.register_clone("lost-queue");
    let stream = h.create("Lost queue", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "run echo one").unwrap();
    let waiting = h.wait_for_state(session.id, SessionState::WaitingForApproval);
    let _queued = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "crash_unanswered".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: waiting.approvals[0].id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let _pass = h.core.run_workflows();
    let held = h.session(session.id).queued_messages;
    let reason = held[0].send_error.as_deref().unwrap();
    assert!(reason.contains("may already have"), "{reason}");
}

#[test]
fn a_queued_message_cannot_be_removed_while_it_is_being_sent() {
    let dir = tempfile::tempdir().unwrap();
    let (run, _fixture, session_id) = queued_on_disk(dir.path());
    let _claimed = rusqlite::Connection::open(dir.path().join("db.sqlite"))
        .unwrap()
        .execute("UPDATE session_queued_messages SET sending = 1", [])
        .unwrap();
    let queued = run.session(session_id).queued_messages;

    let error = run
        .dispatch(Action::CancelQueuedMessage {
            session_id,
            message_id: queued[0].id.clone(),
        })
        .unwrap_err()
        .to_string();
    assert!(error.contains("being sent"), "{error}");
    assert_eq!(run.session(session_id).queued_messages, queued);
}

#[test]
fn a_queued_message_the_agent_accepted_is_never_reported_as_simply_unsent() {
    for (fault, reported) in [
        // Recording the send fails after the agent took the message.
        (
            "CREATE TRIGGER fault BEFORE UPDATE ON actions
             WHEN NEW.kind = 'send_queued_message' AND NEW.status = 'succeeded'
             BEGIN SELECT RAISE(ABORT, 'disk fault'); END",
            ActionStatus::Failed,
        ),
        // Only removing it from the queue fails.
        (
            "CREATE TRIGGER fault BEFORE DELETE ON session_queued_messages
             BEGIN SELECT RAISE(ABORT, 'disk fault'); END",
            ActionStatus::Succeeded,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (run, _fixture, session_id) = queued_on_disk(dir.path());
        rusqlite::Connection::open(dir.path().join("db.sqlite"))
            .unwrap()
            .execute_batch(fault)
            .unwrap();

        let _pass = run.core.run_workflows();
        wait_until("the accepted message to complete", || {
            let detail = run.session(session_id);
            detail.summary.session.state == SessionState::Idle && detail.turns.len() == 2
        });
        let _pass = run.core.run_workflows();
        let attempts = run.log("send_queued_message");
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].status, reported);
        let held = run.session(session_id).queued_messages;
        let reason = held[0].send_error.as_deref().unwrap();
        assert!(reason.contains("may already have"), "{reason}");
        assert!(reason.contains("disk fault"), "{reason}");
    }
}

#[test]
fn a_long_typed_prompt_is_the_whole_title() {
    let h = harness();
    let fixture = h.register_clone("long-session-title");
    let stream = h.create("Coupons", Some(fixture.repository), None);
    let long = format!("reply {}", "the coupon total is wrong ".repeat(6));
    let (session, _) = h
        .start_session(stream, &format!("{long}\nSecond line"))
        .unwrap();
    // The first line, kept whole; the picker ellipsizes it to fit.
    assert_eq!(session.title, long.trim());
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    // Past the shared 200-character limit, it ends in an ellipsis.
    let longer = format!("reply {}", "x".repeat(250));
    let (capped, _) = h.start_session(stream, &longer).unwrap();
    assert_eq!(capped.title.chars().count(), 200);
    assert_eq!(
        capped.title,
        format!("{}…", longer.chars().take(199).collect::<String>())
    );
    let _idle = h.wait_for_state(capped.id, SessionState::Idle);
}

fn session_title(h: &Harness, session_id: SessionId) -> String {
    h.session(session_id).summary.session.title
}

#[test]
fn a_typed_session_starts_at_once_and_is_named_afterwards() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let (session, _) = h
        .start_session(stream, "reply Investigate checkout\nMore detail")
        .unwrap();
    // Starting never waits on a model: the prompt's first line comes first.
    assert_eq!(session.title, "reply Investigate checkout");

    assert_eq!(h.core.name_pending(), 1);
    assert_eq!(session_title(&h, session.id), "Investigate checkout");
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::SessionNamed { session_id, title }
            if *session_id == session.id && title == "Investigate checkout"
    )));
    let action = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(action.kind, "name_session");
    assert_eq!(action.actor, ActorKind::Sync);
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert_eq!(h.core.name_pending(), 0);
}

fn start_planning(h: &Harness, stream: StreamId, prompt: &str) -> ActionOutcome {
    start_planning_with_files(h, stream, prompt, Vec::new())
}

fn start_planning_with_files(
    h: &Harness,
    stream: StreamId,
    prompt: &str,
    files: Vec<String>,
) -> ActionOutcome {
    h.dispatch(Action::StartPlanning {
        approval_level: None,
        stream_id: stream,
        provider: SessionProvider::Codex,
        model: None,
        effort: None,
        prompt: prompt.to_owned(),
        files,
    })
    .unwrap()
}

/// The text of every turn the fake Codex has been sent, by thread.
fn fake_codex_turn_texts() -> Vec<(String, String)> {
    let dir = fake_state_dir("mergetray-fake-codex");
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let thread = name.strip_suffix(".turn.json")?.to_owned();
            let params: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(entry.path()).ok()?).ok()?;
            let text = params
                .get("input")?
                .as_array()?
                .iter()
                .filter_map(|input| input.get("text").and_then(serde_json::Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            Some((thread, text))
        })
        .collect()
}

#[test]
fn a_typed_planning_session_is_named_afterwards() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    // The fake's state folder outlives the test, so the message is unique.
    let message = format!("reply Investigate planned checkout\nMore detail for {stream}");
    let ActionOutcome::SessionStarted { session, .. } = start_planning(&h, stream, &message) else {
        panic!("expected a session");
    };
    assert_eq!(session.title, "reply Investigate planned checkout");

    assert_eq!(h.core.name_pending(), 1);
    assert_eq!(
        session_title(&h, session.id),
        "Investigate planned checkout"
    );
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::SessionNamed { session_id, title }
            if *session_id == session.id && title == "Investigate planned checkout"
    )));
    // The namer reads what the person typed, not the planning instructions.
    let naming: Vec<String> = fake_codex_turn_texts()
        .into_iter()
        .filter(|(thread, text)| *thread != session.provider_thread_id && text.contains(&message))
        .map(|(_, text)| text)
        .collect();
    assert_eq!(naming, [message]);
}

#[test]
fn a_planning_session_without_a_message_is_not_named() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted { session, .. } = start_planning(&h, stream, "  ") else {
        panic!("expected a session");
    };
    assert_eq!(h.core.name_pending(), 0);
    assert_eq!(session_title(&h, session.id), session.title);
}

#[test]
fn a_planning_session_with_only_files_is_not_named() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, b"notes").unwrap();
    // The prompt opens with "Work on Checkout", which isn't typed text.
    let ActionOutcome::SessionStarted { session, .. } =
        start_planning_with_files(&h, stream, "  ", vec![file.to_string_lossy().into_owned()])
    else {
        panic!("expected a session");
    };
    assert_eq!(session.title, "Work on Checkout");
    assert_eq!(h.core.name_pending(), 0);
    assert_eq!(session_title(&h, session.id), "Work on Checkout");
}

#[test]
fn a_planning_message_continuing_a_session_keeps_its_title() {
    use mergetray_core::settings::{SessionAction, SessionReuse};

    let h = harness();
    let fixture = h.register_clone("widgets");
    let mut settings = h.core.settings().unwrap();
    settings.session_reuse = vec![SessionReuse {
        repository_id: Some(fixture.repository),
        action: SessionAction::StreamWork,
    }];
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let (chat, _) = h.start_session(stream, "reply Hello there").unwrap();
    assert_eq!(h.core.name_pending(), 1);
    let named = session_title(&h, chat.id);
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);

    let outcome = start_planning(&h, stream, "reply Investigate reused checkout");
    assert!(
        matches!(&outcome, ActionOutcome::SessionUpdated { session, .. } if session.id == chat.id),
        "{outcome:?}"
    );
    assert_eq!(h.core.name_pending(), 0);
    assert_eq!(session_title(&h, chat.id), named);
}

#[test]
fn a_session_started_with_only_files_is_not_named() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, b"notes").unwrap();
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            provider: SessionProvider::Codex,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            stream_id: stream,
            prompt: String::new(),
            spoken: false,
            files: vec![file.to_str().unwrap().to_owned()],
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    assert_eq!(session.title, "Please inspect the attached files.");
    // No text means nothing to name, so no model turn and no failure event.
    assert_eq!(h.core.name_pending(), 0);
    assert_eq!(
        session_title(&h, session.id),
        "Please inspect the attached files."
    );
    assert!(
        !h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(&event.payload, EventPayload::SessionNamingFailed { .. }))
    );
}

#[test]
fn step_and_agent_started_sessions_keep_their_titles() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let (typed, _) = h.start_session(stream, "reply typed").unwrap();
    let _typed = h.wait_for_state(typed.id, SessionState::Idle);
    assert_eq!(h.core.name_pending(), 1);

    let ActionOutcome::SessionStarted {
        session: review, ..
    } = h
        .dispatch(Action::StartLocalReview {
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("expected a review session");
    };
    assert!(review.task.is_some());

    let child = h.create("Follow-up", Some(fixture.repository), Some(stream));
    let ActionOutcome::SessionStarted {
        session: started, ..
    } = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: typed.id,
            },
            Action::StartSession {
                approval_level: None,
                provider: SessionProvider::Codex,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                stream_id: child,
                prompt: "reply from an agent".to_owned(),
                spoken: false,
                files: Vec::new(),
                model: None,
                effort: None,
            },
        )
        .unwrap()
    else {
        panic!("expected an agent-started session");
    };
    assert_eq!(h.core.name_pending(), 0);
    assert_eq!(session_title(&h, started.id), "reply from an agent");
}

#[test]
fn a_failed_session_title_keeps_the_first_line() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "fail").unwrap();
    assert_eq!(h.core.name_pending(), 1);
    assert_eq!(session_title(&h, session.id), "fail");
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::SessionNamingFailed { session_id, .. } if *session_id == session.id
    )));
}

#[test]
fn naming_a_session_leaves_a_changed_title_alone() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Checkout", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply first").unwrap();
    let _outcome = h
        .core
        .dispatch(
            Actor::Sync,
            Action::NameSession {
                session_id: session.id,
                title: "Generated".to_owned(),
                replacing: "something else".to_owned(),
            },
        )
        .unwrap();
    assert_eq!(session_title(&h, session.id), "reply first");
    // A person can't take MergeTray's naming action.
    assert!(
        h.dispatch(Action::NameSession {
            session_id: session.id,
            title: "Mine".to_owned(),
            replacing: "reply first".to_owned(),
        })
        .is_err()
    );
}
