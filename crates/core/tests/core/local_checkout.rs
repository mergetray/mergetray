//! Streams that work in the repository's local checkout instead of a worktree.

use mergetray_core::domain::{Environment, EnvironmentKind, EnvironmentState};
use mergetray_core::environments::EnvironmentHealth;

use super::*;

impl Harness {
    fn create_local(
        &self,
        title: &str,
        repository_id: RepositoryId,
    ) -> Result<StreamId, CoreError> {
        match self.dispatch(Action::CreateStream {
            title: title.to_owned(),
            intent: String::new(),
            repository_id: Some(repository_id),
            parent_id: None,
            source: None,
            local_checkout: true,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })? {
            ActionOutcome::StreamCreated { stream } => Ok(stream.id),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn environment_of(&self, stream_id: StreamId) -> Environment {
        self.detail(stream_id).environment.unwrap().environment
    }
}

fn clone_path(fixture: &CloneFixture) -> String {
    fixture.clone.canonicalize().unwrap().display().to_string()
}

#[test]
fn a_stream_can_work_in_the_local_checkout() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    git(&fixture.clone, &["tag", "main"]);
    let stream = h
        .create_local("Tweak the readme", fixture.repository)
        .unwrap();

    let environment = h.environment_of(stream);
    assert_eq!(environment.kind, EnvironmentKind::LocalCheckout);
    assert_eq!(environment.path, clone_path(&fixture));
    assert_eq!(environment.branch, "main");
    assert_eq!(environment.base_ref, "main");
    assert_eq!(
        environment.base_commit,
        git_output(&fixture.clone, &["rev-parse", "HEAD"])
    );
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        event.payload,
        EventPayload::EnvironmentCreated {
            kind: EnvironmentKind::LocalCheckout,
            ..
        }
    )));

    // Terminals and agents use it as it is; no worktree is made.
    let ensured = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();
    assert!(matches!(
        ensured,
        ActionOutcome::EnvironmentReady { created: false, .. }
    ));
    match h
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    {
        ActionOutcome::TerminalOpened {
            terminal,
            environment_created,
            ..
        } => {
            assert!(!environment_created);
            assert_eq!(terminal.cwd, clone_path(&fixture));
            let _closed = h
                .dispatch(Action::CloseTerminal {
                    terminal_id: terminal.id,
                })
                .unwrap();
        }
        other => panic!("unexpected outcome {other:?}"),
    }
    let folders = std::fs::read_dir(h.worktrees.path())
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().path().is_dir())
        .count();
    assert_eq!(folders, 0);
    assert!(h.core.worktrees().unwrap().entries.is_empty());

    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert_eq!(inspection.health, EnvironmentHealth::Ready);
    assert_eq!(inspection.unexpected_branch, None);
}

#[test]
fn one_stream_at_a_time_works_in_the_local_checkout() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let first = h.create_local("First", fixture.repository).unwrap();
    let second = h.create("Second", Some(fixture.repository), None);

    let error = ApiError::from(
        h.dispatch(Action::UseLocalCheckout { stream_id: second })
            .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(
        error.message.contains("\u{201c}First\u{201d}"),
        "{}",
        error.message
    );
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "use_local_checkout");
    assert_eq!(log[0].status, ActionStatus::Failed);

    // Creating a stream that can't have the checkout creates nothing.
    let streams_before = h.core.list_streams().unwrap().len();
    assert!(h.create_local("Third", fixture.repository).is_err());
    assert_eq!(h.core.list_streams().unwrap().len(), streams_before);

    // Marking the first done frees the checkout, even with changes in it.
    std::fs::write(fixture.clone.join("notes.txt"), "unsaved").unwrap();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: first,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert_eq!(h.environment_of(first).state, EnvironmentState::Retired);
    assert!(fixture.clone.join("notes.txt").exists());

    let used = h
        .dispatch(Action::UseLocalCheckout { stream_id: second })
        .unwrap();
    assert!(matches!(
        used,
        ActionOutcome::EnvironmentReady { created: true, .. }
    ));
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "use_local_checkout");
    assert_eq!(log[0].status, ActionStatus::Succeeded);

    // Now the first can't take it back.
    let error = ApiError::from(
        h.dispatch(Action::RecreateEnvironment { stream_id: first })
            .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(error.message.contains("Second"), "{}", error.message);
}
