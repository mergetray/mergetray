//! Planning offers Build it and Plan, and nothing else. Plan writes the plan
//! into the context doc and leaves the stream at Planning.

use mergetray_core::readiness::{CallToAction, RuleId};
use mergetray_core::sessions::{SessionItem, SessionProvider, SessionState};
use mergetray_core::stream_workflow::{StreamWorkflowStage, StreamWorkflowTemplate};

use super::*;

/// A button's name, starred when it's the main one.
fn named(primary: bool, name: &str) -> String {
    if primary {
        format!("*{name}")
    } else {
        name.to_owned()
    }
}

/// The header's buttons.
fn header(h: &Harness, stream: StreamId) -> Vec<String> {
    h.detail(stream)
        .summary
        .readiness
        .actions
        .iter()
        .filter_map(|step| match &step.action {
            CallToAction::RunAction { name, .. } => Some(named(step.primary, name)),
            _ => None,
        })
        .collect()
}

/// The Workflow panel's buttons.
fn panel(h: &Harness, stream: StreamId) -> Vec<String> {
    h.detail(stream)
        .attached_workflow
        .actions
        .iter()
        .map(|action| named(action.primary, &action.label))
        .collect()
}

/// Planning from the session composer, as an Issue's first message does.
fn plan(_h: &Harness, stream: StreamId) -> Action {
    Action::StartPlanning {
        approval_level: None,
        stream_id: stream,
        provider: SessionProvider::Codex,
        model: None,
        effort: None,
        prompt: String::new(),
        files: Vec::new(),
    }
}

fn cursor(h: &Harness, stream: StreamId) -> Option<String> {
    h.detail(stream).attached_workflow.run.unwrap().cursor
}

#[test]
fn planning_offers_build_it_and_planning_stays_at_planning() {
    let h = harness();
    let fixture = h.register_clone("planning-buttons");
    let stream = h.create("Planned", Some(fixture.repository), None);
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));
    assert_eq!(h.detail(stream).summary.readiness.rule, RuleId::Planning);
    // A title is context: Build it, and planning goes on in the composer.
    assert_eq!(header(&h, stream), ["*Build it"]);
    assert_eq!(panel(&h, stream), ["*Build it"]);

    let action = plan(&h, stream);
    assert!(matches!(action, Action::StartPlanning { .. }));
    let ActionOutcome::SessionStarted { session, .. } = h.dispatch(action).unwrap() else {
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
    assert!(prompt.contains("context doc"), "{prompt}");
    assert!(prompt.contains("edit_context"), "{prompt}");
    assert!(prompt.contains("Don't edit"), "{prompt}");

    // The plan is in; the run waits at Planning, and Build it leads. Planning
    // goes on in the composer, so there's no Plan button.
    let _read = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    let _pass = h.core.run_workflows();
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));
    assert_eq!(
        h.detail(stream).stream_workflow.current,
        Some(StreamWorkflowStage::Planning)
    );
    assert_eq!(header(&h, stream), ["*Build it"]);
    assert_eq!(panel(&h, stream), ["*Build it"]);

    // Even if the planning agent edits a file, it's still Planning.
    let _edited = h.follow_up(session.id, "edit plan.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _pass = h.core.run_workflows();
    assert_eq!(cursor(&h, stream).as_deref(), Some("planning"));
}

#[test]
fn a_stream_is_in_planning_until_someone_builds_it() {
    let h = harness();
    let fixture = h.register_clone("buckets");
    let stream = h.create("Planned", Some(fixture.repository), None);
    assert!(h.detail(stream).summary.status.planning);
    assert!(
        h.core
            .list_streams()
            .unwrap()
            .iter()
            .any(|s| s.stream.id == stream && s.status.planning)
    );

    // Build it moves it to Delivery.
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
        panic!("Expected a building session");
    };
    assert!(!h.detail(stream).summary.status.planning);
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert!(!h.detail(stream).summary.status.planning);
}

/// Leaves the stream at Findings, as the retired Findings only decision did.
/// Nothing offers that decision now, so it's written directly.
fn strand_at_findings(database: &Path, stream: StreamId) {
    let conn = rusqlite::Connection::open(database).unwrap();
    let updated = conn
        .execute(
            "UPDATE stream_workflows SET template = 'deliver', stage = 'findings', head = NULL
             WHERE stream_id = ?1",
            rusqlite::params![stream],
        )
        .unwrap();
    assert_eq!(updated, 1);
}

#[test]
fn planning_with_findings_offers_only_implement_as_a_decision() {
    let h = harness();
    let fixture = h.register_clone("planning-decisions");
    let stream = h.create("Researched", Some(fixture.repository), None);

    // An agent wrote something, which used to offer Findings as well.
    let (session, _) = h.start_session(stream, "reply What I found").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _read = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    let workflow = h.detail(stream).stream_workflow;
    assert_eq!(workflow.current, Some(StreamWorkflowStage::Planning));
    assert_eq!(workflow.decisions, [StreamWorkflowStage::Implement]);

    // Findings can't be chosen, so nothing strands the stream there.
    let refused = h.dispatch(Action::SetStreamWorkflow {
        stream_id: stream,
        template: StreamWorkflowTemplate::Deliver,
        stage: StreamWorkflowStage::Findings,
        expected_stage: Some(StreamWorkflowStage::Planning),
        expected_head: None,
    });
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(
        h.detail(stream).stream_workflow.current,
        Some(StreamWorkflowStage::Planning)
    );
    assert_eq!(header(&h, stream), ["*Build it"]);
}

#[test]
fn a_findings_stream_goes_back_to_planning_when_a_workflow_is_chosen_again() {
    let mut h = harness();
    let database = h.worktrees.path().join("findings-again.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("findings-again");
    let stream = h.create("Stranded", Some(fixture.repository), None);
    let manual = h.detail(stream).attached_workflow.manual_workflow;

    // A stream left at Findings by the old Findings only button, after an
    // agent wrote something.
    let (session, _) = h.start_session(stream, "reply What I found").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _read = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    strand_at_findings(&database, stream);
    let _pass = h.core.run_workflows();
    reattached_at_planning(&h, stream, manual);
}

#[test]
fn a_findings_stream_whose_run_ended_goes_back_to_planning_not_merged() {
    use mergetray_core::workflows::attached::{StreamRunChoice, StreamRunState};
    let mut h = harness();
    let database = h.worktrees.path().join("findings-ended.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("findings-ended");
    let stream = h.create("Ended", Some(fixture.repository), None);
    let manual = h.detail(stream).attached_workflow.manual_workflow;
    let (session, _) = h.start_session(stream, "reply What I found").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _read = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();

    // The run ends, as Findings only used to end it, with nothing merged.
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let _moved = h
        .dispatch(Action::ContinueStreamRun {
            run_id: run.id,
            visit: run.visit,
            choice: StreamRunChoice::Move {
                node_id: "merged".to_owned(),
                agent: None,
                start: false,
            },
        })
        .unwrap();
    let waiting = h.detail(stream).attached_workflow.run.unwrap();
    let _ended = h
        .dispatch(Action::ContinueStreamRun {
            run_id: waiting.id,
            visit: waiting.visit,
            choice: StreamRunChoice::Start { agent: None },
        })
        .unwrap();
    let _pass = h.core.run_workflows();
    let ended = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(
        ended.state(),
        StreamRunState::Finished,
        "{:?}",
        ended.detail()
    );
    strand_at_findings(&database, stream);

    reattached_at_planning(&h, stream, manual);
}

fn reattached_at_planning(h: &Harness, stream: StreamId, manual: WorkflowId) {
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id: manual,
        })
        .unwrap();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(run.cursor.as_deref(), Some("planning"));
    assert_eq!(
        h.detail(stream).stream_workflow.instance.unwrap().stage,
        StreamWorkflowStage::Planning
    );
    assert_eq!(header(h, stream), ["*Build it"]);
    assert_eq!(panel(h, stream), ["*Build it"]);
}
