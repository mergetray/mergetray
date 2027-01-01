//! An agent says it's building with `start_building`, which ends Planning and
//! moves an attached run to Build. A code change does the same when the agent
//! didn't call it, with or without an attached run.

use mergetray_core::actions::ActionStatus;
use mergetray_core::events::EventPayload;
use mergetray_core::sessions::{SessionProvider, SessionState};
use mergetray_core::stream_workflow::StreamWorkflowStage;

use super::*;

const PLAN_OR_BUILD: &str = "call start_building before your first edit";
const KEEP_CONTEXT: &str = "Keep the context doc current with edit_context";
const WATCH: &str = "call watch_events on it and end your turn";

fn stage(h: &Harness, stream: StreamId) -> Option<StreamWorkflowStage> {
    h.detail(stream).stream_workflow.current
}

fn cursor(h: &Harness, stream: StreamId) -> Option<String> {
    h.detail(stream).attached_workflow.run.unwrap().cursor
}

fn start_building(
    h: &Harness,
    actor: Actor,
    stream_id: StreamId,
) -> Result<ActionOutcome, CoreError> {
    h.core.dispatch(actor, Action::StartBuilding { stream_id })
}

fn agent(session: &mergetray_core::sessions::Session) -> Actor {
    Actor::Agent {
        session_id: session.id,
    }
}

#[test]
fn start_building_moves_planning_to_build() {
    let h = harness();
    let fixture = h.register_clone("start-building");
    let stream = h.create("Build from chat", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Building it").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));

    let outcome = start_building(&h, agent(&session), stream).unwrap();
    assert!(
        matches!(
            outcome,
            ActionOutcome::BuildingStarted { started: true, .. }
        ),
        "{outcome:?}"
    );
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(run.cursor.as_deref(), Some("build"));
    let build_step = run
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == "build")
        .unwrap();
    assert_eq!(build_step.session_id, Some(session.id));

    let record = h.log("start_building").remove(0);
    assert_eq!(record.status, ActionStatus::Succeeded);
    assert_eq!(record.actor_session_id, Some(session.id));
    assert_eq!(record.stream_id, Some(stream));
    assert!(h.detail(stream).events.iter().any(|event| {
        event.action_id == Some(record.id)
            && matches!(
                event.payload,
                EventPayload::StreamWorkflowChanged {
                    stage: StreamWorkflowStage::Implement,
                    ..
                }
            )
    }));

    // Outside Planning it does nothing, and says so.
    let again = start_building(&h, agent(&session), stream).unwrap();
    assert!(
        matches!(again, ActionOutcome::BuildingStarted { started: false, .. }),
        "{again:?}"
    );
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
    assert_eq!(cursor(&h, stream).as_deref(), Some("build"));
}

#[test]
fn start_building_without_an_attached_run_ends_planning() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    let (session, _) = h.start_session(stream, "reply Building it").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let outcome = start_building(&h, agent(&session), stream).unwrap();
    assert!(
        matches!(
            outcome,
            ActionOutcome::BuildingStarted { started: true, .. }
        ),
        "{outcome:?}"
    );
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
}

#[test]
fn start_building_is_refused_from_a_person_another_stream_and_planning() {
    let h = harness();
    let fixture = h.register_clone("start-building-refused");
    let stream = h.create("Planned", Some(fixture.repository), None);
    let other = h.create("Other", Some(fixture.repository), None);

    let by_person = h.dispatch(Action::StartBuilding { stream_id: stream });
    assert!(by_person.is_err());
    assert_eq!(h.log("start_building")[0].status, ActionStatus::Failed);

    let (elsewhere, _) = h.start_session(other, "reply Other work").unwrap();
    let _idle = h.wait_for_state(elsewhere.id, SessionState::Idle);
    assert!(start_building(&h, agent(&elsewhere), stream).is_err());

    let ActionOutcome::SessionStarted {
        session: planner, ..
    } = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: String::new(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("Plan starts a session");
    };
    let _idle = h.wait_for_state(planner.id, SessionState::Idle);
    let error = start_building(&h, agent(&planner), stream).unwrap_err();
    assert!(error.to_string().contains("Planning"), "{error}");

    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    assert_eq!(stage(&h, other), Some(StreamWorkflowStage::Planning));
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));
}

#[test]
fn a_code_change_without_an_attached_run_ends_planning() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    let (session, _) = h.start_session(stream, "reply Thinking").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));

    let _edited = h.follow_up(session.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
}

#[test]
fn a_code_change_with_a_stopped_run_ends_planning() {
    let h = harness();
    let fixture = h.register_clone("stopped-run-edit");
    let stream = h.create("Stopped", Some(fixture.repository), None);
    let run_id = h.detail(stream).attached_workflow.run.unwrap().id;
    let _stopped = h.dispatch(Action::StopStreamRun { run_id }).unwrap();

    let (session, _) = h.start_session(stream, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
    // The stopped run doesn't move: only a run waiting at Planning does.
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));
}

fn start_planning(h: &Harness, stream_id: StreamId) -> mergetray_core::sessions::Session {
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: String::new(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("Plan starts a session");
    };
    *session
}

#[test]
fn plans_own_session_never_ends_planning_without_a_run() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    assert!(h.detail(stream).attached_workflow.run.is_none());
    let planner = start_planning(&h, stream);
    let _idle = h.wait_for_state(planner.id, SessionState::Idle);

    let error = start_building(&h, agent(&planner), stream).unwrap_err();
    assert!(error.to_string().contains("Planning"), "{error}");

    let _edited = h.follow_up(planner.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(planner.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
}

#[test]
fn a_chat_plan_continued_can_still_build_without_a_run() {
    use mergetray_core::settings::{SessionAction, SessionReuse, Settings};

    let h = harness();
    let _saved = h
        .dispatch(Action::SetSettings {
            settings: Settings {
                session_reuse: vec![SessionReuse {
                    repository_id: None,
                    action: SessionAction::StreamWork,
                }],
                ..h.core.settings().unwrap()
            },
        })
        .unwrap();
    let stream = h.create("Loose folder", None, None);
    let (chat, _) = h.start_session(stream, "reply Hello").unwrap();
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);

    // Plan continues the person's chat instead of starting a session.
    let outcome = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: String::new(),
            files: Vec::new(),
        })
        .unwrap();
    assert!(
        matches!(&outcome, ActionOutcome::SessionUpdated { session, .. } if session.id == chat.id),
        "{outcome:?}"
    );
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));

    // It's still the person's chat, so it can build.
    let started = start_building(&h, agent(&chat), stream).unwrap();
    assert!(
        matches!(
            started,
            ActionOutcome::BuildingStarted { started: true, .. }
        ),
        "{started:?}"
    );
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
}

fn has_pull_request(h: &Harness, name: &str) -> (CloneFixture, StreamId) {
    let fixture = h.register_clone(name);
    let branch = format!("{name}-branch");
    git(&fixture.seed, &["checkout", "-q", "-b", &branch]);
    let _sha = commit(&fixture.seed, "Open PR");
    git(&fixture.seed, &["push", "-q", "origin", &branch]);
    let number = h.github.add_pull_request(&branch, "main", "Open PR", false);
    let _report = h.core.sync_pull_requests();
    let stream = h.create("With a PR", Some(fixture.repository), None);
    let _linked = h
        .dispatch(Action::LinkPullRequest {
            stream_id: stream,
            number,
        })
        .unwrap();
    (fixture, stream)
}

fn ended_planning(h: &Harness, stream: StreamId) -> bool {
    h.detail(stream).events.iter().any(|event| {
        matches!(
            event.payload,
            EventPayload::StreamWorkflowChanged {
                stage: StreamWorkflowStage::Implement,
                ..
            }
        )
    })
}

#[test]
fn a_stream_with_a_pull_request_is_left_alone() {
    let h = harness();
    let (_fixture, stream) = has_pull_request(&h, "pr-guard");
    let (session, _) = h.start_session(stream, "reply Looking").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let outcome = start_building(&h, agent(&session), stream).unwrap();
    assert!(
        matches!(
            outcome,
            ActionOutcome::BuildingStarted { started: false, .. }
        ),
        "{outcome:?}"
    );

    let _edited = h.follow_up(session.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert!(!ended_planning(&h, stream));
}

#[test]
fn start_building_over_mcp_is_only_for_ordinary_sessions() {
    use super::external_actions::{body, mcp_request, read_thread_token, tool};
    use mergetray_core::external_actions::ControlServer;
    use serde_json::json;

    let h = harness();
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let listed = |token: &str| -> Vec<String> {
        mcp_request(
            &socket,
            token,
            &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        )["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["name"].as_str().map(ToOwned::to_owned))
            .collect()
    };

    let stream = h.create("Loose folder", None, None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    assert!(listed(&token).iter().any(|name| name == "start_building"));

    let started = body(&tool(&socket, &token, "start_building", &json!({})));
    assert_eq!(started, json!({ "started": true, "stage": "build" }));
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
    let again = body(&tool(&socket, &token, "start_building", &json!({})));
    assert_eq!(again["started"], false);
    assert!(
        again["detail"]
            .as_str()
            .is_some_and(|detail| detail.starts_with("Nothing changed")),
        "{again}"
    );

    let limited_stream = h.create("Limited", None, None);
    let ActionOutcome::SessionStarted {
        session: limited, ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: limited_stream,
            prompt: "hang".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("WorktreeOnly starts a session");
    };
    let limited_token = read_thread_token(&sessions::thread_start_params(&limited));
    assert!(
        !listed(&limited_token)
            .iter()
            .any(|name| name == "start_building")
    );
    let refused = tool(&socket, &limited_token, "start_building", &json!({}));
    assert_eq!(refused["result"]["isError"], true, "{refused}");

    // A local review runs with ordinary permissions but only reads the change.
    let fixture = h.register_clone("start-building-review");
    let target = h.create("Reviewed", Some(fixture.repository), None);
    let (builder, _) = h.start_session(target, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(builder.id, SessionState::Idle);
    let ActionOutcome::SessionStarted {
        session: reviewer, ..
    } = h
        .dispatch(Action::StartLocalReview {
            stream_id: target,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("Local review starts a session");
    };
    let review_token = read_thread_token(&sessions::thread_start_params(&reviewer));
    assert!(
        !listed(&review_token)
            .iter()
            .any(|name| name == "start_building")
    );
    let refused = tool(&socket, &review_token, "start_building", &json!({}));
    assert_eq!(refused["result"]["isError"], true, "{refused}");
    let direct = start_building(&h, agent(&reviewer), target);
    assert!(direct.is_err(), "{direct:?}");
}

#[test]
fn a_reply_leaves_the_stream_in_planning() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    let (session, _) = h.start_session(stream, "reply Here's a plan").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
}

#[test]
fn ordinary_sessions_decide_and_keep_the_context_current() {
    let h = harness();
    let fixture = h.register_clone("brief-kinds");
    let stream = h.create("Briefed", Some(fixture.repository), None);

    let (chat, _) = h.start_session(stream, "reply Hello").unwrap();
    assert!(chat.brief.contains(PLAN_OR_BUILD), "{}", chat.brief);
    assert!(chat.brief.contains(KEEP_CONTEXT), "{}", chat.brief);
    assert!(chat.brief.contains(WATCH), "{}", chat.brief);
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);

    let ActionOutcome::SessionStarted {
        session: planner, ..
    } = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: String::new(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("Plan starts a session");
    };
    assert!(!planner.brief.contains(PLAN_OR_BUILD), "{}", planner.brief);
    assert!(planner.brief.contains(WATCH), "{}", planner.brief);
    let _idle = h.wait_for_state(planner.id, SessionState::Idle);

    let ActionOutcome::SessionStarted {
        session: builder, ..
    } = h
        .dispatch(Action::StartStreamWork {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("Build it starts a session");
    };
    // The workflow's build step, which a person started.
    assert!(
        matches!(
            builder.task,
            Some(mergetray_core::prompts::AgentTask::AutomationTask {
                person_started_build: true,
                ..
            })
        ),
        "{:?}",
        builder.task
    );
    assert!(!builder.brief.contains(PLAN_OR_BUILD), "{}", builder.brief);
    assert!(builder.brief.contains(KEEP_CONTEXT), "{}", builder.brief);
    // A workflow step can't watch: ending its turn finishes the step.
    assert!(!builder.brief.contains(WATCH), "{}", builder.brief);
    let _idle = h.wait_for_state(builder.id, SessionState::Idle);

    let _edited = h.follow_up(chat.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);
    let ActionOutcome::SessionStarted {
        session: reviewer, ..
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
        panic!("Local review starts a session");
    };
    assert!(
        !reviewer.brief.contains(PLAN_OR_BUILD),
        "{}",
        reviewer.brief
    );
    assert!(!reviewer.brief.contains(KEEP_CONTEXT), "{}", reviewer.brief);
}

#[test]
fn build_it_without_a_workflow_asks_to_keep_the_context_current() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartStreamWork {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("Build it starts a session");
    };
    assert!(session.brief.contains(KEEP_CONTEXT), "{}", session.brief);
    assert!(!session.brief.contains(PLAN_OR_BUILD), "{}", session.brief);
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .find_map(|record| match &record.item {
            mergetray_core::sessions::SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    // The brief says it once; the prompt doesn't repeat it.
    assert!(!prompt.contains(KEEP_CONTEXT), "{prompt}");
}

/// A Build turn opens with tool lookups after reading a file. The stream still
/// says what the agent did last, and an open view hears about it, so it
/// updates without polling.
#[test]
fn a_build_turn_says_what_the_agent_is_doing_and_views_hear_it() {
    use mergetray_core::ChangeNotifier;
    use std::sync::atomic::{AtomicBool, Ordering};
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let notified = Arc::new(AtomicBool::new(false));
    let mut core_deps = deps(github.clone(), clock.clone(), worktrees.path());
    let flag = Arc::clone(&notified);
    core_deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        flag.store(true, Ordering::SeqCst);
    })));
    let h = Harness {
        core: Arc::new(Core::open_in_memory(core_deps).unwrap()),
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    };
    let fixture = h.register_clone("start-building");
    let stream = h.create("Build from chat", Some(fixture.repository), None);
    let session = h
        .start_with(stream, SessionProvider::ClaudeCode, "reply Planned", false)
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _built = start_building(&h, agent(&session), stream).unwrap();
    assert_eq!(cursor(&h, stream).as_deref(), Some("build"));

    let _working = h
        .follow_up(session.id, "tools-hang crates/core/src/readiness.rs")
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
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
    // As the interface does: read the streams again only when told something changed.
    let mut seen = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen != "Build · reading readiness.rs" {
        assert!(
            Instant::now() < deadline,
            "a view never heard what the agent is doing; it last showed {seen:?}, and now {:?}",
            next_action()
        );
        if notified.swap(false, Ordering::SeqCst) {
            seen = next_action();
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
}

/// An in-progress command shows in the working label while it is still
/// running, and notifies open views so they update without waiting for the
/// command to finish.
#[test]
fn an_in_progress_command_shows_while_running_and_notifies_views() {
    use mergetray_core::ChangeNotifier;
    use std::sync::atomic::{AtomicBool, Ordering};
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let notified = Arc::new(AtomicBool::new(false));
    let mut core_deps = deps(github.clone(), clock.clone(), worktrees.path());
    let flag = Arc::clone(&notified);
    core_deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        flag.store(true, Ordering::SeqCst);
    })));
    let h = Harness {
        core: Arc::new(Core::open_in_memory(core_deps).unwrap()),
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    };
    let fixture = h.register_clone("start-building");
    let stream = h.create("Build with live command", Some(fixture.repository), None);
    let session = h
        .start_with(stream, SessionProvider::ClaudeCode, "reply Planned", false)
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _built = start_building(&h, agent(&session), stream).unwrap();
    assert_eq!(cursor(&h, stream).as_deref(), Some("build"));

    let _working = h
        .follow_up(session.id, "command-hang Running the core tests")
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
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
    let mut seen = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while seen != "Build · running the core tests" {
        assert!(
            Instant::now() < deadline,
            "a view never heard the in-progress command; it last showed {seen:?}, and now {:?}",
            next_action()
        );
        if notified.swap(false, Ordering::SeqCst) {
            seen = next_action();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Build · running the core tests"
    );

    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert_ne!(next_action(), "Build · running the core tests");
}
