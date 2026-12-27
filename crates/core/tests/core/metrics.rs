//! Metrics: counts over a period, where work waits now, and agent usage.

use mergetray_core::metrics::{Metrics, MetricsGrain, MetricsQuery};

use super::*;

const DAY: i64 = 24 * HOUR;

pub(super) fn metrics(h: &Harness, days: u32, repository_id: Option<RepositoryId>) -> Metrics {
    metrics_for(h, days, repository_id, None)
}

fn metrics_by(h: &Harness, days: u32, grain: MetricsGrain) -> Metrics {
    metrics_for(h, days, None, Some(grain))
}

fn metrics_for(
    h: &Harness,
    days: u32,
    repository_id: Option<RepositoryId>,
    grain: Option<MetricsGrain>,
) -> Metrics {
    h.core
        .metrics(&MetricsQuery {
            days,
            repository_id,
            utc_offset_minutes: 0,
            grain,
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

#[test]
fn a_grain_sets_how_the_period_is_divided() {
    let h = harness();

    // Without one, a month goes by day and anything longer by week.
    let month = metrics(&h, 30, None);
    assert_eq!((month.grain, month.series.len()), (MetricsGrain::Day, 30));
    let quarter = metrics(&h, 90, None);
    assert_eq!(
        (quarter.grain, quarter.series.len()),
        (MetricsGrain::Week, 13)
    );

    // A year by day has a bucket for every day.
    let year = metrics_by(&h, 365, MetricsGrain::Day);
    assert_eq!((year.grain, year.series.len()), (MetricsGrain::Day, 365));
    assert_eq!(year.end.as_millis() - year.start.as_millis(), 365 * DAY);

    // A month by week rounds up to whole weeks, as longer periods always have.
    let weekly = metrics_by(&h, 30, MetricsGrain::Week);
    assert_eq!((weekly.grain, weekly.series.len()), (MetricsGrain::Week, 5));
    assert_eq!(weekly.end, month.end);
}

#[test]
fn months_and_quarters_follow_the_calendar() {
    let h = harness();

    // 90 days by month start on the first of the month the period starts in,
    // so the first bar is a whole month, and each bucket starts on a first.
    let monthly = metrics_by(&h, 90, MetricsGrain::Month);
    assert_eq!(monthly.grain, MetricsGrain::Month);
    assert!(
        (3..=5).contains(&monthly.series.len()),
        "{}",
        monthly.series.len()
    );
    assert!(monthly.end.as_millis() - monthly.start.as_millis() >= 90 * DAY);
    for pair in monthly.series.windows(2) {
        let [first, second] = pair else { continue };
        let days = (second.start.as_millis() - first.start.as_millis()) / DAY;
        assert!((28..=31).contains(&days), "a month of {days} days");
    }

    // A year by quarter starts at a quarter's first day: 4 or 5 buckets, each
    // 90 to 92 days but the current one.
    let quarterly = metrics_by(&h, 365, MetricsGrain::Quarter);
    assert!(
        (4..=5).contains(&quarterly.series.len()),
        "{}",
        quarterly.series.len()
    );
    for pair in quarterly.series.windows(2) {
        let [first, second] = pair else { continue };
        let days = (second.start.as_millis() - first.start.as_millis()) / DAY;
        assert!((90..=92).contains(&days), "a quarter of {days} days");
    }
}

#[test]
fn totals_cover_the_exact_period_whatever_the_grain() {
    let h = harness();
    let stream = h.create("Ship it", None, None);
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    // 32 days on, the finish is outside the last 30 days but inside the first
    // week of the 35 days that 30 days by week chart.
    h.clock.advance_millis(32 * DAY);

    let daily = metrics_by(&h, 30, MetricsGrain::Day);
    let weekly = metrics_by(&h, 30, MetricsGrain::Week);
    for period in [&daily, &weekly] {
        assert_eq!(period.end.as_millis() - period.start.as_millis(), 30 * DAY);
        assert_eq!(period.current.streams_finished, 0);
        assert_eq!(period.previous.streams_finished, 1);
    }
    assert_eq!(weekly.current, daily.current);
    assert_eq!(weekly.previous, daily.previous);
    assert_eq!(weekly.elapsed_time, daily.elapsed_time);

    // The chart still reaches back to a whole first week, so it shows the finish.
    assert_eq!(weekly.series.len(), 5);
    let first = weekly.series.first().unwrap();
    assert_eq!(weekly.end.as_millis() - first.start.as_millis(), 35 * DAY);
    let charted: u32 = weekly
        .series
        .iter()
        .map(|bucket| bucket.totals.streams_finished)
        .sum();
    assert_eq!(charted, 1);

    // Months and quarters reach back to the calendar, not the totals.
    for grain in [MetricsGrain::Month, MetricsGrain::Quarter] {
        let calendar = metrics_by(&h, 90, grain);
        assert_eq!(
            calendar.end.as_millis() - calendar.start.as_millis(),
            90 * DAY
        );
        let first = calendar.series.first().unwrap();
        assert!(first.start <= calendar.start);
        assert_eq!(
            calendar.current,
            metrics_by(&h, 90, MetricsGrain::Day).current
        );
    }
}
