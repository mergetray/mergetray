//! Claude Code sessions inside MergeTray: a supervised `claude -p` process
//! speaking stream-json, against the fake `claude` in its headless mode.

use mergetray_core::ids::SessionId;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, ExecutionPolicy, Session, SessionItem,
    SessionProvider, SessionState, TurnStatus, policy::SessionCommands,
};

use super::*;

impl Harness {
    fn start_headless(&self, stream_id: StreamId, prompt: &str) -> Result<Session, CoreError> {
        match self.dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::Ordinary,
            provider: SessionProvider::ClaudeCode,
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

    fn headless(&self, session_id: SessionId) -> SessionDetail {
        self.core.session_detail(session_id).unwrap()
    }

    /// Waits until the session has finished `turns` turns and is no longer working.
    fn wait_for_turns(&self, session_id: SessionId, turns: usize) -> SessionDetail {
        wait_until(&format!("{turns} finished turns"), || {
            let detail = self.headless(session_id);
            !detail.summary.session.state.is_active()
                && detail.turns.len() == turns
                && detail
                    .turns
                    .iter()
                    .all(|turn| turn.status != TurnStatus::InProgress)
        });
        self.headless(session_id)
    }

    fn wait_for_headless_state(&self, session_id: SessionId, state: SessionState) -> SessionDetail {
        wait_until(&format!("Claude Code to be {state}"), || {
            self.headless(session_id).summary.session.state == state
        });
        self.headless(session_id)
    }
}

/// What the fake was launched with, one argument list per process.
pub(super) fn launches(session: &Session) -> Vec<Vec<String>> {
    let path = fake_state_dir("mergetray-fake-claude")
        .join(format!("{}.launches.jsonl", session.provider_thread_id));
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn transcript(detail: &SessionDetail) -> Vec<String> {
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
            SessionItem::Plan { text } => Some(format!("plan: {text}")),
            SessionItem::Reasoning { summary } => Some(format!("thinking: {summary}")),
            _ => None,
        })
        .collect()
}

/// Starts an automatic (`WorktreeOnly`) Claude Code session, as a workflow step would.
fn start_automatic(h: &Harness, stream_id: StreamId, prompt: &str) -> Session {
    match h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::ClaudeCode,
            stream_id,
            prompt: prompt.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("unexpected outcome {other:?}"),
    }
}

/// The tools Claude Code was told it has, from `--tools`.
fn offered_tools(args: &[String]) -> Vec<String> {
    let at = args.iter().position(|arg| arg == "--tools").unwrap();
    args.get(at + 1)
        .unwrap()
        .split(',')
        .map(str::to_owned)
        .collect()
}

fn headless_stream(h: &Harness, title: &str) -> (CloneFixture, StreamId) {
    let fixture = h.register_clone("widgets");
    let stream = h.create(title, Some(fixture.repository), None);
    (fixture, stream)
}

#[test]
fn claude_tool_images_are_loaded_separately_from_the_transcript() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Screenshots");
    let session = h.start_headless(stream, "screenshot").unwrap();
    let detail = h.wait_for_turns(session.id, 1);
    let mut images = detail.items.iter().filter_map(|record| {
        if let SessionItem::ToolImage { source, data_url } = &record.item {
            assert!(data_url.is_empty());
            Some(source)
        } else {
            None
        }
    });
    let source = images.next().unwrap();
    assert!(images.next().is_none());
    assert_eq!(
        h.core.session_image(session.id, source).unwrap(),
        "data:image/png;base64,c2hvdA=="
    );
    let other = h.start_headless(stream, "reply done").unwrap();
    assert!(h.core.session_image(other.id, source).is_err());
}

#[test]
fn claude_runs_inside_mergetray_and_records_its_turn() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Headless");
    let session = h.start_headless(stream, "run cargo test").unwrap();
    assert_eq!(session.provider, SessionProvider::ClaudeCode);
    assert_eq!(session.title, "run cargo test");

    let detail = h.wait_for_turns(session.id, 1);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert!(detail.terminal.is_none(), "no terminal runs it");
    assert_eq!(
        transcript(&detail),
        [
            "user: run cargo test",
            "command (completed): cargo test",
            "answer: Ran cargo test"
        ]
    );
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    let Some(SessionItem::Command {
        output,
        cwd,
        description,
        ..
    }) = detail
        .items
        .iter()
        .map(|record| &record.item)
        .find(|item| matches!(item, SessionItem::Command { .. }))
    else {
        panic!("expected a command");
    };
    assert_eq!(output, "ran cargo test");
    assert_eq!(description.as_deref(), Some("Run cargo test"));
    assert_eq!(cwd, &worktree);
    assert_eq!(detail.turns.first().unwrap().status, TurnStatus::Completed);
    // Claude reports the model the alias meant when the turn starts.
    assert_eq!(
        detail.summary.session.model.as_deref(),
        Some("claude-opus-9-1[1m]")
    );

    // Auto review handles routine tools; remaining prompts wait for the host.
    let [launch] = launches(&session).try_into().unwrap();
    let args = launch.join(" ");
    assert!(args.contains("-p --input-format stream-json --output-format stream-json"));
    assert!(args.contains("--permission-mode auto --permission-prompt-tool stdio"));
    assert!(
        !launch.contains(&"--permission-prompts".to_owned()),
        "older Claude Code rejects the flag"
    );
    assert!(args.contains(&format!("--session-id {}", session.provider_thread_id)));
    assert!(!args.contains(&session.brief));
    let brief_file = launch
        .windows(2)
        .find(|pair| pair[0] == "--append-system-prompt-file")
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(brief_file.get(1).unwrap()).unwrap(),
        session.brief
    );
    assert!(
        args.contains("--mcp-config"),
        "MergeTray's tools are offered"
    );

    let log = h.core.action_log(20).unwrap();
    let started = log
        .iter()
        .find(|record| record.kind == "start_session")
        .unwrap();
    assert_eq!(started.status, ActionStatus::Succeeded);
    assert_eq!(started.arguments["provider"], "claude_code");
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
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Continue planning or build it",
        "a finished turn in a stream still planning leaves Planning next"
    );
}

/// Both manual and semi-automatic sessions keep the branch PR brief and do not
/// pass `--disallowedTools` to block pull request creation.
#[test]
fn semi_automatic_sessions_allow_pull_request_tools() {
    let h = harness();
    let (fixture, manual) = headless_stream(&h, "Manual");
    let semi = h.create("Semi-automatic", Some(fixture.repository), None);
    h.attach_semi_automatic(semi);
    let deny = |session: &Session| {
        let launch = launches(session).into_iter().last().unwrap();
        launch
            .windows(2)
            .find(|pair| pair[0] == "--disallowedTools")
            .map(|pair| pair[1].clone())
    };

    let session = h.start_headless(manual, "reply ok").unwrap();
    let _done = h.wait_for_turns(session.id, 1);
    assert!(
        session
            .brief
            .contains("If you open a pull request, open it from this branch."),
        "{}",
        session.brief
    );
    assert_eq!(deny(&session), None);

    let session = h
        .start_headless(semi, "reply can you open a new PR for that")
        .unwrap();
    let _done = h.wait_for_turns(session.id, 1);
    assert!(
        session
            .brief
            .contains("If you open a pull request, open it from this branch."),
        "{}",
        session.brief
    );
    assert_eq!(deny(&session), None);

    // A resumed process also keeps PR tools allowed.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let _sent = h.follow_up(session.id, "reply again").unwrap();
    let _done = h.wait_for_turns(session.id, 2);
    assert_eq!(launches(&session).len(), 2);
    assert_eq!(deny(&session), None);

    // Once the person has opened the pull request, sessions may push to it
    // and edit it again.
    let path = h.environment(semi).path;
    std::fs::write(Path::new(&path).join("change.txt"), "change\n").unwrap();
    git(Path::new(&path), &["add", "change.txt"]);
    git(Path::new(&path), &["commit", "-m", "Change"]);
    let branch = h.environment(semi).branch;
    git(Path::new(&path), &["push", "--quiet", "origin", &branch]);
    let _number = h
        .github
        .add_pull_request(&branch, "main", "Opened by the person", false);
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert!(h.detail(semi).pull_request.is_some());

    // The session started before it resumes without the deny.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let _sent = h.follow_up(session.id, "reply update the PR").unwrap();
    let _done = h.wait_for_turns(session.id, 3);
    assert_eq!(launches(&session).len(), 3);
    assert_eq!(deny(&session), None);

    let session = h.start_headless(semi, "reply fix it and push").unwrap();
    let _done = h.wait_for_turns(session.id, 1);
    assert!(
        session
            .brief
            .contains("If you open a pull request, open it from this branch."),
        "{}",
        session.brief
    );
    assert_eq!(deny(&session), None);
}

#[test]
fn follow_ups_reuse_the_process_and_resume_after_it_stops() {
    let mut h = harness();
    let database = h.worktrees.path().join("headless-sessions.sqlite");
    tasks::reopen(&mut h, &database);
    let (_fixture, stream) = headless_stream(&h, "Conversation");
    let session = h.start_headless(stream, "reply one").unwrap();
    let _first = h.wait_for_turns(session.id, 1);

    let _sent = h.follow_up(session.id, "edit README.md").unwrap();
    let second = h.wait_for_turns(session.id, 2);
    assert_eq!(launches(&session).len(), 1, "the same process took it");
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    assert_eq!(
        std::fs::read_to_string(Path::new(&worktree).join("README.md")).unwrap(),
        "written by fake claude\n"
    );

    // Ending a session stops its process; a follow-up reopens and resumes it.
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let _sent = h.follow_up(session.id, "plan").unwrap();
    let third = h.wait_for_turns(session.id, 3);
    assert!(third.summary.session.ended_at.is_none());
    let launched = launches(&session);
    assert_eq!(launched.len(), 2);
    let resume = launched.last().unwrap().join(" ");
    assert!(
        resume.contains(&format!("--resume {}", session.provider_thread_id)),
        "{resume}"
    );
    assert!(
        resume.contains("--model claude-opus-9-1[1m]"),
        "keeps the model"
    );
    assert!(!resume.contains("--append-system-prompt-file"));
    assert_eq!(
        transcript(&third),
        [
            "user: reply one",
            "answer: one",
            "user: edit README.md",
            "edit (completed): update README.md",
            "answer: Edited README.md",
            "user: plan",
            "plan: ✓ Look\n→ Fix",
            "answer: Planned",
        ]
    );
    assert_eq!(second.summary.changed_files.len(), 1);

    // Each turn counts once, even when a killed process resumes with zero usage.
    let metrics = metrics::metrics(&h, 7, None);
    assert_eq!(metrics.current.turns_finished, 3);
    let tokens = metrics.current.tokens;
    assert_eq!(
        (tokens.input, tokens.cached_input, tokens.output),
        (3000, 1800, 120)
    );
    let [model] = metrics.models.as_slice() else {
        panic!("one model: {:?}", metrics.models);
    };
    assert_eq!(model.provider, SessionProvider::ClaudeCode);

    // A clean exit can save conversation totals; the next process subtracts
    // its restored startup baseline rather than counting earlier turns again.
    std::fs::write(
        fake_state_dir("mergetray-fake-claude")
            .join(format!("{}.usage", session.provider_thread_id)),
        "3",
    )
    .unwrap();
    tasks::reopen(&mut h, &database);
    let _sent = h.follow_up(session.id, "reply four").unwrap();
    let _fourth = h.wait_for_turns(session.id, 4);
    let tokens = metrics::metrics(&h, 7, None).current.tokens;
    assert_eq!(
        (tokens.input, tokens.cached_input, tokens.output),
        (4000, 2400, 160)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn automatic_claude_sessions_run_commands_confined_to_their_worktree() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Sandboxed commands");
    let outside = h.worktrees.path().join("outside.txt");
    let command = format!(
        "touch inside.txt; echo \"$TMPDIR\" > tmpdir.txt; touch '{}'",
        outside.display()
    );
    let session = start_automatic(&h, stream, &format!("ask {command}"));
    let done = h.wait_for_turns(session.id, 1);
    assert_eq!(done.commands, SessionCommands::Available);
    // MergeTray answers for the step: nobody is asked.
    assert!(done.approvals.is_empty());
    assert!(offered_tools(&launches(&session)[0]).contains(&"Bash".to_owned()));
    let worktree = PathBuf::from(h.detail(stream).environment.unwrap().environment.path);
    assert!(worktree.join("inside.txt").exists());
    assert!(!outside.exists());
    // Commands get the session's own temporary folder, outside the worktree.
    let tmpdir = std::fs::read_to_string(worktree.join("tmpdir.txt")).unwrap();
    assert!(Path::new(tmpdir.trim()).is_dir(), "{tmpdir}");
    assert!(!Path::new(tmpdir.trim()).starts_with(&worktree), "{tmpdir}");
    // The transcript shows the command the agent ran, not the sandbox around it.
    assert!(
        transcript(&done).contains(&format!("command (completed): {command}")),
        "{:?}",
        transcript(&done)
    );
}

#[test]
fn automatic_claude_sessions_without_the_sandbox_say_up_front_they_cannot_run_commands() {
    let h = harness_with_tools(|tools| tools.sandbox_exec = None);
    let (_fixture, stream) = headless_stream(&h, "No sandbox");
    let session = start_automatic(&h, stream, "ask touch ran.txt");
    let SessionCommands::Unavailable { reason } = h.headless(session.id).commands else {
        panic!("expected no commands");
    };
    assert!(reason.contains("Claude Code"), "{reason}");
    let done = h.wait_for_turns(session.id, 1);
    assert!(done.approvals.is_empty());
    assert!(!offered_tools(&launches(&session)[0]).contains(&"Bash".to_owned()));
    let worktree = PathBuf::from(h.detail(stream).environment.unwrap().environment.path);
    assert!(!worktree.join("ran.txt").exists());

    // Ordinary sessions run commands with the person's approval, sandbox or not.
    let ordinary = h.start_headless(stream, "reply hi").unwrap();
    assert_eq!(h.headless(ordinary.id).commands, SessionCommands::Available);
}

#[test]
fn claude_permissions_wait_for_a_person_and_execute_only_when_approved() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Permissions");
    let command = "touch approved.txt";
    let session = h.start_headless(stream, &format!("ask {command}")).unwrap();
    let waiting = h.wait_for_headless_state(session.id, SessionState::WaitingForApproval);
    let approval = waiting.approvals.first().unwrap();
    assert_eq!(approval.request.command.as_deref(), Some(command));
    assert_eq!(approval.status, ApprovalStatus::Pending);
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Approve Claude Code's request"
    );
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    assert!(!Path::new(&worktree).join("approved.txt").exists());
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let done = h.wait_for_turns(session.id, 1);
    assert!(Path::new(&worktree).join("approved.txt").exists());
    assert_eq!(
        done.approvals.first().unwrap().status,
        ApprovalStatus::Accepted
    );
    assert!(transcript(&done).contains(&format!("command (completed): {command}")));
    let duplicate = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap_err();
    assert!(duplicate.to_string().contains("already answered"));

    let _sent = h.follow_up(session.id, "ask touch declined.txt").unwrap();
    let waiting = h.wait_for_headless_state(session.id, SessionState::WaitingForApproval);
    let approval = waiting
        .approvals
        .iter()
        .find(|a| a.status == ApprovalStatus::Pending)
        .unwrap();
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    let done = h.wait_for_turns(session.id, 2);
    assert!(!Path::new(&worktree).join("declined.txt").exists());
    assert!(transcript(&done).contains(&"command (declined): touch declined.txt".to_owned()));
    let log = h.core.action_log(20).unwrap();
    assert_eq!(
        log.iter()
            .filter(|r| r.kind == "resolve_approval" && r.status == ActionStatus::Succeeded)
            .count(),
        2
    );
    let events = h.detail(stream).events;
    assert_eq!(
        events
            .iter()
            .filter(|e| e.payload.kind() == "approval_requested")
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e.payload.kind() == "approval_resolved")
            .count(),
        2
    );
}

#[test]
fn claude_questions_use_the_question_form_and_answer_in_claudes_format() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Questions");
    let session = h.start_headless(stream, "question").unwrap();
    let waiting = h.wait_for_headless_state(session.id, SessionState::WaitingForInput);
    let question = waiting.approvals.first().unwrap();
    assert_eq!(question.kind, ApprovalKind::Question);
    let questions = &question.request.questions;
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].id, "Which color do you prefer?");
    assert_eq!(questions[0].header, "Color");
    assert!(questions[0].is_other);
    assert!(!questions[0].multi_select);
    assert_eq!(
        questions[0]
            .options
            .as_ref()
            .unwrap()
            .iter()
            .map(|option| option.label.as_str())
            .collect::<Vec<_>>(),
        ["Red", "Blue"]
    );
    assert!(questions[1].multi_select);
    let refused = h
        .dispatch(Action::ResolveApproval {
            approval_id: question.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap_err();
    assert!(refused.to_string().contains("question form"));
    let _answered = h
        .dispatch(Action::AnswerSessionQuestion {
            approval_id: question.id,
            answers: std::collections::BTreeMap::from([
                (
                    "Which color do you prefer?".to_owned(),
                    vec!["Blue".to_owned()],
                ),
                (
                    "Which toppings?".to_owned(),
                    vec!["Cheese".to_owned(), "Olives".to_owned()],
                ),
            ]),
        })
        .unwrap();
    let done = h.wait_for_turns(session.id, 1);
    assert_eq!(
        done.approvals.first().unwrap().status,
        ApprovalStatus::Accepted
    );
    let response: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            fake_state_dir("mergetray-fake-claude")
                .join(format!("{}.permission.json", session.provider_thread_id)),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(response["behavior"], "allow");
    assert_eq!(
        response["updatedInput"]["answers"],
        serde_json::json!({
            "Which color do you prefer?": "Blue",
            "Which toppings?": "Cheese, Olives",
        })
    );
    assert!(
        transcript(&done)
            .iter()
            .any(|line| line.contains("Which color do you prefer?\"=\"Blue\""))
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].kind,
        "answer_session_question"
    );
}

#[test]
fn failed_turns_and_crashes_are_reported_and_the_next_turn_recovers() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Fragile");
    let session = h.start_headless(stream, "fail").unwrap();
    let failed = h.wait_for_turns(session.id, 1);
    assert_eq!(failed.summary.session.state, SessionState::Failed);
    assert_eq!(
        failed.summary.session.state_detail.as_deref(),
        Some("API Error: 529 overloaded")
    );
    let turn = failed.turns.first().unwrap();
    assert_eq!(turn.status, TurnStatus::Failed);
    assert_eq!(turn.error.as_deref(), Some("API Error: 529 overloaded"));

    // The process is still up; the next turn uses it.
    let _sent = h.follow_up(session.id, "crash").unwrap();
    let crashed = h.wait_for_turns(session.id, 2);
    assert_eq!(crashed.summary.session.state, SessionState::Failed);
    let detail = crashed.summary.session.state_detail.clone().unwrap();
    assert_eq!(detail, "Claude Code stopped: fake claude crashed");
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| event.payload.kind() == "session_failed")
    );
    // The pending command is retained as failed, not left running.
    assert!(transcript(&crashed).contains(&"command (failed): make".to_owned()));

    let _sent = h.follow_up(session.id, "reply back").unwrap();
    let recovered = h.wait_for_turns(session.id, 3);
    assert_eq!(recovered.summary.session.state, SessionState::Idle);
    assert_eq!(launches(&session).len(), 2, "a new process resumed it");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies structured review results across completion, failure, and follow-up turns"
)]
fn structured_claude_results_use_only_terminal_output_and_follow_ups_are_unconstrained() {
    use super::tasks::{result_schema, save_typed};
    use mergetray_core::sessions::TaskResultStatus::{Invalid, Unsuccessful, Valid};
    use serde_json::json;
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Structured Claude");
    let local = h
        .core
        .task_catalog()
        .unwrap()
        .definitions
        .into_iter()
        .find(|task| task.name == "Review local work")
        .unwrap();
    let mut local = local;
    for (output, status, expected) in [
        (Some(json!({"ok": true})), "completed", Valid),
        (Some(json!(r#"{"ok":true}"#)), "completed", Invalid),
        (Some(json!({"ok": "yes"})), "completed", Invalid),
        (None, "completed", Invalid),
        (Some(json!({"ok": true})), "failed", Unsuccessful),
        (Some(json!({"ok": true})), "hang", Unsuccessful),
    ] {
        // Use the built-in local task so this exercises the public task launch path.
        let mut script = json!({"schema": result_schema(), "status": status});
        if let Some(output) = &output {
            script["output"] = output.clone();
        }
        local = save_typed(
            &h,
            Some(&local),
            format!(
                "structured {}",
                serde_json::to_string_pretty(&script).unwrap()
            ),
            Some(result_schema()),
        );
        let ActionOutcome::SessionStarted { session, .. } = h
            .dispatch(Action::StartLocalReview {
                stream_id: stream,
                provider: SessionProvider::ClaudeCode,
                model: None,
                effort: None,
                approval_level: None,
            })
            .unwrap()
        else {
            panic!("expected a session")
        };
        if status == "hang" {
            wait_until("commentary before interruption", || {
                h.headless(session.id)
                    .items
                    .iter()
                    .any(|record| matches!(record.item, SessionItem::AgentMessage { .. }))
            });
            let _stopped = h
                .dispatch(Action::InterruptSession {
                    session_id: session.id,
                })
                .unwrap();
        }
        let detail = h.wait_for_turns(session.id, 1);
        let result = detail.task_result.unwrap();
        assert_eq!(result.status, expected, "{result:?}");
        assert_eq!(
            result.turn_id.as_deref(),
            Some(detail.turns[0].turn_id.as_str())
        );
        assert_eq!(
            result.value,
            (expected == Valid).then(|| json!({"ok": true}))
        );
        assert_eq!(
            result.output,
            if status == "completed" {
                output.map(|value| value.to_string())
            } else {
                None
            }
        );
        assert_eq!(result.error.is_some(), expected != Valid);
        for turns in [2, 3] {
            let _sent = h
                .dispatch(Action::SendFollowUp {
                    approval_level: None,
                    session_id: session.id,
                    text: "reply ordinary".to_owned(),
                    spoken: false,
                    files: vec![],
                    model: None,
                    effort: None,
                })
                .unwrap();
            let follow_up = h.wait_for_turns(session.id, turns);
            assert_eq!(follow_up.summary.session.state, SessionState::Idle);
            assert_eq!(follow_up.task_result, Some(result.clone()));
        }
        let launched = launches(&session);
        assert_eq!(
            launched.len(),
            2,
            "only the first follow-up needs a new process"
        );
        assert!(!launched[1].contains(&"--json-schema".to_owned()));
    }
}

#[test]
fn idle_claude_process_is_reaped_after_timeout_and_resumes_on_follow_up() {
    use mergetray_core::sessions::HEADLESS_IDLE_TIMEOUT_MILLIS;

    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Idle Claude");
    let session = h.start_headless(stream, "reply one").unwrap();
    let _first = h.wait_for_turns(session.id, 1);

    // Just before the timeout, the process stays warm and serves the follow-up directly.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS - 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let _sent = h.follow_up(session.id, "suggest Run tests next").unwrap();
    let second = h.wait_for_turns(session.id, 2);
    assert_eq!(launches(&session).len(), 1);
    wait_until("Claude prompt suggestion", || {
        h.headless(session.id).suggestion.is_some()
    });
    assert_eq!(
        second.summary.session.state,
        SessionState::Idle,
        "turn finished"
    );

    // Once idle for the timeout, the process is reaped without ending or failing the session.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    assert_eq!(h.core.reap_idle_headless_processes(), 1);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    let after_reap = h.headless(session.id);
    assert_eq!(after_reap.summary.session.state, SessionState::Idle);
    assert!(after_reap.summary.session.ended_at.is_none());
    assert_eq!(
        after_reap
            .suggestion
            .as_ref()
            .map(|suggestion| suggestion.text.as_str()),
        Some("Run tests next"),
        "reaping an idle process keeps its composer suggestion"
    );

    // The next follow-up resumes transparently in a new process.
    let _sent = h.follow_up(session.id, "reply three").unwrap();
    let third = h.wait_for_turns(session.id, 3);
    assert_eq!(third.summary.session.state, SessionState::Idle);
    assert!(third.summary.session.ended_at.is_none());
    let launched = launches(&session);
    assert_eq!(launched.len(), 2);
    let resume = launched.last().unwrap().join(" ");
    assert!(
        resume.contains(&format!("--resume {}", session.provider_thread_id)),
        "{resume}"
    );
    assert_eq!(
        transcript(&third),
        [
            "user: reply one",
            "answer: one",
            "user: suggest Run tests next",
            "answer: Done",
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
fn active_waiting_and_queued_claude_sessions_are_not_reaped_while_failed_idle_is() {
    use mergetray_core::sessions::HEADLESS_IDLE_TIMEOUT_MILLIS;

    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Guarded Claude");
    let session = h.start_headless(stream, "ask touch guarded.txt").unwrap();
    let waiting = h.wait_for_headless_state(session.id, SessionState::WaitingForApproval);
    let approval = waiting.approvals.first().unwrap();

    // Waiting for approval is active and must never be reaped.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS * 2);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);

    // Queue a message while the turn is active, then let the turn finish.
    let _queued = h
        .dispatch(Action::QueueSessionMessage {
            session_id: session.id,
            text: "reply from queue".to_owned(),
            files: Vec::new(),
        })
        .unwrap();
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let idle_with_queue = h.wait_for_turns(session.id, 1);
    assert_eq!(idle_with_queue.summary.session.state, SessionState::Idle);
    assert_eq!(idle_with_queue.queued_messages.len(), 1);

    // A runnable queued message keeps the warm process until it is sent or cancelled.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS * 2);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    assert_eq!(launches(&session).len(), 1);

    // Send the queued message on the warm process, then fail a turn without crashing.
    let _pass = h.core.run_workflows();
    let _after_queued = h.wait_for_turns(session.id, 2);
    assert_eq!(launches(&session).len(), 1);

    let _sent = h.follow_up(session.id, "fail").unwrap();
    let failed = h.wait_for_turns(session.id, 3);
    assert_eq!(failed.summary.session.state, SessionState::Failed);

    // A failed (non-active) session's still-alive process IS reaped after the timeout.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    assert_eq!(h.core.reap_idle_headless_processes(), 1);
}

#[test]
fn claude_monitor_keeps_process_warm_and_records_autonomous_turn() {
    use mergetray_core::sessions::{HEADLESS_IDLE_TIMEOUT_MILLIS, SessionEvent};

    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Monitor Claude");
    let gate = h.worktrees.path().join("monitor-ready");
    let session = h
        .start_headless(stream, &format!("monitor {}", gate.display()))
        .unwrap();
    let first = h.wait_for_turns(session.id, 1);
    assert_eq!(first.summary.session.state, SessionState::Idle);
    assert!(transcript(&first).contains(&"answer: Watching the deploy".to_owned()));

    // An active Monitor keeps the process warm past the idle timeout.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS * 2);
    assert_eq!(h.core.reap_idle_headless_processes(), 0);
    assert_eq!(launches(&session).len(), 1);

    // Let the monitor fire an autonomous turn and verify it is fully recorded.
    std::fs::write(&gate, "go").unwrap();
    let second = h.wait_for_turns(session.id, 2);
    assert_eq!(second.summary.session.state, SessionState::Idle);
    assert_eq!(second.turns.len(), 2);
    assert_eq!(second.turns[1].status, TurnStatus::Completed);
    let second_turn_id = &second.turns[1].turn_id;
    let second_lines: Vec<String> = transcript(&SessionDetail {
        items: second
            .items
            .iter()
            .filter(|record| &record.turn_id == second_turn_id)
            .cloned()
            .collect(),
        ..second.clone()
    });
    assert_eq!(
        second_lines,
        [
            "agent: Checking the deploy directly.",
            "command (completed): echo deployed",
            "answer: Both deploys succeeded.",
        ]
    );
    assert_eq!(
        second.summary.last_message.as_deref(),
        Some("Both deploys succeeded.")
    );
    let events = h.detail(stream).events;
    let count_kind = |kind: &str| events.iter().filter(|e| e.payload.kind() == kind).count();
    assert_eq!(count_kind("session_turn_started"), 2);
    assert_eq!(count_kind("session_turn_finished"), 2);
    let metrics = metrics::metrics(&h, 7, None);
    assert_eq!(metrics.current.turns_finished, 2);
    let tokens = metrics.current.tokens;
    assert_eq!(
        (tokens.input, tokens.cached_input, tokens.output),
        (2000, 1200, 80)
    );

    // No streaming text from the autonomous turn remains buffered or leaks into a follow-up.
    let live_events = Arc::new(Mutex::new(Vec::<SessionEvent>::new()));
    let capture = Arc::clone(&live_events);
    let token = h
        .core
        .attach_session(
            session.id,
            Arc::new(move |event| {
                capture.lock().unwrap().push(event);
                Ok(())
            }),
        )
        .unwrap();
    assert_eq!(
        live_events.lock().unwrap().first(),
        Some(&SessionEvent::Snapshot {
            streaming: Vec::new()
        })
    );
    let _sent = h.follow_up(session.id, "reply Follow-up works").unwrap();
    let third = h.wait_for_turns(session.id, 3);
    assert_eq!(third.summary.session.state, SessionState::Idle);
    assert_eq!(
        third.summary.last_message.as_deref(),
        Some("Follow-up works")
    );
    assert_eq!(launches(&session).len(), 1, "still the same warm process");
    let _detached = h.core.detach_session(session.id, token);

    // Once the monitor finished (background tasks == 0), idle reaping works normally again.
    h.clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    assert_eq!(h.core.reap_idle_headless_processes(), 1);
}

#[test]
fn claude_autonomous_turn_can_request_approval() {
    let h = harness();
    let (_fixture, stream) = headless_stream(&h, "Monitor Approval");
    let gate = h.worktrees.path().join("monitor-ask-ready");
    let session = h
        .start_headless(stream, &format!("monitor-ask {}", gate.display()))
        .unwrap();
    let _first = h.wait_for_turns(session.id, 1);

    std::fs::write(&gate, "go").unwrap();
    let waiting = h.wait_for_headless_state(session.id, SessionState::WaitingForApproval);
    let approval = waiting
        .approvals
        .iter()
        .find(|approval| approval.status == ApprovalStatus::Pending)
        .unwrap();
    assert_eq!(
        approval.request.command.as_deref(),
        Some("touch autonomous.txt")
    );

    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id: approval.id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let second = h.wait_for_turns(session.id, 2);
    assert_eq!(second.summary.session.state, SessionState::Idle);
    let worktree = h.detail(stream).environment.unwrap().environment.path;
    assert!(Path::new(&worktree).join("autonomous.txt").exists());
    assert!(transcript(&second).contains(&"command (completed): touch autonomous.txt".to_owned()));
}
