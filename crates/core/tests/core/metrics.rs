//! Metrics: counts over a period, where work waits now, and agent usage.

use mergetray_core::metrics::{Metrics, MetricsQuery};

use super::*;

const DAY: i64 = 24 * HOUR;

pub(super) fn metrics(h: &Harness, days: u32, repository_id: Option<RepositoryId>) -> Metrics {
    h.core
        .metrics(&MetricsQuery {
            days,
            repository_id,
            utc_offset_minutes: 0,
        })
        .unwrap()
}

#[test]
fn streams_and_pull_requests_count_in_their_period() {
    let mut h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Ship it", Some(fixture.repository), None);

    h.clock.advance_millis(2 * DAY);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let number = h.open_pr(stream, "Ship it").unwrap().snapshot.number;
    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.checks.failing = vec!["test".to_owned()];
    });
    let _failed = h.core.sync_pull_requests();
    h.clock.advance_millis(HOUR);
    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Passing;
        pr.checks.failing.clear();
        pr.state = PullRequestState::Merged;
    });
    let _merged = h.core.sync_pull_requests();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    // Registered after syncing: the fake GitHub would offer it the same pull request.
    let other = h.register("https://github.com/acme/gadgets");
    let _elsewhere = h.create("Elsewhere", Some(other), None);

    let all = metrics(&h, 7, None);
    assert_eq!(all.current.streams_started, 2);
    assert_eq!(all.current.streams_finished, 1);
    assert_eq!(all.current.pull_requests_merged, 1);
    assert_eq!(all.current.median_time_to_finish, Some(2 * DAY + HOUR));
    assert_eq!(all.previous.streams_finished, 0);
    assert_eq!(all.flow.checks_failed, 1);
    assert_eq!(all.flow.pull_requests_with_failed_checks, 1);
    assert_eq!(all.flow.merged_without_failures, 0);
    assert_eq!(all.flow.median_time_to_merge, Some(HOUR));
    assert_eq!(all.series.len(), 7);
    let finished: u32 = all
        .series
        .iter()
        .map(|bucket| bucket.totals.streams_finished)
        .sum();
    assert_eq!(finished, 1, "each finish lands in one day");
    assert!(
        all.wins.iter().any(|win| win.id == "finished"),
        "{:?}",
        all.wins
    );

    // One repository counts only its own streams.
    let widgets = metrics(&h, 7, Some(fixture.repository));
    assert_eq!(widgets.current.streams_started, 1);
    assert_eq!(metrics(&h, 7, Some(other)).current.streams_finished, 0);

    // A week on, the finish belongs to the period before.
    h.clock.advance_millis(8 * DAY);
    let later = metrics(&h, 7, None);
    assert_eq!(later.current.streams_finished, 0);
    assert_eq!(later.previous.streams_finished, 1);
}
