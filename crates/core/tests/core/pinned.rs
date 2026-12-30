//! Pinning streams to the top of the sidebar: persistence, idempotency,
//! human-only policy, discard protection, and interaction with snooze/archive.

use mergetray_core::sessions::SessionState;
use mergetray_core::time::Clock;

use super::*;

fn set_pinned(h: &Harness, stream_id: StreamId, pinned: bool) -> Result<Stream, CoreError> {
    match h.dispatch(Action::SetStreamPinned { stream_id, pinned })? {
        ActionOutcome::StreamPinnedSet { stream } => Ok(stream),
        other => panic!("unexpected {other:?}"),
    }
}

fn pin_changes(h: &Harness, stream: StreamId) -> Vec<bool> {
    h.detail(stream)
        .events
        .into_iter()
        .filter_map(|event| match event.payload {
            EventPayload::StreamPinnedChanged { pinned } => Some(pinned),
            _ => None,
        })
        .collect()
}

#[test]
fn pinning_and_unpinning_records_timestamp_event_and_action_log() {
    let h = harness();
    let stream = h.create("Orchestrator", None, None);
    assert_eq!(h.detail(stream).summary.stream.pinned_at, None);

    let first_time = h.clock.now();
    let initial_activity = h.detail(stream).summary.last_activity_at;
    h.clock.advance_millis(HOUR);
    let pin_time = h.clock.now();
    let pinned = set_pinned(&h, stream, true).unwrap();
    assert_eq!(pinned.pinned_at, Some(pin_time));
    assert_eq!(h.detail(stream).summary.stream.pinned_at, Some(pin_time));
    assert_eq!(h.detail(stream).summary.last_activity_at, initial_activity);
    assert_eq!(
        h.core
            .list_streams()
            .unwrap()
            .into_iter()
            .find(|s| s.stream.id == stream)
            .unwrap()
            .stream
            .pinned_at,
        Some(pin_time)
    );
    assert_eq!(pin_changes(&h, stream), [true]);

    // Pinning an already-pinned stream keeps its timestamp and emits no event.
    h.clock.advance_millis(HOUR);
    let still_pinned = set_pinned(&h, stream, true).unwrap();
    assert_eq!(still_pinned.pinned_at, Some(pin_time));
    assert_eq!(pin_changes(&h, stream), [true]);

    // Unpinning clears pinned_at and records the change, without changing last_activity_at.
    let unpinned = set_pinned(&h, stream, false).unwrap();
    assert_eq!(unpinned.pinned_at, None);
    assert_eq!(h.detail(stream).summary.stream.pinned_at, None);
    assert_eq!(h.detail(stream).summary.last_activity_at, initial_activity);
    // Detail events are returned newest first.
    assert_eq!(pin_changes(&h, stream), [false, true]);

    // Unpinning again is a no-op with no extra event.
    let still_unpinned = set_pinned(&h, stream, false).unwrap();
    assert_eq!(still_unpinned.pinned_at, None);
    assert_eq!(pin_changes(&h, stream), [false, true]);

    // Re-pinning later records the new timestamp.
    h.clock.advance_millis(HOUR);
    let second_time = h.clock.now();
    let repinned = set_pinned(&h, stream, true).unwrap();
    assert_eq!(repinned.pinned_at, Some(second_time));
    assert!(second_time > first_time && second_time > pin_time);
    assert_eq!(pin_changes(&h, stream), [true, false, true]);

    let logged = h.log("set_stream_pinned");
    assert_eq!(logged.len(), 5);
    assert!(
        logged
            .iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );
}

#[test]
fn pinning_a_missing_stream_fails_and_logs_failure() {
    let h = harness();
    let missing = StreamId::generate();
    let error = ApiError::from(set_pinned(&h, missing, true).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::NotFound);

    let logged = h.log("set_stream_pinned");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].status, ActionStatus::Failed);
}

#[test]
fn only_a_person_can_pin_or_unpin_a_stream() {
    let h = harness();
    let fixture = h.register_clone("pin-policy");
    let stream = h.create("Orchestrator", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Hello").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    let error = ApiError::from(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: session.id,
                },
                Action::SetStreamPinned {
                    stream_id: stream,
                    pinned: true,
                },
            )
            .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(error.message.contains("Only a person"), "{}", error.message);
    assert_eq!(h.detail(stream).summary.stream.pinned_at, None);
    assert!(pin_changes(&h, stream).is_empty());

    let logged = h.log("set_stream_pinned");
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].status, ActionStatus::Failed);
}

#[test]
fn pinning_a_blank_stream_protects_it_from_discard() {
    let h = harness();
    let fixture = h.register_clone("pin-discard");
    let ActionOutcome::StreamCreated { stream } = h
        .dispatch(Action::CreateStream {
            title: String::new(),
            intent: String::new(),
            repository_id: Some(fixture.repository),
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: None,
        })
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };

    let _pinned = set_pinned(&h, stream.id, true).unwrap();
    let error = ApiError::from(
        h.dispatch(Action::DiscardStream {
            stream_id: stream.id,
        })
        .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Invalid);

    let _unpinned = set_pinned(&h, stream.id, false).unwrap();
    let discarded = h
        .dispatch(Action::DiscardStream {
            stream_id: stream.id,
        })
        .unwrap();
    assert!(matches!(discarded, ActionOutcome::StreamDiscarded { .. }));
}

#[test]
fn pinning_does_not_wake_a_snooze_and_survives_archiving_and_reopening() {
    let h = harness();
    let stream = h.create("Long running", None, None);

    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    h.clock.advance_millis(HOUR);
    let pinned_time = h.clock.now();
    let _pinned = set_pinned(&h, stream, true).unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed
    );
    assert_eq!(h.detail(stream).summary.stream.pinned_at, Some(pinned_time));

    // Archiving and reopening keeps the pin intact (e.g. for Undo or reopening later).
    let _archived = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Done
    );
    assert_eq!(h.detail(stream).summary.stream.pinned_at, Some(pinned_time));

    let _reopened = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Active,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Active
    );
    assert_eq!(h.detail(stream).summary.stream.pinned_at, Some(pinned_time));
}
