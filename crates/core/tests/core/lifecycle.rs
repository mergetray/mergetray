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
