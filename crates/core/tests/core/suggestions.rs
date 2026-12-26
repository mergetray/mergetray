use super::*;
use mergetray_core::sessions::{SessionProvider, SessionState};
use mergetray_core::settings::WorkflowClassifier;
use mergetray_core::stream_workflow::StreamWorkflowStage as Stage;

#[test]
fn suggestion_samples_the_latest_turn_without_changing_the_session() {
    let h = harness();
    let fixture = h.register_clone("suggestions");
    let stream = h.create("Suggestions", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Investigated").unwrap();
    let before = h.wait_for_state(session.id, SessionState::Idle);
    let turn_id = before.turns.last().unwrap().turn_id.clone();
    let outcome = h
        .dispatch(Action::SuggestSessionFollowUp {
            session_id: session.id,
            turn_id: turn_id.clone(),
        })
        .unwrap();
    assert!(
        matches!(outcome, ActionOutcome::SessionSuggestion { text: Some(ref text), .. } if text == "Compare the approaches.")
    );
    let after = h.session(session.id);
    assert_eq!(after.items.len(), before.items.len());
    assert_eq!(after.turns.len(), before.turns.len());
    assert_eq!(after.summary.session.state, SessionState::Idle);
    let sample: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            fake_state_dir("mergetray-fake-codex")
                .join(format!("{}.sample.json", session.provider_thread_id)),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(sample["expectedTurnId"], turn_id);
    assert_eq!(sample["disableMcp"], true);
    assert!(
        h.core
            .action_log(100)
            .unwrap()
            .iter()
            .any(|r| r.kind == "suggest_session_follow_up" && r.status == ActionStatus::Succeeded)
    );
    let _continued = h.follow_up(session.id, "reply Still works").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert!(
        h.dispatch(Action::SuggestSessionFollowUp {
            session_id: session.id,
            turn_id
        })
        .is_err()
    );
}

#[test]
fn claude_harness_prompt_suggestion_appears_on_session_detail_and_clears_on_follow_up() {
    let h = harness();
    let fixture = h.register_clone("claude-suggestions");
    let stream = h.create("Claude suggestions", Some(fixture.repository), None);
    let outcome = h
        .dispatch(Action::StartSession {
            stream_id: stream,
            provider: SessionProvider::ClaudeCode,
            prompt: "suggest Run the tests next".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = outcome else {
        panic!("expected SessionStarted");
    };
    let idle = h.wait_for_state(session.id, SessionState::Idle);
    let turn_id = idle.turns.last().unwrap().turn_id.clone();
    wait_until("Claude prompt suggestion", || {
        h.session(session.id).suggestion.is_some()
    });
    let detail = h.session(session.id);
    assert_eq!(
        detail.suggestion,
        Some(mergetray_core::sessions::SessionSuggestion {
            turn_id,
            text: "Run the tests next".to_owned(),
        })
    );

    let _continued = h.follow_up(session.id, "reply Done").unwrap();
    let after = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(after.turns.len(), 2);
    assert_eq!(after.suggestion, None);
}

fn workflow_stream(
    h: &Harness,
    provider: SessionProvider,
    model: &str,
    effort: &str,
) -> (StreamId, CloneFixture) {
    let fixture = h.register_clone("workflow-activity");
    let stream = h.create("Workflow activity", Some(fixture.repository), None);
    let mut settings = h.core.settings().unwrap();
    settings.workflow_classifier = Some(WorkflowClassifier {
        provider,
        model: Some(model.to_owned()),
        effort: Some(effort.to_owned()),
    });
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    (stream, fixture)
}

#[test]
fn finished_build_auto_advances_to_review_and_respects_manual_move_back() {
    use mergetray_core::workflows::attached::{StreamRunChoice, StreamRunState};

    let h = harness();
    let (stream, _fixture) = workflow_stream(&h, SessionProvider::Codex, "fake-fast", "low");
    let workflow_id = h.detail(stream).attached_workflow.manual_workflow;
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id,
        })
        .unwrap();
    let (session, _) = h
        .start_session(
            stream,
            "reply The requested change is implemented and all checks passed",
        )
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    h.core.classify_workflow_turns().unwrap();
    assert_eq!(
        h.detail(stream).attached_workflow.now.as_deref(),
        Some("Planning")
    );
    assert!(
        h.detail(stream)
            .attached_workflow
            .review_suggestion
            .is_none()
    );

    let environment = h.environment(stream);
    let worktree = Path::new(&environment.path);
    let file = worktree.join("feature.txt");
    std::fs::write(&file, "built").unwrap();
    git(worktree, &["add", "feature.txt"]);
    git(worktree, &["commit", "-m", "Build the feature"]);

    h.core.focus_stream(Some(stream));
    h.core.classify_workflow_turns().unwrap();
    let after = h.detail(stream);
    assert_ne!(after.stream_workflow.current, Some(Stage::Planning));
    assert_eq!(after.attached_workflow.now.as_deref(), Some("Agent review"));
    let run = after.attached_workflow.run.unwrap();
    assert_eq!(run.state(), StreamRunState::NeedsYou);
    assert!(after.attached_workflow.review_suggestion.is_none());
    // Build step records the manual session so Same session as Build works later.
    let build_step = run
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == "build")
        .expect("Build step should record the session");
    assert_eq!(build_step.session_id, Some(session.id));
    assert_eq!(after.sessions.len(), 1);

    // Moving back manually is not undone by the same already-classified turn.
    let _moved_back = h
        .dispatch(Action::ContinueStreamRun {
            run_id: run.id,
            visit: run.visit,
            choice: StreamRunChoice::Move {
                node_id: "planning".to_owned(),
                agent: None,
                start: false,
            },
        })
        .unwrap();
    h.core.focus_stream(Some(stream));
    h.core.classify_workflow_turns().unwrap();
    assert_eq!(
        h.detail(stream).attached_workflow.now.as_deref(),
        Some("Planning")
    );
}
