use super::*;

use mergetray_core::prompts::{AgentTask, AgentTaskKind};
use mergetray_core::pulls::PullRequestPreparationStatus;
use mergetray_core::sessions::SessionProvider;
use mergetray_core::workflows::NodeBody;

#[test]
fn prepare_pull_request_starts_session_in_worktree_and_populates_ready_draft() {
    let h = harness();
    let fixture = h.register_clone("prepare-pr-ready");
    let issue = IssueRef {
        repo: RepoRef::new("acme", "widgets").unwrap(),
        number: 42,
    };
    h.github
        .add_issue(&issue, "Follow repo guides when opening PRs");
    let stream = h.create("Prepare PR", Some(fixture.repository), None);
    let _linked = h
        .dispatch(Action::LinkSource {
            stream_id: stream,
            source: SourceInput::GithubIssue { issue },
        })
        .unwrap();
    let env = h.environment(stream);
    std::fs::write(Path::new(&env.path).join("feature.txt"), "hello\n").unwrap();
    git(Path::new(&env.path), &["add", "feature.txt"]);
    git(Path::new(&env.path), &["commit", "-m", "Add feature"]);

    let session = match h
        .dispatch(Action::PreparePullRequest {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    assert!(matches!(
        session.task,
        Some(AgentTask::PreparePullRequest { .. })
    ));

    wait_until("prepare PR finishes with Ready draft", || {
        h.detail(stream)
            .pull_request_preparation
            .as_ref()
            .is_some_and(|prep| prep.status == PullRequestPreparationStatus::Ready)
    });

    let detail = h.detail(stream);
    let prep = detail
        .pull_request_preparation
        .expect("preparation present");
    assert_eq!(prep.session_id, session.id);
    assert_eq!(prep.provider, SessionProvider::Codex);
    assert_eq!(prep.status, PullRequestPreparationStatus::Ready);
    assert!(prep.error.is_none());
    let draft = prep.draft.expect("draft present");
    assert!(!draft.title.is_empty());
    assert!(
        draft.body.contains("Closes acme/widgets#42"),
        "expected Closes line in body, got:\n{}",
        draft.body
    );
    assert_eq!(
        draft.body.matches("Closes acme/widgets#42").count(),
        1,
        "should not duplicate Closes line"
    );

    assert!(
        detail
            .actions
            .iter()
            .any(|record| record.kind == "prepare_pull_request"
                && record.status == ActionStatus::Succeeded)
    );
}

#[test]
fn prepare_pull_request_rejects_stream_without_repo_or_with_open_pr() {
    let h = harness();
    let standalone = h.create("Standalone", None, None);
    let err = h
        .dispatch(Action::PreparePullRequest {
            stream_id: standalone,
            provider: Some(SessionProvider::Codex),
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap_err();
    assert_eq!(ApiError::from(err).kind, ApiErrorKind::Invalid);

    let fixture = h.register_clone("prepare-pr-open");
    let stream = h.create("Already open", Some(fixture.repository), None);
    let _pr = h.open_pr(stream, "Existing PR").unwrap();
    let err = h
        .dispatch(Action::PreparePullRequest {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap_err();
    assert_eq!(ApiError::from(err).kind, ApiErrorKind::Invalid);
    assert!(h.detail(stream).actions.iter().any(
        |record| record.kind == "prepare_pull_request" && record.status == ActionStatus::Failed
    ));
}

#[test]
fn semi_automatic_workflow_has_automatic_prepare_pr_step_before_open_pr() {
    let h = harness();
    let semi = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|wf| wf.definition.name == "Semi-automatic")
        .expect("shipped Semi-automatic workflow");

    let prepare = semi
        .definition
        .nodes
        .iter()
        .find(|node| node.id == "prepare-pr")
        .expect("prepare-pr node in Semi-automatic");
    match &prepare.body {
        NodeBody::AgentTask {
            purpose,
            result_schema,
            ..
        } => {
            assert_eq!(*purpose, Some(AgentTaskKind::PreparePullRequest));
            assert!(
                result_schema.is_some(),
                "prepare-pr should carry its structured draft result schema"
            );
        }
        other => panic!("expected AgentTask for prepare-pr, got {other:?}"),
    }
    let attached = semi.definition.attached.as_ref().expect("attached config");
    let place = attached.nodes.get("prepare-pr").expect("prepare-pr place");
    assert!(
        place.automatic,
        "prepare-pr should run automatically in Semi-automatic"
    );
    assert!(
        semi.definition
            .edges
            .iter()
            .any(|edge| edge.from == "check" && edge.port == "clean" && edge.to == "prepare-pr")
    );
    assert!(
        semi.definition
            .edges
            .iter()
            .any(|edge| edge.from == "prepare-pr" && edge.port == "next" && edge.to == "open-pr")
    );
}

#[test]
fn prepare_pull_request_works_with_pi() {
    let h = harness();
    let fixture = h.register_clone("prepare-pr-pi");
    let issue = IssueRef {
        repo: RepoRef::new("acme", "widgets").unwrap(),
        number: 77,
    };
    h.github.add_issue(&issue, "Prepare PR with Pi");
    let stream = h.create("Prepare PR with Pi", Some(fixture.repository), None);
    let _linked = h
        .dispatch(Action::LinkSource {
            stream_id: stream,
            source: SourceInput::GithubIssue { issue },
        })
        .unwrap();
    let env = h.environment(stream);
    std::fs::write(Path::new(&env.path).join("pi-feature.txt"), "hello\n").unwrap();
    git(Path::new(&env.path), &["add", "pi-feature.txt"]);
    git(Path::new(&env.path), &["commit", "-m", "Add Pi feature"]);

    let session = match h
        .dispatch(Action::PreparePullRequest {
            stream_id: stream,
            provider: Some(SessionProvider::Pi),
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    assert_eq!(session.provider, SessionProvider::Pi);

    wait_until("Pi prepare PR finishes with Ready draft", || {
        h.detail(stream)
            .pull_request_preparation
            .as_ref()
            .is_some_and(|prep| prep.status == PullRequestPreparationStatus::Ready)
    });

    let prep = h
        .detail(stream)
        .pull_request_preparation
        .expect("preparation present");
    assert_eq!(prep.session_id, session.id);
    assert_eq!(prep.provider, SessionProvider::Pi);
    let draft = prep.draft.expect("draft present");
    assert!(!draft.title.is_empty());
    assert!(
        draft.body.contains("Closes acme/widgets#77"),
        "expected Closes line in body, got:\n{}",
        draft.body
    );
}
