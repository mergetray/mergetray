//! A stream's kind: Delivery builds, Issue plans. A new stream is an Issue
//! unless it comes from a linked GitHub issue or sits under an Issue;
//! Delivery → Issue is refused once the stream has work to ship.
//! An Issue stays in Planning: nothing builds it, and its Delivery
//! sub-streams do the building.

use mergetray_core::domain::StreamKind;
use mergetray_core::readiness::CallToAction;
use mergetray_core::sessions::{SessionItem, SessionProvider, SessionState};
use mergetray_core::stream_workflow::StreamWorkflowStage;
use mergetray_core::workflows::attached::StreamRunState;

use super::*;

fn set_kind(h: &Harness, stream_id: StreamId, kind: StreamKind) -> Result<Stream, CoreError> {
    match h.dispatch(Action::SetStreamKind { stream_id, kind })? {
        ActionOutcome::StreamKindSet { stream } => Ok(stream),
        other => panic!("unexpected {other:?}"),
    }
}

fn kind_changes(h: &Harness, stream: StreamId) -> Vec<(StreamKind, StreamKind)> {
    h.detail(stream)
        .events
        .into_iter()
        .filter_map(|event| match event.payload {
            EventPayload::StreamKindChanged { from, to } => Some((from, to)),
            _ => None,
        })
        .collect()
}

fn create_default(h: &Harness, title: &str, parent_id: Option<StreamId>) -> Stream {
    match h
        .dispatch(Action::CreateStream {
            title: title.to_owned(),
            intent: String::new(),
            repository_id: None,
            parent_id,
            source: None,
            local_checkout: false,
            kind: None,
        })
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn a_new_stream_is_an_issue_unless_it_sits_under_one() {
    let h = harness();
    let issue = create_default(&h, "Plan the importer", None);
    assert_eq!(issue.kind, StreamKind::Issue);
    assert_eq!(h.detail(issue.id).summary.stream.kind, StreamKind::Issue);
    assert_eq!(stage(&h, issue.id), Some(StreamWorkflowStage::Planning));

    // A sub-stream of an Issue delivers it.
    let delivery = create_default(&h, "Parse large files", Some(issue.id));
    assert_eq!(delivery.kind, StreamKind::Delivery);

    // Under a Delivery stream, a new stream plans first again.
    let nested = create_default(&h, "Follow-up", Some(delivery.id));
    assert_eq!(nested.kind, StreamKind::Issue);

    // Asking for a kind wins over the default.
    let ActionOutcome::StreamCreated { stream: asked } = h
        .dispatch(Action::CreateStream {
            title: "Quick fix".to_owned(),
            intent: String::new(),
            repository_id: None,
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: Some(StreamKind::Delivery),
        })
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    assert_eq!(asked.kind, StreamKind::Delivery);
}

#[test]
fn a_stream_switches_kind_both_ways_until_it_has_work() {
    let h = harness();
    let fixture = h.register_clone("kinds");
    let stream = h.create("Plan the importer", Some(fixture.repository), None);
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);

    let issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    assert_eq!(issue.kind, StreamKind::Issue);
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Issue);

    // Setting the kind it already has changes nothing and records nothing.
    let _same = set_kind(&h, stream, StreamKind::Issue).unwrap();
    assert_eq!(
        kind_changes(&h, stream),
        [(StreamKind::Delivery, StreamKind::Issue)]
    );

    let delivery = set_kind(&h, stream, StreamKind::Delivery).unwrap();
    assert_eq!(delivery.kind, StreamKind::Delivery);
    assert_eq!(kind_changes(&h, stream).len(), 2);

    let logged = h.log("set_stream_kind");
    assert_eq!(logged.len(), 3);
    assert!(
        logged
            .iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );
}

#[test]
fn delivery_with_commits_ahead_of_its_base_cannot_become_an_issue() {
    let h = harness();
    let fixture = h.register_clone("kinds-commits");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();

    // A worktree alone isn't work to ship.
    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    let _back = set_kind(&h, stream, StreamKind::Delivery).unwrap();

    let _tip = commit(Path::new(&environment.path), "work in progress");
    let error = ApiError::from(set_kind(&h, stream, StreamKind::Issue).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(
        error.message.contains("1 commit ahead"),
        "{}",
        error.message
    );
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);
    let logged = h.log("set_stream_kind");
    assert_eq!(logged.len(), 3);
    assert_eq!(
        logged
            .iter()
            .filter(|record| record.status == ActionStatus::Failed)
            .count(),
        1
    );
}

#[test]
fn delivery_with_a_pull_request_cannot_become_an_issue() {
    let h = harness();
    let fixture = h.register_clone("kinds-pr");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let number = h
        .github
        .add_pull_request(&environment.branch, "main", "Ship it", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(number),
        })
        .unwrap();

    let error = ApiError::from(set_kind(&h, stream, StreamKind::Issue).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(error.message.contains("pull request"), "{}", error.message);
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);
}

#[test]
fn delivery_with_uncommitted_changes_cannot_become_an_issue() {
    let h = harness();
    let fixture = h.register_clone("kinds-dirty");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    std::fs::write(Path::new(&environment.path).join("draft.txt"), "half done").unwrap();

    let error = ApiError::from(set_kind(&h, stream, StreamKind::Issue).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(
        error.message.contains("uncommitted changes"),
        "{}",
        error.message
    );
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);
}

#[test]
fn delivery_cannot_become_an_issue_while_a_session_is_working() {
    let h = harness();
    let fixture = h.register_clone("kinds-working");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let before = stage(&h, stream);

    let error = ApiError::from(set_kind(&h, stream, StreamKind::Issue).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(error.message.contains("building"), "{}", error.message);
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);
    assert_eq!(stage(&h, stream), before);
    assert!(kind_changes(&h, stream).is_empty());
}

#[test]
fn a_stream_from_a_linked_github_issue_is_delivery() {
    let h = harness();
    let fixture = h.register_clone("kinds-issue");
    h.github.add_issue(&issue(7), "Broken import");
    let ActionOutcome::StreamCreated { stream } = h
        .dispatch(Action::CreateStream {
            title: String::new(),
            intent: String::new(),
            repository_id: Some(fixture.repository),
            parent_id: None,
            source: Some(SourceInput::GithubIssue { issue: issue(7) }),
            local_checkout: false,
            kind: None,
        })
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    assert_eq!(stream.origin, StreamOrigin::Issue);
    assert_eq!(stream.kind, StreamKind::Delivery);
}

#[test]
fn linking_a_github_issue_makes_an_issue_stream_delivery() {
    let h = harness();
    h.github.add_issue(&issue(8), "Slow export");
    let stream = create_default(&h, "Untitled", None);
    assert_eq!(stream.kind, StreamKind::Issue);

    let ActionOutcome::SourceLinked { stream: linked, .. } = h
        .dispatch(Action::LinkSource {
            stream_id: stream.id,
            source: SourceInput::GithubIssue { issue: issue(8) },
        })
        .unwrap()
    else {
        panic!("expected SourceLinked");
    };
    // The issue is already written on GitHub; this stream delivers it.
    assert_eq!(linked.kind, StreamKind::Delivery);
    assert_eq!(
        h.detail(stream.id).summary.stream.kind,
        StreamKind::Delivery
    );
    assert_eq!(
        kind_changes(&h, stream.id),
        [(StreamKind::Issue, StreamKind::Delivery)]
    );
}

#[test]
fn planning_from_the_composer_sends_the_persons_message_with_planning_instructions() {
    let h = harness();
    let fixture = h.register_clone("kinds-plan");
    let stream = h.create("Importer", Some(fixture.repository), None);
    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: "reply Imports fail on large files".to_owned(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("Plan starts a session");
    };
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .find_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        prompt.starts_with("reply Imports fail on large files"),
        "{prompt}"
    );
    assert!(prompt.contains("edit_context"), "{prompt}");
    assert!(prompt.contains("Don't edit"), "{prompt}");
    assert!(!prompt.contains("Work on Importer"), "{prompt}");
}

const ISSUES_PLAN: &str = "Issue streams plan; create a Delivery sub-stream to build";

fn stage(h: &Harness, stream: StreamId) -> Option<StreamWorkflowStage> {
    h.detail(stream).stream_workflow.current
}

fn issue_stream(h: &Harness, name: &str) -> (CloneFixture, StreamId) {
    let fixture = h.register_clone(name);
    let stream = h.create("Importer", Some(fixture.repository), None);
    let _issue = set_kind(h, stream, StreamKind::Issue).unwrap();
    (fixture, stream)
}

#[test]
fn an_agent_cannot_start_building_an_issue() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-start-building");
    let (session, _) = h.start_session(stream, "reply Looking").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let error = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::StartBuilding { stream_id: stream },
        )
        .unwrap_err();
    assert!(error.to_string().contains(ISSUES_PLAN), "{error}");
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(run.cursor.as_deref(), Some("planning"));
    let record = h.log("start_building").remove(0);
    assert_eq!(record.status, ActionStatus::Failed);
}

#[test]
fn a_code_change_leaves_an_issue_in_planning() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-code-change");
    let (session, _) = h.start_session(stream, "edit notes.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(run.cursor.as_deref(), Some("planning"));
}

#[test]
fn build_it_is_refused_on_an_issue_without_starting_a_session() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-build-it");
    let build = Action::StartStreamWork {
        stream_id: stream,
        provider: SessionProvider::Codex,
        rows: 0,
        cols: 0,
        model: None,
        effort: None,
        approval_level: None,
    };
    let error = ApiError::from(h.dispatch(build.clone()).unwrap_err());
    assert_eq!(error.message, ISSUES_PLAN);
    assert!(h.detail(stream).sessions.is_empty());
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
    assert_eq!(h.log("start_stream_work")[0].status, ActionStatus::Failed);

    // Choosing Build in the Workflow tab is refused the same way.
    let error = ApiError::from(
        h.dispatch(Action::SetStreamWorkflow {
            stream_id: stream,
            template: mergetray_core::stream_workflow::StreamWorkflowTemplate::Deliver,
            stage: StreamWorkflowStage::Implement,
            expected_stage: Some(StreamWorkflowStage::Planning),
            expected_head: None,
        })
        .unwrap_err(),
    );
    assert_eq!(error.message, ISSUES_PLAN);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));

    // As a Delivery stream again, it builds.
    let _delivery = set_kind(&h, stream, StreamKind::Delivery).unwrap();
    let started = h.dispatch(build).unwrap();
    assert!(
        matches!(started, ActionOutcome::SessionStarted { .. }),
        "{started:?}"
    );
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));
}

#[test]
fn becoming_an_issue_returns_the_stream_to_planning() {
    let h = harness();
    let fixture = h.register_clone("issue-replan");
    let stream = h.create("Importer", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Building it").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _built = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::StartBuilding { stream_id: stream },
        )
        .unwrap();
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Implement));

    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
}

#[test]
fn an_issue_offers_plan_and_a_new_delivery_stream_instead_of_build_it() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-actions");
    let detail = h.detail(stream);
    let labels: Vec<_> = detail
        .attached_workflow
        .actions
        .iter()
        .map(|action| (action.label.as_str(), action.primary))
        .collect();
    assert_eq!(labels, [("Plan", true), ("New delivery stream", false)]);
    assert!(!detail.summary.readiness.actions.iter().any(
        |step| matches!(&step.action, CallToAction::RunAction { name, .. } if name == "Build it")
    ));

    let Some(CallToAction::RunAction { action, .. }) = detail
        .attached_workflow
        .actions
        .iter()
        .find(|action| action.label == "New delivery stream")
        .map(|action| action.action.clone())
    else {
        panic!("New delivery stream runs an action");
    };
    let ActionOutcome::StreamCreated { stream: child } = h.dispatch(*action).unwrap() else {
        panic!("New delivery stream creates a stream");
    };
    assert_eq!(child.parent_id, Some(stream));
    assert_eq!(child.kind, StreamKind::Delivery);
    assert_eq!(child.repository_id, detail.summary.stream.repository_id);
}

#[test]
fn a_new_delivery_stream_under_an_issue_without_a_repository_is_untitled() {
    let h = harness();
    let stream = h.create("Cross-repo plan", None, None);
    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    let ActionOutcome::StreamCreated { stream: child } = h
        .dispatch(Action::CreateStream {
            title: String::new(),
            intent: String::new(),
            repository_id: None,
            parent_id: Some(stream),
            source: None,
            local_checkout: false,
            kind: None,
        })
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    assert_eq!(child.title, mergetray_core::domain::UNTITLED_STREAM);
    assert_eq!(child.parent_id, Some(stream));
}

#[test]
fn a_chat_in_an_issue_is_told_to_plan_not_to_build() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-brief");
    let (chat, _) = h.start_session(stream, "reply Hello").unwrap();
    assert!(
        !chat.brief.contains("call start_building"),
        "{}",
        chat.brief
    );
    assert!(
        chat.brief.contains("This is an Issue stream"),
        "{}",
        chat.brief
    );
    assert!(chat.brief.contains("create_child_stream"), "{}", chat.brief);
    assert!(
        chat.brief
            .contains("Keep the context doc current with edit_context"),
        "{}",
        chat.brief
    );
}

/// Workflow suggestions decides an ordinary session finished a build.
fn finished_build_leaves_an_issue_in_planning(workflow: &str) {
    let h = harness();
    let fixture = h.register_clone("issue-finished-build");
    let stream = h.create("Importer", Some(fixture.repository), None);
    let mut settings = h.core.settings().unwrap();
    settings.workflow_classifier = Some(mergetray_core::settings::WorkflowClassifier {
        provider: SessionProvider::Codex,
        model: Some("fake-fast".to_owned()),
        effort: Some("low".to_owned()),
    });
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let workflow_id = h
        .detail(stream)
        .attached_workflow
        .choices
        .iter()
        .find(|choice| choice.name == workflow)
        .unwrap()
        .workflow_id;
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id,
        })
        .unwrap();
    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    let (session, _) = h
        .start_session(
            stream,
            "reply The requested change is implemented and all checks passed",
        )
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let environment = h.environment(stream);
    std::fs::write(Path::new(&environment.path).join("feature.txt"), "built").unwrap();

    h.core.focus_stream(Some(stream));
    h.core.classify_workflow_turns().unwrap();

    let detail = h.detail(stream);
    assert_eq!(
        detail.stream_workflow.session_activity,
        Some(mergetray_core::stream_workflow::WorkflowSessionActivity::BuildComplete)
    );
    let run = detail.attached_workflow.run.unwrap();
    assert_eq!(run.cursor.as_deref(), Some("planning"));
    assert_eq!(run.state(), StreamRunState::NeedsYou);
    assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
}

#[test]
fn a_finished_build_never_moves_an_issue_to_review() {
    finished_build_leaves_an_issue_in_planning("Manual");
}

#[test]
fn a_finished_build_never_queues_a_review_of_an_issue() {
    finished_build_leaves_an_issue_in_planning("Semi-automatic");
}

#[test]
fn attaching_a_pull_request_makes_an_issue_stream_delivery() {
    for state in [PullRequestState::Open, PullRequestState::Merged] {
        let h = harness();
        let (_fixture, stream) = issue_stream(&h, "issue-attach-pr");
        let environment = h.environment(stream);
        let number = h
            .github
            .add_pull_request(&environment.branch, "main", "Ship it", false);
        h.github
            .update_pull_request(number, |pull| pull.state = state);
        let ActionOutcome::PullRequestRecorded {
            stream: attached, ..
        } = h
            .dispatch(Action::AttachPullRequest {
                stream_id: stream,
                number: Some(number),
            })
            .unwrap()
        else {
            panic!("expected PullRequestRecorded");
        };
        assert_eq!(attached.kind, StreamKind::Delivery);
        assert_eq!(
            kind_changes(&h, stream)
                .iter()
                .filter(|change| **change == (StreamKind::Issue, StreamKind::Delivery))
                .count(),
            1
        );
        let detail = h.detail(stream);
        assert!(
            !detail
                .attached_workflow
                .actions
                .iter()
                .any(|action| action.label == "New delivery stream")
        );
        if state == PullRequestState::Merged {
            assert_eq!(
                detail.summary.readiness.rule,
                mergetray_core::readiness::RuleId::PrMerged
            );
        }
    }
}

#[test]
fn linking_a_tracked_pull_request_makes_an_issue_stream_delivery() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-link-pr");
    let number = h
        .github
        .add_pull_request("elsewhere", "main", "Ship it", false);
    // Sync gives it a stream of its own first.
    let _report = h.core.sync_pull_requests();
    let _linked = h
        .dispatch(Action::LinkPullRequest {
            stream_id: stream,
            number,
        })
        .unwrap();
    assert_eq!(h.detail(stream).summary.stream.kind, StreamKind::Delivery);
}

#[test]
fn agents_create_delivery_streams_they_can_start_later_unless_they_ask_for_an_issue() {
    use super::external_actions::{body, read_thread_token, tool};
    use serde_json::json;

    let h = harness();
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("mcp-kinds");
    let root = h.create("Root", Some(fixture.repository), None);
    let (coordinator, _) = h.start_session(root, "reply Coordinator").unwrap();
    let _idle = h.wait_for_state(coordinator.id, SessionState::Idle);
    let token = read_thread_token(&sessions::thread_start_params(&coordinator));
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server =
        mergetray_core::external_actions::ControlServer::start(Arc::clone(&h.core), socket.clone())
            .unwrap();

    for name in ["create_child_stream", "create_stream"] {
        let created = body(&tool(
            &socket,
            &token,
            name,
            &json!({"title": "API fix", "intent": "Fix it", "repositoryId": fixture.repository}),
        ));
        assert_eq!(created["kind"], "delivery", "{name}: {created}");
        let started = body(&tool(
            &socket,
            &token,
            "start_session",
            &json!({"streamId": created["id"]}),
        ));
        assert!(started["sessionId"].is_string(), "{name}: {started}");

        let issue = body(&tool(
            &socket,
            &token,
            name,
            &json!({"title": "Plan", "intent": "Plan it", "repositoryId": fixture.repository, "kind": "issue"}),
        ));
        assert_eq!(issue["kind"], "issue", "{name}: {issue}");

        // Starting work builds, so this is refused before anything is created.
        let before = h.core.list_streams().unwrap().len();
        let refused = tool(
            &socket,
            &token,
            name,
            &json!({"title": "No", "intent": "No", "repositoryId": fixture.repository, "kind": "issue", "startWork": true}),
        );
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
        assert_eq!(h.core.list_streams().unwrap().len(), before);
    }
}

#[test]
fn becoming_an_issue_saves_planning_when_no_stage_was_saved() {
    let mut h = harness();
    let database = h.worktrees.path().join("issue-no-stage.sqlite");
    tasks::reopen(&mut h, &database);
    let stream = h.create("Importer", None, None);
    let conn = rusqlite::Connection::open(&database).unwrap();
    let _rows = conn
        .execute(
            "DELETE FROM stream_workflows WHERE stream_id = ?1",
            [stream],
        )
        .unwrap();

    let _issue = set_kind(&h, stream, StreamKind::Issue).unwrap();
    let saved: String = conn
        .query_row(
            "SELECT stage FROM stream_workflows WHERE stream_id = ?1",
            [stream],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(saved, "planning");
}

/// The Type can change while a build is still making its worktree or opening
/// its agent, after the first check has passed.
#[test]
fn a_build_that_loses_a_race_with_the_type_never_starts() {
    for provider in [SessionProvider::Codex, SessionProvider::ClaudeCode] {
        let mut h = harness();
        let database = h.worktrees.path().join("issue-race.sqlite");
        tasks::reopen(&mut h, &database);
        let fixture = h.register_clone("issue-race");
        let stream = h.create("Importer", Some(fixture.repository), None);
        let conn = rusqlite::Connection::open(&database).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER race AFTER INSERT ON environments
             BEGIN UPDATE streams SET kind = 'issue' WHERE id = NEW.stream_id; END;",
        )
        .unwrap();

        let error = ApiError::from(
            h.dispatch(Action::StartStreamWork {
                stream_id: stream,
                provider,
                rows: 0,
                cols: 0,
                model: None,
                effort: None,
                approval_level: None,
            })
            .unwrap_err(),
        );
        assert_eq!(error.message, ISSUES_PLAN);
        let detail = h.detail(stream);
        assert_eq!(detail.summary.stream.kind, StreamKind::Issue);
        assert!(detail.sessions.is_empty(), "{:?}", detail.sessions);
        assert_eq!(stage(&h, stream), Some(StreamWorkflowStage::Planning));
        assert_eq!(h.log("start_stream_work")[0].status, ActionStatus::Failed);
    }
}

#[test]
fn a_plan_session_is_marked_in_the_streams_sessions() {
    let h = harness();
    let (_fixture, stream) = issue_stream(&h, "issue-plan-mark");
    let ActionOutcome::SessionStarted { session: plan, .. } = h
        .dispatch(Action::StartPlanning {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            prompt: "reply Planned".to_owned(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("Plan starts a session");
    };
    let _idle = h.wait_for_state(plan.id, SessionState::Idle);
    let (chat, _) = h.start_session(stream, "reply Hello").unwrap();
    let _idle = h.wait_for_state(chat.id, SessionState::Idle);

    let detail = h.detail(stream);
    let planning = |id| {
        detail
            .sessions
            .iter()
            .find(|summary| summary.session.id == id)
            .unwrap()
            .planning
    };
    assert!(planning(plan.id));
    assert!(!planning(chat.id));
    assert!(h.core.session_detail(plan.id).unwrap().summary.planning);
}
