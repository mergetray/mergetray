//! Open/Done lifecycle apart from deferral: closure provenance, guarded
//! completion and reopening, and work containment apart from stacked PRs.

use mergetray_core::domain::ClosureReason;
use mergetray_core::sessions::SessionState;
use mergetray_core::status::{CompletionBlocker, LifecycleState, Progress};

use mergetray_core::time::Clock as _;

use super::*;

impl Harness {
    fn close(&self, stream_id: StreamId) -> Result<ActionOutcome, CoreError> {
        self.dispatch(Action::SetAttention {
            stream_id,
            change: AttentionChange::Done,
        })
    }

    fn reopen(&self, stream_id: StreamId) {
        let _reopened = self
            .dispatch(Action::SetAttention {
                stream_id,
                change: AttentionChange::Active,
            })
            .unwrap();
    }

    fn lifecycle(&self, stream_id: StreamId) -> LifecycleState {
        self.detail(stream_id).summary.status.lifecycle.state
    }
}

#[test]
fn closing_records_its_reason_and_who_closed_it_and_reopening_clears_them() {
    let h = harness();
    let stream = h.create("Idea", None, None);
    let status = h.detail(stream).summary.status;
    assert_eq!(status.lifecycle.state, LifecycleState::Open);
    assert_eq!(status.lifecycle.reason, None);

    // Snoozing defers attention; the stream stays open.
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    assert_eq!(h.lifecycle(stream), LifecycleState::Open);

    let _done = h.close(stream).unwrap();
    let lifecycle = h.detail(stream).summary.status.lifecycle;
    assert_eq!(lifecycle.state, LifecycleState::Done);
    assert_eq!(lifecycle.reason, Some(ClosureReason::Resolved));
    assert_eq!(lifecycle.closed_by, Some(ActorKind::Human));
    assert_eq!(lifecycle.changed_at, Some(h.clock.now()));
    assert!(h.detail(stream).summary.status.completion.is_empty());

    h.reopen(stream);
    let lifecycle = h.detail(stream).summary.status.lifecycle;
    assert_eq!(lifecycle.state, LifecycleState::Open);
    assert_eq!((lifecycle.reason, lifecycle.closed_by), (None, None));

    // Cancelling is a closure too, kept apart from resolved work.
    let _cancelled = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Cancelled,
        })
        .unwrap();
    let summary = h.detail(stream).summary;
    assert_eq!(summary.effective_attention, Attention::Done);
    assert_eq!(
        summary.status.lifecycle.reason,
        Some(ClosureReason::Cancelled)
    );
}

#[test]
fn completion_is_refused_while_a_session_is_working_and_says_why() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Busy", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);

    assert_eq!(
        h.detail(stream).summary.status.completion,
        vec![CompletionBlocker::Executing {
            session_id: session.id
        }]
    );
    let error = h.close(stream).unwrap_err();
    assert!(error.to_string().contains("still working"), "{error}");
    let cancel = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Cancelled,
        })
        .unwrap_err();
    assert!(cancel.to_string().contains("still working"), "{cancel}");
    assert_eq!(h.lifecycle(stream), LifecycleState::Open);
    let failed = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(failed.kind, "set_attention");
    assert_eq!(failed.status, ActionStatus::Failed);

    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    wait_until("session stops", || {
        !h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .state
            .is_active()
    });
    assert!(h.detail(stream).summary.status.completion.is_empty());
    let _done = h.close(stream).unwrap();
    assert_eq!(h.lifecycle(stream), LifecycleState::Done);
}

#[test]
fn a_grouping_parent_stays_open_until_its_required_work_is_done() {
    let h = harness();
    let parent = h.create("Billing", None, None);
    let child = h.create("Endpoints", None, Some(parent));
    let grandchild = h.create("Schema", None, Some(child));

    let status = h.detail(parent).summary.status;
    assert_eq!(status.descendants.work, Progress { done: 0, total: 2 });
    assert_eq!(
        status.completion,
        vec![CompletionBlocker::OpenWork { streams: 2 }]
    );
    let error = h.close(parent).unwrap_err();
    assert!(
        error.to_string().contains("2 sub-streams are still open"),
        "{error}"
    );
    assert_eq!(h.lifecycle(parent), LifecycleState::Open);

    let _done = h.close(grandchild).unwrap();
    let _done = h.close(child).unwrap();
    let status = h.detail(parent).summary.status;
    assert_eq!(status.descendants.work, Progress { done: 2, total: 2 });
    assert!(status.completion.is_empty());
    let _done = h.close(parent).unwrap();
    assert_eq!(h.lifecycle(parent), LifecycleState::Done);
}

#[test]
fn new_or_reopened_work_reopens_its_done_work_ancestors() {
    let h = harness();
    let parent = h.create("Billing", None, None);
    let child = h.create("Endpoints", None, Some(parent));
    let _done = h.close(child).unwrap();
    let _done = h.close(parent).unwrap();

    // Reopening required work reopens the group, recorded as an attention change.
    h.reopen(child);
    assert_eq!(h.lifecycle(parent), LifecycleState::Open);
    assert!(h.detail(parent).events.iter().any(|event| matches!(
        event.payload,
        EventPayload::AttentionChanged {
            from: Attention::Done,
            to: Attention::Active,
            ..
        }
    )));

    // New work created inside a done group reopens it too.
    let _done = h.close(child).unwrap();
    let _done = h.close(parent).unwrap();
    let _added = h.create("Invoices", None, Some(parent));
    assert_eq!(h.lifecycle(parent), LifecycleState::Open);

    // So does moving open work into it; done work moves without reopening.
    let loose = h.create("Loose", None, None);
    let finished = h.create("Finished", None, None);
    let _done = h.close(finished).unwrap();
    let grouped = h.create("Done group", None, None);
    let _done = h.close(grouped).unwrap();
    let _moved = h
        .dispatch(Action::SetParent {
            stream_ids: vec![finished],
            parent_id: Some(grouped),
        })
        .unwrap();
    assert_eq!(h.lifecycle(grouped), LifecycleState::Done);
    let _moved = h
        .dispatch(Action::SetParent {
            stream_ids: vec![loose],
            parent_id: Some(grouped),
        })
        .unwrap();
    assert_eq!(h.lifecycle(grouped), LifecycleState::Open);

    // Empty or finished groups never complete themselves.
    let _done = h.close(loose).unwrap();
    assert_eq!(h.lifecycle(grouped), LifecycleState::Open);
}

impl Harness {
    fn create_issue(
        &self,
        title: &str,
        repository_id: Option<RepositoryId>,
        parent_id: Option<StreamId>,
    ) -> StreamId {
        match self
            .dispatch(Action::CreateStream {
                title: title.to_owned(),
                intent: String::new(),
                repository_id,
                parent_id,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Issue),
            })
            .unwrap()
        {
            ActionOutcome::StreamCreated { stream } => stream.id,
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn cancel(&self, stream_id: StreamId) {
        let _cancelled = self
            .dispatch(Action::SetAttention {
                stream_id,
                change: AttentionChange::Cancelled,
            })
            .unwrap();
    }

    /// Automation's successful `set_attention` entries for `stream_id`.
    fn automated_closes(&self, stream_id: StreamId) -> usize {
        self.core
            .action_log(200)
            .unwrap()
            .into_iter()
            .filter(|entry| {
                entry.kind == "set_attention"
                    && entry.stream_id == Some(stream_id)
                    && entry.actor == ActorKind::Automation
                    && entry.status == ActionStatus::Succeeded
            })
            .count()
    }
}

#[test]
fn an_issue_archives_itself_once_its_only_build_is_archived() {
    let h = harness();
    let issue = h.create_issue("Plan", None, None);
    let build = h.create("BUILD: Plan", None, Some(issue));
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);

    let _done = h.close(build).unwrap();
    let lifecycle = h.detail(issue).summary.status.lifecycle;
    assert_eq!(lifecycle.state, LifecycleState::Done);
    assert_eq!(lifecycle.reason, Some(ClosureReason::Resolved));
    assert_eq!(lifecycle.closed_by, Some(ActorKind::Automation));
    assert!(h.detail(issue).events.iter().any(|event| matches!(
        event.payload,
        EventPayload::AttentionChanged {
            to: Attention::Done,
            ..
        }
    )));
    assert_eq!(h.automated_closes(issue), 1);

    // Reopening the build reopens the Issue.
    h.reopen(build);
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
}

#[test]
fn an_issue_waits_for_every_build() {
    let h = harness();
    let issue = h.create_issue("Plan", None, None);
    let first = h.create("First", None, Some(issue));
    let second = h.create("Second", None, Some(issue));

    let _done = h.close(first).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
    let _done = h.close(second).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Done);
}

#[test]
fn an_issue_whose_builds_were_all_cancelled_stays_open() {
    let h = harness();
    let issue = h.create_issue("Plan", None, None);
    let only = h.create("Only", None, Some(issue));
    h.cancel(only);
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);

    // One shipped build is enough, even when the last one closed was cancelled.
    let shipped = h.create("Shipped", None, Some(issue));
    let dropped = h.create("Dropped", None, Some(issue));
    let _done = h.close(shipped).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
    h.cancel(dropped);
    let lifecycle = h.detail(issue).summary.status.lifecycle;
    assert_eq!(lifecycle.state, LifecycleState::Done);
    assert_eq!(lifecycle.reason, Some(ClosureReason::Resolved));
}

#[test]
fn a_working_session_keeps_the_issue_open_without_failing_the_build() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let issue = h.create_issue("Plan", Some(fixture.repository), None);
    let build = h.create("Build", None, Some(issue));
    let (session, _) = h.start_session(issue, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);

    let _done = h.close(build).unwrap();
    assert_eq!(h.lifecycle(build), LifecycleState::Done);
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
    // Nothing was attempted, so nothing failed.
    assert!(
        h.core
            .action_log(200)
            .unwrap()
            .iter()
            .all(|entry| entry.status != ActionStatus::Failed)
    );
}

#[test]
fn only_issue_parents_archive_themselves_and_issues_cascade() {
    let h = harness();
    // A Delivery parent never closes itself.
    let delivery = h.create("Group", None, None);
    let child = h.create("Child", None, Some(delivery));
    let _done = h.close(child).unwrap();
    assert_eq!(h.lifecycle(delivery), LifecycleState::Open);

    // An Issue under an Issue under a Delivery: both Issues close, the
    // Delivery stays open.
    let top = h.create("Top", None, None);
    let outer = h.create_issue("Outer", None, Some(top));
    let inner = h.create_issue("Inner", None, Some(outer));
    let build = h.create("Build", None, Some(inner));
    let _done = h.close(build).unwrap();
    assert_eq!(h.lifecycle(inner), LifecycleState::Done);
    assert_eq!(h.lifecycle(outer), LifecycleState::Done);
    assert_eq!(h.lifecycle(top), LifecycleState::Open);
}

#[test]
fn a_stack_under_a_done_build_archives_the_issue_when_it_closes() {
    use mergetray_core::domain::ParentRelation;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let issue = h.create_issue("Plan", Some(fixture.repository), None);
    let base = h.create("Base", Some(fixture.repository), Some(issue));
    let base_number = h
        .github
        .add_pull_request("feat/base", "main", "Base PR", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: base,
            number: Some(base_number),
        })
        .unwrap();
    let stacked = h.create("Stacked", Some(fixture.repository), None);
    let stacked_number =
        h.github
            .add_pull_request("feat/stacked", "feat/base", "Stacked PR", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stacked,
            number: Some(stacked_number),
        })
        .unwrap();
    // The relation is classified when the stream is moved under the base.
    let _moved = h
        .dispatch(Action::SetParent {
            stream_ids: vec![stacked],
            parent_id: Some(base),
        })
        .unwrap();
    assert_eq!(
        h.detail(stacked).summary.stream.parent_relation,
        ParentRelation::Stack
    );

    // The stack doesn't keep its base open, but it is still the Issue's work.
    let _done = h.close(base).unwrap();
    assert_eq!(h.lifecycle(base), LifecycleState::Done);
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);

    // Its parent is a done build, so the check looks past it to the Issue.
    let _done = h.close(stacked).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Done);
}

#[test]
fn an_issue_reopened_by_hand_stays_open_when_a_done_build_is_closed_again() {
    let h = harness();
    let issue = h.create_issue("Plan", None, None);
    let build = h.create("Build", None, Some(issue));
    let _done = h.close(build).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Done);

    h.reopen(issue);
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);

    // Neither closing it again nor only changing its reason is a new close.
    let _done = h.close(build).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
    h.cancel(build);
    assert_eq!(
        h.detail(build).summary.status.lifecycle.reason,
        Some(ClosureReason::Cancelled)
    );
    assert_eq!(h.lifecycle(issue), LifecycleState::Open);
    assert_eq!(h.automated_closes(issue), 1);

    // A child that actually closes finishes it again.
    let late = h.create("Late", None, Some(issue));
    let _done = h.close(late).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Done);
}

#[test]
fn builds_closed_by_sync_or_automation_archive_the_issue() {
    let h = harness();
    for actor in [Actor::Sync, Actor::Automation] {
        let issue = h.create_issue("Plan", None, None);
        let build = h.create("Build", None, Some(issue));
        let _done = h
            .core
            .dispatch(
                actor,
                Action::SetAttention {
                    stream_id: build,
                    change: AttentionChange::Done,
                },
            )
            .unwrap();
        assert_eq!(h.lifecycle(issue), LifecycleState::Done, "{actor:?}");
    }
}

#[test]
fn an_archived_issue_retires_its_worktree() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let issue = h.create_issue("Plan", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: issue })
        .unwrap()
    else {
        panic!("expected a worktree");
    };
    let build = h.create("Build", None, Some(issue));
    let _done = h.close(build).unwrap();
    assert_eq!(h.lifecycle(issue), LifecycleState::Done);
    assert_eq!(
        h.detail(issue).environment.unwrap().environment.state,
        mergetray_core::domain::EnvironmentState::Retired
    );
    assert!(!Path::new(&environment.path).exists());
}
