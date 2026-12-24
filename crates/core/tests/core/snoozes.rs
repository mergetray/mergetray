//! Snoozes as deferral apart from lifecycle: a branch snooze is inherited by
//! the streams under it without overwriting their own snoozes, a PR stream's
//! snooze covers its stack only when asked, and wakes say where they come from.

use mergetray_core::domain::SnoozeScope;
use mergetray_core::sessions::SessionState;
use mergetray_core::status::WakeCondition;
use mergetray_core::time::Clock as _;

use super::*;

impl Harness {
    fn snooze_stream(
        &self,
        stream_id: StreamId,
        until: Option<Timestamp>,
        scope: Option<SnoozeScope>,
    ) {
        let _snoozed = self
            .dispatch(Action::SetAttention {
                stream_id,
                change: AttentionChange::Snoozed { until, scope },
            })
            .unwrap();
    }

    fn wake_stream(&self, stream_id: StreamId) {
        let _woken = self
            .dispatch(Action::SetAttention {
                stream_id,
                change: AttentionChange::Active,
            })
            .unwrap();
    }

    /// The stream whose snooze defers this one now, if any.
    fn deferred_by(&self, stream_id: StreamId) -> Option<StreamId> {
        let summary = self.detail(stream_id).summary;
        let source = summary
            .status
            .snooze
            .effective
            .map(|snooze| snooze.source.id);
        assert_eq!(
            summary.effective_attention == Attention::Snoozed,
            source.is_some(),
            "effective attention agrees with the snooze status"
        );
        source
    }

    fn in_hours(&self, hours: i64) -> Timestamp {
        self.clock.now().plus_millis(hours * HOUR)
    }
}

fn attention_events(h: &Harness, stream_id: StreamId) -> usize {
    h.detail(stream_id)
        .events
        .iter()
        .filter(|event| matches!(event.payload, EventPayload::AttentionChanged { .. }))
        .count()
}

#[test]
fn a_group_snooze_is_inherited_without_overwriting_its_childrens_own_snoozes() {
    let h = harness();
    let parent = h.create("Billing", None, None);
    let child = h.create("Endpoints", None, Some(parent));
    let grandchild = h.create("Dashboard", None, Some(child));
    let own = h.create("Exports", None, Some(parent));
    let done = h.create("Data model", None, Some(parent));
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: done,
            change: AttentionChange::Done,
        })
        .unwrap();
    let monday = h.in_hours(72);
    h.snooze_stream(own, Some(monday), None);

    let friday = h.in_hours(24);
    h.snooze_stream(parent, Some(friday), None);

    // The parent's snooze covers its branch; it's stored once, on the parent.
    let snooze = h.detail(parent).summary.status.snooze;
    let own_snooze = snooze.own.clone().unwrap();
    assert_eq!(own_snooze.scope, SnoozeScope::Branch);
    assert_eq!(own_snooze.wake, WakeCondition::Time { at: friday });
    assert_eq!(snooze.effective, Some(own_snooze));
    for id in [child, grandchild] {
        let summary = h.detail(id).summary;
        assert_eq!(
            summary.stream.attention,
            Attention::Active,
            "not overwritten"
        );
        assert_eq!(summary.effective_attention, Attention::Snoozed);
        let effective = summary.status.snooze.effective.unwrap();
        assert_eq!(effective.source.id, parent);
        assert_eq!(effective.source.title, "Billing");
        assert_eq!(effective.wake, WakeCondition::Time { at: friday });
        assert_eq!(summary.status.snooze.own, None);
        assert_eq!(
            attention_events(&h, id),
            0,
            "only the source records a change"
        );
    }
    // A child's own later snooze is kept and shown, beside the parent's.
    let summary = h.detail(own).summary;
    assert_eq!(summary.stream.snoozed_until, Some(monday));
    let snooze = summary.status.snooze;
    assert_eq!(snooze.effective.unwrap().source.id, own, "wakes last");
    assert_eq!(snooze.inherited.len(), 1);
    assert_eq!(snooze.inherited[0].source.id, parent);
    assert_eq!(h.detail(done).summary.effective_attention, Attention::Done);

    // Waking the parent wakes its branch; the child's own snooze remains.
    h.wake_stream(parent);
    for id in [parent, child, grandchild] {
        assert_eq!(h.deferred_by(id), None);
    }
    assert_eq!(h.deferred_by(own), Some(own));
    assert_eq!(h.detail(own).summary.stream.snoozed_until, Some(monday));
    let log = h.core.action_log(2).unwrap();
    assert_eq!(log[0].kind, "set_attention");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

#[test]
fn descendant_activity_wakes_an_activity_snoozed_branch_but_not_a_timed_one() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let parent = h.create("Billing", None, None);
    let child = h.create("Endpoints", Some(fixture.repository), Some(parent));
    let sibling = h.create("Exports", None, Some(parent));
    let environment = h.environment(child);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(child, "Endpoints").unwrap();

    h.clock.advance_millis(1_000);
    h.snooze_stream(parent, Some(h.in_hours(1)), None);
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.changes_requested_by = vec!["ana".to_owned()];
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.deferred_by(child),
        Some(parent),
        "activity doesn't cut an inherited timed snooze short"
    );

    h.wake_stream(parent);
    h.clock.advance_millis(1_000);
    h.snooze_stream(parent, None, None);
    let fallback = h.in_hours(7 * 24);
    let snooze = h.detail(sibling).summary.status.snooze.effective.unwrap();
    assert_eq!(snooze.source.id, parent);
    assert_eq!(
        snooze.wake,
        WakeCondition::Activity {
            fallback_at: fallback
        }
    );

    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.changes_requested_by = vec!["ana".to_owned(), "bo".to_owned()];
    });
    let _report = h.core.sync_pull_requests();
    for id in [parent, child, sibling] {
        assert_eq!(h.deferred_by(id), None, "the whole branch wakes");
    }
}

#[test]
fn work_continues_while_snoozed_and_starting_a_turn_wakes_only_its_path() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let parent = h.create("Billing", Some(fixture.repository), None);
    let child = h.create("Endpoints", Some(fixture.repository), Some(parent));
    let sibling = h.create("Exports", Some(fixture.repository), Some(parent));

    // A timed snooze defers attention without stopping a working session.
    let (busy, _) = h.start_session(sibling, "hang").unwrap();
    let _working = h.wait_for_state(busy.id, SessionState::Working);
    // The session is working once Codex accepts the turn, but its start (which
    // wakes the stream's path) is recorded when Codex reports it. Snooze after.
    wait_until("the turn's start", || h.session(busy.id).turns.len() == 1);
    h.snooze_stream(parent, Some(h.in_hours(24)), None);
    let summary = h.detail(sibling).summary;
    assert_eq!(summary.effective_attention, Attention::Snoozed);
    assert_eq!(summary.working_sessions, 1);
    assert!(!summary.status.execution.is_empty());

    // Working in one child brings it and its parent back, not the sibling.
    h.clock.advance_millis(1_000);
    let (session, _) = h.start_session(child, "reply ready").unwrap();
    let _finished = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(h.deferred_by(child), None);
    assert_eq!(h.deferred_by(parent), None);
    assert_eq!(h.deferred_by(sibling), Some(parent));
    // The parent's own snooze still covers the rest of its branch.
    assert!(h.detail(parent).summary.status.snooze.own.is_some());
    // Still planning, so Planning is what the finished turn leaves next.
    assert_eq!(
        h.detail(child).summary.readiness.rule,
        mergetray_core::readiness::RuleId::Planning
    );
}
