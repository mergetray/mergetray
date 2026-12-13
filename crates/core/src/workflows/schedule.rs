//! When a workflow is due. Pure calculation over instants, so the editor's
//! preview and the scheduler use the same answers, and tests can pin them.
//!
//! Calendar schedules are local times in a named time zone; intervals are
//! elapsed time from an anchor. A local time that doesn't exist (clocks move
//! forward) is skipped; one that happens twice (clocks move back) runs once, at
//! the earlier instant.

use jiff::civil::{Date, DateTime, Time};
use jiff::tz::{AmbiguousOffset, TimeZone};

use super::{Schedule, Weekday};
use crate::error::CoreError;
use crate::time::Timestamp;

const MINUTE: i64 = 60 * 1000;
/// The shortest interval: often enough for real work, rare enough that a
/// mistake doesn't bury the sidebar in streams.
const MIN_INTERVAL_MINUTES: u32 = 5;
/// The longest interval, thirty days.
const MAX_INTERVAL_MINUTES: u32 = 30 * 24 * 60;
/// How far `latest_due` walks calendar occurrences before giving up counting.
const MAX_WALK: u32 = 10_000;

/// A validated schedule, ready to answer "when next?".
#[derive(Debug, Clone)]
pub(crate) struct Calculator {
    rule: Rule,
    zone: TimeZone,
}

#[derive(Debug, Clone)]
enum Rule {
    Once(Timestamp),
    Interval {
        anchor: Timestamp,
        period: i64,
    },
    Weekly {
        days: Vec<jiff::civil::Weekday>,
        time: Time,
    },
}

impl Calculator {
    /// Checks the schedule and its zone. `anchor` is where intervals count from.
    pub(crate) fn new(
        schedule: &Schedule,
        time_zone: &str,
        anchor: Timestamp,
    ) -> Result<Self, CoreError> {
        let zone = zone(time_zone)?;
        let rule = match schedule {
            Schedule::Once { date, time } => {
                let date = parse_date(date)?;
                let time = parse_time(time)?;
                let at = resolve(&zone, date.to_datetime(time)).ok_or_else(|| {
                    CoreError::invalid(format!(
                        "{date} {} doesn't exist in {time_zone}: the clocks skip it.",
                        time.strftime("%H:%M")
                    ))
                })?;
                Rule::Once(at)
            }
            Schedule::Interval { minutes } => {
                if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(minutes) {
                    return Err(CoreError::invalid(format!(
                        "An interval must be between {MIN_INTERVAL_MINUTES} minutes and 30 days."
                    )));
                }
                Rule::Interval {
                    anchor,
                    period: i64::from(*minutes) * MINUTE,
                }
            }
            Schedule::Weekly { days, time } => {
                if days.is_empty() {
                    return Err(CoreError::invalid("Choose at least one day."));
                }
                let mut weekdays: Vec<jiff::civil::Weekday> =
                    days.iter().copied().map(Weekday::civil).collect();
                weekdays.sort_by_key(|day| day.to_monday_one_offset());
                weekdays.dedup();
                Rule::Weekly {
                    days: weekdays,
                    time: parse_time(time)?,
                }
            }
        };
        Ok(Self { rule, zone })
    }

    /// The first occurrence strictly after `after`, if there is one.
    pub(crate) fn next_after(&self, after: Timestamp) -> Option<Timestamp> {
        match &self.rule {
            Rule::Once(at) => (*at > after).then_some(*at),
            Rule::Interval { anchor, period } => {
                let elapsed = after.as_millis().saturating_sub(anchor.as_millis());
                let periods = if elapsed < 0 {
                    1
                } else {
                    elapsed.div_euclid(*period).saturating_add(1)
                };
                Some(anchor.plus_millis(periods.saturating_mul(*period)))
            }
            Rule::Weekly { days, time } => {
                let start = civil(&self.zone, after)?.date();
                let mut date = start;
                // A weekly occurrence skipped by a clock change can put the
                // next valid occurrence two weeks after the current one.
                for _ in 0..=14 {
                    if days.contains(&date.weekday())
                        && let Some(at) = resolve(&self.zone, date.to_datetime(*time))
                        && at > after
                    {
                        return Some(at);
                    }
                    date = date.tomorrow().ok()?;
                }
                None
            }
        }
    }

    /// Given the scheduler's cursor `due` (an occurrence at or before `now`),
    /// the latest occurrence at or before `now`, and how many occurrences
    /// before it were passed over.
    pub(crate) fn latest_due(&self, due: Timestamp, now: Timestamp) -> (Timestamp, u32) {
        if let Rule::Interval { anchor, period } = &self.rule {
            // Exact arithmetic: a week away at five minutes is thousands of
            // occurrences, and none of them should be walked.
            let latest = anchor.plus_millis(
                now.as_millis()
                    .saturating_sub(anchor.as_millis())
                    .div_euclid(*period)
                    .saturating_mul(*period),
            );
            let latest = latest.max(due);
            let missed = latest
                .as_millis()
                .saturating_sub(due.as_millis())
                .div_euclid(*period);
            return (latest, u32::try_from(missed).unwrap_or(u32::MAX));
        }
        let mut latest = due;
        let mut missed = 0_u32;
        while let Some(next) = self.next_after(latest).filter(|next| *next <= now) {
            latest = next;
            missed = missed.saturating_add(1);
            if missed >= MAX_WALK {
                break;
            }
        }
        (latest, missed)
    }
}

/// An instant in `time_zone`, for display.
pub(crate) fn describe_in(time_zone: &str, at: Timestamp) -> String {
    zone(time_zone).map_or_else(
        |_error| format!("{} ms", at.as_millis()),
        |zone| describe(&zone, at),
    )
}

fn describe(zone: &TimeZone, at: Timestamp) -> String {
    jiff::Timestamp::from_millisecond(at.as_millis()).map_or_else(
        |_error| format!("{} ms", at.as_millis()),
        |instant| {
            instant
                .to_zoned_datetime(zone.clone())
                .strftime("%a %b %-d %Y, %H:%M %Z (%:z)")
                .to_string()
        },
    )
}

fn zone(time_zone: &str) -> Result<TimeZone, CoreError> {
    let name = time_zone.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("Choose a time zone."));
    }
    TimeZone::get(name).map_err(|_unknown| {
        CoreError::invalid(format!("{name} isn't a time zone MergeTray knows."))
    })
}

fn parse_date(date: &str) -> Result<Date, CoreError> {
    date.trim()
        .parse()
        .map_err(|_invalid| CoreError::invalid(format!("{date} isn't a date (YYYY-MM-DD).")))
}

fn parse_time(time: &str) -> Result<Time, CoreError> {
    let parsed: Time = time
        .trim()
        .parse()
        .map_err(|_invalid| CoreError::invalid(format!("{time} isn't a time of day (HH:MM).")))?;
    Ok(parsed
        .with()
        .second(0)
        .subsec_nanosecond(0)
        .build()
        .unwrap_or(parsed))
}

/// The local date and time of an instant.
fn civil(zone: &TimeZone, at: Timestamp) -> Option<DateTime> {
    let instant = jiff::Timestamp::from_millisecond(at.as_millis()).ok()?;
    Some(zone.to_datetime(instant))
}

/// A local time as an instant: `None` in a gap, the earlier one in a fold.
fn resolve(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    let ambiguous = zone.to_ambiguous_timestamp(local);
    if matches!(ambiguous.offset(), AmbiguousOffset::Gap { .. }) {
        return None;
    }
    let instant = ambiguous.earlier().ok()?;
    Some(Timestamp::from_millis(instant.as_millisecond()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LA: &str = "America/Los_Angeles";

    fn at(text: &str) -> Timestamp {
        let instant: jiff::Timestamp = text.parse().unwrap();
        Timestamp::from_millis(instant.as_millisecond())
    }

    fn daily(time: &str) -> Schedule {
        Schedule::Weekly {
            days: Weekday::ALL.to_vec(),
            time: time.to_owned(),
        }
    }

    fn next(calculator: &Calculator, after: &str) -> Option<String> {
        calculator
            .next_after(at(after))
            .map(|instant| describe(&calculator.zone, instant))
    }

    #[test]
    fn daily_skips_a_time_the_clocks_jump_over() {
        // Clocks in Los Angeles go from 02:00 to 03:00 on March 8, 2026.
        let calc = Calculator::new(&daily("02:30"), LA, Timestamp::from_millis(0)).unwrap();
        // 04:00 on Saturday the 7th: Sunday's 02:30 doesn't exist.
        assert_eq!(
            next(&calc, "2026-03-07T12:00:00Z").unwrap(),
            "Mon Mar 9 2026, 02:30 PDT (-07:00)"
        );
    }

    #[test]
    fn a_repeated_local_time_runs_once_at_the_earlier_instant() {
        // 01:30 happens twice in Los Angeles on November 1, 2026.
        let calc = Calculator::new(&daily("01:30"), LA, Timestamp::from_millis(0)).unwrap();
        let first = calc.next_after(at("2026-11-01T07:00:00Z")).unwrap();
        assert_eq!(
            describe(&calc.zone, first),
            "Sun Nov 1 2026, 01:30 PDT (-07:00)"
        );
        // After the first, the next is the following day, not the second 01:30.
        let second = calc.next_after(first).unwrap();
        assert_eq!(
            describe(&calc.zone, second),
            "Mon Nov 2 2026, 01:30 PST (-08:00)"
        );
    }

    #[test]
    fn calendar_time_is_not_elapsed_time() {
        // Daily at 09:00 stays at 09:00 local across the change; 24 hours doesn't.
        let calc = Calculator::new(&daily("09:00"), LA, Timestamp::from_millis(0)).unwrap();
        let before = calc.next_after(at("2026-03-07T12:00:00Z")).unwrap();
        let after = calc.next_after(before).unwrap();
        assert_eq!(after.as_millis() - before.as_millis(), 23 * 60 * MINUTE);

        let anchor = at("2026-03-07T17:00:00Z");
        let every_day =
            Calculator::new(&Schedule::Interval { minutes: 24 * 60 }, LA, anchor).unwrap();
        let first = every_day.next_after(anchor).unwrap();
        assert_eq!(first.as_millis() - anchor.as_millis(), 24 * 60 * MINUTE);
        assert_eq!(
            describe(&every_day.zone, first),
            "Sun Mar 8 2026, 10:00 PDT (-07:00)"
        );
    }

    #[test]
    fn latest_due_counts_what_was_passed_over() {
        let anchor = at("2026-09-27T00:00:00Z");
        let hourly = Calculator::new(&Schedule::Interval { minutes: 60 }, "UTC", anchor).unwrap();
        let due = at("2026-09-27T01:00:00Z");
        assert_eq!(
            hourly.latest_due(due, at("2026-09-27T05:30:00Z")),
            (at("2026-09-27T05:00:00Z"), 4)
        );

        let calc = Calculator::new(&daily("09:00"), "UTC", anchor).unwrap();
        assert_eq!(
            calc.latest_due(at("2026-09-27T09:00:00Z"), at("2026-09-30T10:00:00Z")),
            (at("2026-09-30T09:00:00Z"), 3)
        );
    }
}
