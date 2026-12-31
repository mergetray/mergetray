//! Metrics: how work moved over a period, where it waited, and what the
//! agents used. Historical only; other views show what's happening now. Read-only, computed from recorded facts each time it's asked,
//! like readiness. The observations it offers (`insights`) are deterministic
//! rules over those numbers; no model runs.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{Attention, StreamOrigin};
use crate::error::CoreError;
use crate::ids::{PullRequestId, RepositoryId, SessionId};
use crate::service::Core;
use crate::sessions::claude::model_display_name;
use crate::sessions::usage::base_model;
use crate::sessions::{SessionProvider, TurnStatus};
use crate::time::Timestamp;

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// Without a grain, periods up to this many days are shown day by day; longer
/// ones by week.
const DAILY_UP_TO: u32 = 31;

/// How the period's series is divided. Months and quarters follow the
/// calendar in the person's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum MetricsGrain {
    Day,
    Week,
    Month,
    Quarter,
}

impl MetricsGrain {
    /// Without a choice: by day up to 31 days, by week beyond.
    const fn default_for(days: u32) -> Self {
        if days <= DAILY_UP_TO {
            Self::Day
        } else {
            Self::Week
        }
    }

    /// A bucket's length in days, or its length in months for calendar grains.
    const fn step(self) -> Step {
        match self {
            Self::Day => Step::Days(1),
            Self::Week => Step::Days(7),
            Self::Month => Step::Months(1),
            Self::Quarter => Step::Months(3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Days(u32),
    Months(i64),
}

/// What to measure: the last `days` days up to the end of today, in the
/// person's time zone, for one repository or all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetricsQuery {
    pub days: u32,
    pub repository_id: Option<RepositoryId>,
    /// The person's offset from UTC, in minutes east (UTC+2 is 120), so days
    /// start at their midnight.
    pub utc_offset_minutes: i32,
    /// Days, weeks, months or quarters. Without one, periods up to 31 days go
    /// by day and longer ones by week.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub grain: Option<MetricsGrain>,
}

/// Token counts. Input includes cached input; output includes reasoning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Tokens {
    #[ts(type = "number")]
    pub input: i64,
    #[ts(type = "number")]
    pub cached_input: i64,
    #[ts(type = "number")]
    pub output: i64,
    #[ts(type = "number")]
    pub reasoning: i64,
}

impl Tokens {
    pub const fn total(&self) -> i64 {
        self.input.saturating_add(self.output)
    }

    fn add(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.cached_input = self.cached_input.saturating_add(other.cached_input);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
    }
}

/// Counts for one stretch of time. Durations are milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PeriodTotals {
    /// Streams created, not counting pull requests that sync brought in.
    pub streams_started: u32,
    /// Streams marked done (and still done), not counting synced pull requests.
    pub streams_finished: u32,
    /// Streams sync created for pull requests (often teammates'), finished.
    pub synced_finished: u32,
    pub pull_requests_merged: u32,
    pub sessions_started: u32,
    pub turns_finished: u32,
    pub tokens: Tokens,
    /// From creation to done, for the streams finished.
    #[ts(type = "number | null")]
    pub median_time_to_finish: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetricsBucket {
    pub start: Timestamp,
    /// Time covered by at least one turn in this bucket, in milliseconds.
    #[ts(type = "number")]
    pub agent_running_time: i64,
    /// Elapsed time in this bucket, excluding time after now, in milliseconds.
    #[ts(type = "number")]
    pub elapsed_time: i64,
    pub totals: PeriodTotals,
    /// Each model's share of this stretch, most tokens first.
    pub models: Vec<ModelUsage>,
}

/// One model's share of the work in the period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelUsage {
    pub provider: SessionProvider,
    /// As the agent reports it; empty when it didn't say.
    pub model: String,
    pub name: String,
    pub sessions_started: u32,
    pub turns_finished: u32,
    pub tokens: Tokens,
}

/// Where time went in the period. Durations are milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetricsFlow {
    /// Time agents spent on turns that finished in the period.
    #[ts(type = "number")]
    pub agent_working: i64,
    #[ts(type = "number | null")]
    pub median_turn: Option<i64>,
    /// From an agent finishing a turn to the next prompt in that session.
    #[ts(type = "number | null")]
    pub median_response: Option<i64>,
    pub responses: u32,
    pub turns_completed: u32,
    pub turns_interrupted: u32,
    pub turns_failed: u32,
    /// Agent requests a person approved or declined in MergeTray.
    pub approvals: u32,
    #[ts(type = "number | null")]
    pub median_approval: Option<i64>,
    pub checks_failed: u32,
    pub pull_requests_with_failed_checks: u32,
    pub changes_requested: u32,
    /// Merged pull requests whose checks never failed.
    pub merged_without_failures: u32,
    /// From a pull request joining MergeTray to merging.
    #[ts(type = "number | null")]
    pub median_time_to_merge: Option<i64>,
}

/// Something worth noticing in the numbers, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Insight {
    /// Stable, for telling insights apart.
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Metrics {
    /// The selected period: exactly `days` days, ending at the person's next
    /// midnight. Totals, comparisons, flow and insights cover only this.
    pub start: Timestamp,
    pub end: Timestamp,
    /// How `series` is divided: the query's grain, or the default for its days.
    pub grain: MetricsGrain,
    /// Wall-clock time covered by at least one recorded turn, including ongoing
    /// turns and waits for approval or input. Overlapping turns count once.
    #[ts(type = "number")]
    pub agent_running_time: i64,
    /// Time from the period's start to now, excluding the rest of today.
    #[ts(type = "number")]
    pub elapsed_time: i64,
    pub current: PeriodTotals,
    /// The same length of time just before, for comparison.
    pub previous: PeriodTotals,
    /// Oldest first. The first bucket is whole, so it can start before
    /// `start`: weeks round back to whole weeks, months and quarters to the
    /// first of the month or quarter.
    pub series: Vec<MetricsBucket>,
    /// Most tokens first.
    pub models: Vec<ModelUsage>,
    pub flow: MetricsFlow,
    /// When token counts start: the earliest recorded. Older sessions have none.
    pub tokens_since: Option<Timestamp>,
    pub wins: Vec<Insight>,
    pub opportunities: Vec<Insight>,
}

/// The measured stretch of time and how it's divided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    /// The selected period's start: exactly the query's days before `end`.
    start: Timestamp,
    end: Timestamp,
    /// Where the series starts, at or before `start`, so its first bucket is
    /// whole.
    series_start: Timestamp,
    grain: MetricsGrain,
    /// The person's offset from UTC, in milliseconds, for calendar buckets.
    offset: i64,
}

impl Window {
    /// Ends at the person's next midnight and starts the query's days before.
    /// The series reaches further back to a whole first bucket: days and weeks
    /// count whole buckets back from the end; months and quarters start at the
    /// first of the month (or quarter) the period's first day falls in, so
    /// every bucket but the current one is whole.
    fn new(query: &MetricsQuery, now: Timestamp) -> Result<Self, CoreError> {
        if !(1..=366).contains(&query.days) {
            return Err(CoreError::invalid("Metrics cover 1 to 366 days."));
        }
        if !(-14 * 60..=14 * 60).contains(&query.utc_offset_minutes) {
            return Err(CoreError::invalid(
                "The time zone offset must be within 14 hours of UTC.",
            ));
        }
        let offset = i64::from(query.utc_offset_minutes).saturating_mul(MINUTE);
        let local = now.as_millis().saturating_add(offset);
        let end = local
            .div_euclid(DAY)
            .saturating_add(1)
            .saturating_mul(DAY)
            .saturating_sub(offset);
        let grain = query
            .grain
            .unwrap_or_else(|| MetricsGrain::default_for(query.days));
        let start = end.saturating_sub(i64::from(query.days).saturating_mul(DAY));
        let series_start = match grain.step() {
            Step::Days(step) => {
                let length = query.days.div_ceil(step).saturating_mul(step);
                end.saturating_sub(i64::from(length).saturating_mul(DAY))
            }
            Step::Months(step) => {
                let first_day = start.saturating_add(offset).div_euclid(DAY);
                let (year, month) = civil_from_days(first_day);
                // Back to the first month of its step: January, April, July
                // or October for quarters.
                let month = (month - 1) / step * step + 1;
                days_from_civil(year, month)
                    .saturating_mul(DAY)
                    .saturating_sub(offset)
            }
        };
        Ok(Self {
            start: Timestamp::from_millis(start),
            end: Timestamp::from_millis(end),
            series_start: Timestamp::from_millis(series_start),
            grain,
            offset,
        })
    }

    /// Where the bucket that starts at `start` ends.
    fn next(&self, start: Timestamp) -> Timestamp {
        match self.grain.step() {
            Step::Days(step) => start.plus_millis(i64::from(step).saturating_mul(DAY)),
            Step::Months(step) => {
                let day = start
                    .as_millis()
                    .saturating_add(self.offset)
                    .div_euclid(DAY);
                let (year, month) = civil_from_days(day);
                let index = month - 1 + step;
                let next = days_from_civil(year + index.div_euclid(12), index.rem_euclid(12) + 1);
                Timestamp::from_millis(next.saturating_mul(DAY).saturating_sub(self.offset))
            }
        }
    }

    const fn length(&self) -> i64 {
        self.end.as_millis().saturating_sub(self.start.as_millis())
    }

    fn previous(&self) -> Span {
        Span {
            start: self.start.plus_millis(-self.length()),
            end: self.start,
        }
    }

    fn span(&self) -> Span {
        Span {
            start: self.start,
            end: self.end,
        }
    }

    fn buckets(&self) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut start = self.series_start;
        while start < self.end {
            let end = self.next(start).min(self.end);
            spans.push(Span { start, end });
            start = end;
        }
        spans
    }
}

/// Days since 1970-01-01 of the first of a month (1–12), in the proleptic
/// Gregorian calendar (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    // Months counted from March, so a leap day falls at the end of the year.
    let from_march = (month + 9) % 12;
    let day_of_year = (153 * from_march + 2) / 5;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The year and month (1–12) a day since 1970-01-01 falls in (Howard
/// Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * day_of_year + 2) / 153;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month)
}

/// A half-open stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    start: Timestamp,
    end: Timestamp,
}

impl Span {
    fn contains(self, at: Timestamp) -> bool {
        self.start <= at && at < self.end
    }
}

fn millis_between(from: Timestamp, to: Timestamp) -> i64 {
    to.as_millis().saturating_sub(from.as_millis())
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn median(mut values: Vec<i64>) -> Option<i64> {
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

// ---- recorded facts ---------------------------------------------------------

struct StreamFact {
    origin: StreamOrigin,
    created_at: Timestamp,
    /// When it was marked done, if it's done now.
    finished_at: Option<Timestamp>,
}

struct SessionFact {
    provider: SessionProvider,
    model: String,
    created_at: Timestamp,
}

struct TurnFact {
    session_id: SessionId,
    status: TurnStatus,
    started_at: Timestamp,
    completed_at: Option<Timestamp>,
}

struct UsageFact {
    session_id: SessionId,
    model: String,
    tokens: Tokens,
    recorded_at: Timestamp,
}

struct PullRequestFact {
    attached_at: Timestamp,
    merged_at: Option<Timestamp>,
    /// When checks failed and when changes were requested, in order.
    checks_failed: Vec<Timestamp>,
    changes_requested: Vec<Timestamp>,
}

/// Everything metrics count, for one repository or all.
struct Facts {
    streams: Vec<StreamFact>,
    sessions: HashMap<SessionId, SessionFact>,
    turns: Vec<TurnFact>,
    usage: Vec<UsageFact>,
    tokens_since: Option<Timestamp>,
    pull_requests: Vec<PullRequestFact>,
    /// (requested, answered)
    approvals: Vec<(Timestamp, Timestamp)>,
}

/// Restricts a query on `s` (streams) to the repository, when there is one.
const IN_REPOSITORY: &str = "(?1 IS NULL OR s.repository_id = ?1)";

impl Facts {
    fn load(
        conn: &Connection,
        repository: Option<RepositoryId>,
        window: Window,
    ) -> Result<Self, CoreError> {
        let earliest = window.previous().start.min(window.series_start);
        let streams = load_streams(conn, repository)?;
        let sessions = load_sessions(conn, repository)?;
        let turns = load_turns(conn, &sessions, earliest, window.span())?;
        let tokens_since = load_tokens_since(conn, repository)?;
        let usage = load_usage(conn, &sessions, earliest, window.end)?;
        let pull_requests = load_pull_requests(conn, repository)?;
        let approvals = load_approvals(conn, &sessions, window.span())?;
        Ok(Self {
            streams,
            sessions,
            turns,
            usage,
            tokens_since,
            pull_requests,
            approvals,
        })
    }
}

fn load_streams(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<StreamFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT s.origin, s.attention, s.created_at, s.updated_at,
                CASE WHEN s.attention = 'done' THEN (
                    SELECT MAX(e.occurred_at) FROM events e
                    WHERE e.stream_id = s.id AND e.kind = 'attention_changed'
                      AND json_extract(e.payload_json, '$.to') = 'done'
                ) END
         FROM streams s WHERE s.origin != 'oracle' AND {IN_REPOSITORY}"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
        let attention: Attention = row.get(1)?;
        let updated_at: Timestamp = row.get(3)?;
        let done_at: Option<Timestamp> = row.get(4)?;
        Ok(StreamFact {
            origin: row.get(0)?,
            created_at: row.get(2)?,
            finished_at: (attention == Attention::Done).then(|| done_at.unwrap_or(updated_at)),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_sessions(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<HashMap<SessionId, SessionFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT x.id, x.provider, x.model, x.created_at
         FROM sessions x JOIN streams s ON s.id = x.stream_id WHERE s.origin != 'oracle' AND {IN_REPOSITORY}"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
        let model: Option<String> = row.get(2)?;
        Ok((
            row.get(0)?,
            SessionFact {
                provider: row.get(1)?,
                model: base_model(model.as_deref().unwrap_or_default()).to_owned(),
                created_at: row.get(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_turns(
    conn: &Connection,
    sessions: &HashMap<SessionId, SessionFact>,
    earliest: Timestamp,
    current_span: Span,
) -> Result<Vec<TurnFact>, CoreError> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    // Two disjoint range scans on covering index `session_turns_completed`
    // skip historical turns and avoid per-turn joins to sessions/streams.
    // `sessions` is already scoped to non-oracle streams (and repository).
    let mut turns = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT session_id, status, started_at, completed_at
         FROM session_turns
         WHERE completed_at IS NULL
         UNION ALL
         SELECT session_id, status, started_at, completed_at
         FROM session_turns
         WHERE completed_at >= ?1",
    )?;
    let rows = statement.query_map(params![earliest], |row| {
        Ok(TurnFact {
            session_id: row.get(0)?,
            status: row.get(1)?,
            started_at: row.get(2)?,
            completed_at: row.get(3)?,
        })
    })?;
    for row in rows {
        let turn = row?;
        if sessions.contains_key(&turn.session_id) {
            turns.push(turn);
        }
    }

    sort_turns(&mut turns);

    // If a session's first loaded turn starts inside the current period, fetch
    // its immediately preceding turn (if any completed before `earliest`) so
    // `flow.responses` measures handoffs across long idle gaps accurately.
    let has_older_turns: bool = conn
        .prepare_cached(
            "SELECT EXISTS(
                 SELECT 1 FROM session_turns
                 WHERE completed_at IS NOT NULL AND completed_at < ?1
             )",
        )?
        .query_row(params![earliest], |row| row.get(0))?;
    if has_older_turns {
        let mut predecessors = Vec::new();
        let mut predecessor_stmt = conn.prepare_cached(
            "SELECT status, started_at, completed_at
             FROM session_turns
             WHERE session_id = ?1
               AND completed_at IS NOT NULL
               AND completed_at < ?2
               AND started_at <= ?3
             ORDER BY started_at DESC
             LIMIT 1",
        )?;
        let mut last_session: Option<SessionId> = None;
        for turn in &turns {
            if last_session == Some(turn.session_id) {
                continue;
            }
            last_session = Some(turn.session_id);
            if !current_span.contains(turn.started_at) {
                continue;
            }
            let predecessor = predecessor_stmt
                .query_row(params![turn.session_id, earliest, turn.started_at], |row| {
                    Ok(TurnFact {
                        session_id: turn.session_id,
                        status: row.get(0)?,
                        started_at: row.get(1)?,
                        completed_at: row.get(2)?,
                    })
                })
                .optional()?;
            if let Some(previous) = predecessor {
                predecessors.push(previous);
            }
        }
        if !predecessors.is_empty() {
            turns.extend(predecessors);
            sort_turns(&mut turns);
        }
    }

    Ok(turns)
}

fn sort_turns(turns: &mut [TurnFact]) {
    turns.sort_unstable_by(|a, b| {
        a.session_id
            .cmp(&b.session_id)
            .then(a.started_at.cmp(&b.started_at))
            .then_with(|| {
                // Keep completed predecessors before same-timestamp follow-ups.
                match (a.completed_at, b.completed_at) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
            })
    });
}

fn load_tokens_since(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Option<Timestamp>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT u.recorded_at
         FROM session_usage u INDEXED BY session_usage_recorded
         JOIN sessions x ON x.id = u.session_id
         JOIN streams s ON s.id = x.stream_id
         WHERE s.origin != 'oracle' AND {IN_REPOSITORY}
         ORDER BY u.recorded_at ASC
         LIMIT 1"
    ))?;
    Ok(statement
        .query_row(params![repository], |row| row.get(0))
        .optional()?)
}

fn load_usage(
    conn: &Connection,
    sessions: &HashMap<SessionId, SessionFact>,
    earliest: Timestamp,
    end: Timestamp,
) -> Result<Vec<UsageFact>, CoreError> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let mut usage = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT session_id, model, input_tokens, cached_input_tokens, output_tokens,
                reasoning_tokens, recorded_at
         FROM session_usage
         WHERE recorded_at >= ?1 AND recorded_at < ?2",
    )?;
    let rows = statement.query_map(params![earliest, end], |row| {
        Ok(UsageFact {
            session_id: row.get(0)?,
            model: row.get(1)?,
            tokens: Tokens {
                input: row.get(2)?,
                cached_input: row.get(3)?,
                output: row.get(4)?,
                reasoning: row.get(5)?,
            },
            recorded_at: row.get(6)?,
        })
    })?;
    for row in rows {
        let fact = row?;
        if sessions.contains_key(&fact.session_id) {
            usage.push(fact);
        }
    }
    Ok(usage)
}

fn load_pull_requests(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<PullRequestFact>, CoreError> {
    let mut by_id: HashMap<PullRequestId, PullRequestFact> = {
        let mut statement = conn.prepare(&format!(
            "SELECT p.id, p.created_at FROM pull_requests p
             JOIN streams s ON s.id = p.stream_id WHERE {IN_REPOSITORY}"
        ))?;
        let rows = statement.query_map(params![repository], |row| {
            Ok((
                row.get(0)?,
                PullRequestFact {
                    attached_at: row.get(1)?,
                    merged_at: None,
                    checks_failed: Vec::new(),
                    changes_requested: Vec::new(),
                },
            ))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    if by_id.is_empty() {
        return Ok(Vec::new());
    }
    let mut apply_change = |pull_request_id: PullRequestId, change_type: &str, at: Timestamp| {
        let Some(fact) = by_id.get_mut(&pull_request_id) else {
            return;
        };
        match change_type {
            "merged" => {
                if fact.merged_at.is_none_or(|previous| at >= previous) {
                    fact.merged_at = Some(at);
                }
            }
            "checks_failed" => fact.checks_failed.push(at),
            "changes_requested" => fact.changes_requested.push(at),
            _ => {}
        }
    };
    if let Some(repository_id) = repository {
        let mut statement = conn.prepare_cached(
            "SELECT c.pull_request_id, c.change_type, c.occurred_at
             FROM streams s
             JOIN pull_request_metric_changes c ON c.stream_id = s.id
             WHERE s.repository_id = ?1",
        )?;
        let rows = statement.query_map(params![repository_id], |row| {
            Ok((
                row.get::<_, PullRequestId>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Timestamp>(2)?,
            ))
        })?;
        for row in rows {
            let (pull_request_id, change_type, at) = row?;
            apply_change(pull_request_id, &change_type, at);
        }
    } else {
        let mut statement = conn.prepare_cached(
            "SELECT pull_request_id, change_type, occurred_at
             FROM pull_request_metric_changes",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, PullRequestId>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Timestamp>(2)?,
            ))
        })?;
        for row in rows {
            let (pull_request_id, change_type, at) = row?;
            apply_change(pull_request_id, &change_type, at);
        }
    }
    Ok(by_id.into_values().collect())
}

fn load_approvals(
    conn: &Connection,
    sessions: &HashMap<SessionId, SessionFact>,
    current_span: Span,
) -> Result<Vec<(Timestamp, Timestamp)>, CoreError> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let mut approvals = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT session_id, created_at, resolved_at
         FROM approvals
         WHERE status IN ('accepted', 'declined')
           AND resolved_at >= ?1 AND resolved_at < ?2",
    )?;
    let rows = statement.query_map(params![current_span.start, current_span.end], |row| {
        Ok((
            row.get::<_, SessionId>(0)?,
            row.get::<_, Timestamp>(1)?,
            row.get::<_, Timestamp>(2)?,
        ))
    })?;
    for row in rows {
        let (session_id, created_at, resolved_at) = row?;
        if sessions.contains_key(&session_id) {
            approvals.push((created_at, resolved_at));
        }
    }
    Ok(approvals)
}

// ---- computing --------------------------------------------------------------

/// Whether the person made the stream, rather than sync for a pull request.
fn own(stream: &StreamFact) -> bool {
    stream.origin != StreamOrigin::PullRequestSync
}

fn period_totals(facts: &Facts, span: Span) -> PeriodTotals {
    let finished: Vec<&StreamFact> = facts
        .streams
        .iter()
        .filter(|stream| stream.finished_at.is_some_and(|at| span.contains(at)))
        .collect();
    let mut tokens = Tokens::default();
    for usage in facts.usage.iter().filter(|u| span.contains(u.recorded_at)) {
        tokens.add(&usage.tokens);
    }
    PeriodTotals {
        streams_started: count(
            facts
                .streams
                .iter()
                .filter(|stream| own(stream) && span.contains(stream.created_at))
                .count(),
        ),
        streams_finished: count(finished.iter().filter(|stream| own(stream)).count()),
        synced_finished: count(finished.iter().filter(|stream| !own(stream)).count()),
        pull_requests_merged: count(
            facts
                .pull_requests
                .iter()
                .filter(|pr| pr.merged_at.is_some_and(|at| span.contains(at)))
                .count(),
        ),
        sessions_started: count(
            facts
                .sessions
                .values()
                .filter(|session| span.contains(session.created_at))
                .count(),
        ),
        turns_finished: count(
            facts
                .turns
                .iter()
                .filter(|turn| turn.completed_at.is_some_and(|at| span.contains(at)))
                .count(),
        ),
        tokens,
        median_time_to_finish: median(
            finished
                .iter()
                .filter(|stream| own(stream))
                .filter_map(|stream| {
                    stream
                        .finished_at
                        .map(|at| millis_between(stream.created_at, at))
                })
                .collect(),
        ),
    }
}

#[derive(Default)]
struct ModelCounts {
    sessions_started: u32,
    turns_finished: u32,
    tokens: Tokens,
}

#[derive(Default)]
struct BucketAcc<'a> {
    streams_started: u32,
    streams_finished: u32,
    synced_finished: u32,
    pull_requests_merged: u32,
    sessions_started: u32,
    turns_finished: u32,
    tokens: Tokens,
    finish_times: Vec<i64>,
    by_model: HashMap<(SessionProvider, &'a str), ModelCounts>,
}

fn finish_model_usage(by_model: HashMap<(SessionProvider, &str), ModelCounts>) -> Vec<ModelUsage> {
    let mut models: Vec<ModelUsage> = by_model
        .into_iter()
        .map(|((provider, model), counts)| ModelUsage {
            provider,
            model: model.to_owned(),
            name: model_name(provider, model),
            sessions_started: counts.sessions_started,
            turns_finished: counts.turns_finished,
            tokens: counts.tokens,
        })
        .collect();
    models.sort_by(|a, b| {
        b.tokens
            .total()
            .cmp(&a.tokens.total())
            .then(b.sessions_started.cmp(&a.sessions_started))
            .then(a.name.cmp(&b.name))
    });
    models
}

fn model_usage(facts: &Facts, span: Span) -> Vec<ModelUsage> {
    let mut by_model: HashMap<(SessionProvider, &str), ModelCounts> = HashMap::new();
    for session in facts.sessions.values() {
        if span.contains(session.created_at) {
            let entry = by_model
                .entry((session.provider, session.model.as_str()))
                .or_default();
            entry.sessions_started = entry.sessions_started.saturating_add(1);
        }
    }
    for turn in &facts.turns {
        if turn.completed_at.is_some_and(|at| span.contains(at))
            && let Some(session) = facts.sessions.get(&turn.session_id)
        {
            let entry = by_model
                .entry((session.provider, session.model.as_str()))
                .or_default();
            entry.turns_finished = entry.turns_finished.saturating_add(1);
        }
    }
    for recorded in &facts.usage {
        if span.contains(recorded.recorded_at)
            && let Some(session) = facts.sessions.get(&recorded.session_id)
        {
            let entry = by_model
                .entry((session.provider, recorded.model.as_str()))
                .or_default();
            entry.tokens.add(&recorded.tokens);
        }
    }
    finish_model_usage(by_model)
}

fn model_name(provider: SessionProvider, model: &str) -> String {
    if model.is_empty() {
        return format!("{} (model not reported)", provider.name());
    }
    match provider {
        SessionProvider::ClaudeCode => {
            model_display_name(model).unwrap_or_else(|| model.to_owned())
        }
        SessionProvider::Codex | SessionProvider::Pi | SessionProvider::Antigravity => {
            model.to_owned()
        }
    }
}

fn bucket_index(buckets: &[Span], at: Timestamp) -> Option<usize> {
    let first = buckets.first()?;
    let last = buckets.last()?;
    if at < first.start || at >= last.end {
        return None;
    }
    let idx = buckets.partition_point(|span| span.end <= at);
    buckets
        .get(idx)
        .filter(|span| span.contains(at))
        .map(|_| idx)
}

/// Disjoint sorted union of turn spans clipped to `[start, end]`.
fn merged_turn_intervals(
    turns: &[TurnFact],
    start: Timestamp,
    end: Timestamp,
) -> Vec<(Timestamp, Timestamp)> {
    if start >= end {
        return Vec::new();
    }
    let mut intervals: Vec<(Timestamp, Timestamp)> = turns
        .iter()
        .map(|turn| {
            (
                turn.started_at.max(start),
                turn.completed_at.unwrap_or(end).min(end),
            )
        })
        .filter(|(s, e)| s < e)
        .collect();
    intervals.sort_unstable();
    let mut merged: Vec<(Timestamp, Timestamp)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        if let Some((_, last_end)) = merged.last_mut()
            && s <= *last_end
        {
            if e > *last_end {
                *last_end = e;
            }
        } else {
            merged.push((s, e));
        }
    }
    merged
}

/// Total milliseconds covered by disjoint sorted `merged` intervals within `span`.
fn merged_running_time(merged: &[(Timestamp, Timestamp)], span: Span) -> i64 {
    if span.start >= span.end {
        return 0;
    }
    let start_idx = merged.partition_point(|&(_, end)| end <= span.start);
    let mut total = 0_i64;
    for &(s, e) in merged.get(start_idx..).unwrap_or_default() {
        if s >= span.end {
            break;
        }
        total = total.saturating_add(millis_between(s.max(span.start), e.min(span.end)));
    }
    total
}

/// Total running milliseconds for every contiguous sorted bucket in one linear sweep.
fn bucket_running_times(
    merged: &[(Timestamp, Timestamp)],
    buckets: &[Span],
    now: Timestamp,
) -> Vec<i64> {
    let mut times = vec![0_i64; buckets.len()];
    let mut cursor = 0_usize;
    for (bucket, total) in buckets.iter().zip(times.iter_mut()) {
        let end = bucket.end.min(now);
        if bucket.start >= end {
            continue;
        }
        while let Some(&(_, me)) = merged.get(cursor) {
            if me <= bucket.start {
                cursor += 1;
            } else {
                break;
            }
        }
        let mut idx = cursor;
        while let Some(&(ms, me)) = merged.get(idx) {
            if ms >= end {
                break;
            }
            *total = total.saturating_add(millis_between(ms.max(bucket.start), me.min(end)));
            if me <= end {
                idx += 1;
                cursor = idx;
            } else {
                break;
            }
        }
    }
    times
}

/// Builds every series bucket in a single pass over `facts` (`O(history + buckets)`).
fn build_series(
    facts: &Facts,
    buckets: &[Span],
    merged_turns: &[(Timestamp, Timestamp)],
    now: Timestamp,
) -> Vec<MetricsBucket> {
    let mut accs: Vec<BucketAcc<'_>> = (0..buckets.len()).map(|_| BucketAcc::default()).collect();

    for stream in &facts.streams {
        if own(stream)
            && let Some(idx) = bucket_index(buckets, stream.created_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            acc.streams_started = acc.streams_started.saturating_add(1);
        }
        if let Some(finished_at) = stream.finished_at
            && let Some(idx) = bucket_index(buckets, finished_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            if own(stream) {
                acc.streams_finished = acc.streams_finished.saturating_add(1);
                acc.finish_times
                    .push(millis_between(stream.created_at, finished_at));
            } else {
                acc.synced_finished = acc.synced_finished.saturating_add(1);
            }
        }
    }

    for pr in &facts.pull_requests {
        if let Some(merged_at) = pr.merged_at
            && let Some(idx) = bucket_index(buckets, merged_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            acc.pull_requests_merged = acc.pull_requests_merged.saturating_add(1);
        }
    }

    for session in facts.sessions.values() {
        if let Some(idx) = bucket_index(buckets, session.created_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            acc.sessions_started = acc.sessions_started.saturating_add(1);
            let entry = acc
                .by_model
                .entry((session.provider, session.model.as_str()))
                .or_default();
            entry.sessions_started = entry.sessions_started.saturating_add(1);
        }
    }

    for turn in &facts.turns {
        if let Some(completed_at) = turn.completed_at
            && let Some(idx) = bucket_index(buckets, completed_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            acc.turns_finished = acc.turns_finished.saturating_add(1);
            if let Some(session) = facts.sessions.get(&turn.session_id) {
                let entry = acc
                    .by_model
                    .entry((session.provider, session.model.as_str()))
                    .or_default();
                entry.turns_finished = entry.turns_finished.saturating_add(1);
            }
        }
    }

    for recorded in &facts.usage {
        if let Some(idx) = bucket_index(buckets, recorded.recorded_at)
            && let Some(acc) = accs.get_mut(idx)
        {
            acc.tokens.add(&recorded.tokens);
            if let Some(session) = facts.sessions.get(&recorded.session_id) {
                let entry = acc
                    .by_model
                    .entry((session.provider, recorded.model.as_str()))
                    .or_default();
                entry.tokens.add(&recorded.tokens);
            }
        }
    }

    let running_times = bucket_running_times(merged_turns, buckets, now);

    buckets
        .iter()
        .zip(accs)
        .zip(running_times)
        .map(|((span, acc), running_time)| MetricsBucket {
            start: span.start,
            agent_running_time: running_time,
            elapsed_time: millis_between(span.start, span.end.min(now)).max(0),
            totals: PeriodTotals {
                streams_started: acc.streams_started,
                streams_finished: acc.streams_finished,
                synced_finished: acc.synced_finished,
                pull_requests_merged: acc.pull_requests_merged,
                sessions_started: acc.sessions_started,
                turns_finished: acc.turns_finished,
                tokens: acc.tokens,
                median_time_to_finish: median(acc.finish_times),
            },
            models: finish_model_usage(acc.by_model),
        })
        .collect()
}

/// Union of turn spans, clipped to the elapsed part of the selected period.
#[cfg(test)]
fn agent_running_time(turns: &[TurnFact], span: Span) -> i64 {
    let merged = merged_turn_intervals(turns, span.start, span.end);
    merged_running_time(&merged, span)
}

fn flow(facts: &Facts, span: Span) -> MetricsFlow {
    let mut flow = MetricsFlow::default();
    let mut turn_lengths = Vec::new();
    for turn in &facts.turns {
        let Some(completed_at) = turn.completed_at.filter(|at| span.contains(*at)) else {
            continue;
        };
        let length = millis_between(turn.started_at, completed_at).max(0);
        flow.agent_working = flow.agent_working.saturating_add(length);
        turn_lengths.push(length);
        let tally = match turn.status {
            TurnStatus::Completed | TurnStatus::InProgress => &mut flow.turns_completed,
            TurnStatus::Interrupted => &mut flow.turns_interrupted,
            TurnStatus::Failed => &mut flow.turns_failed,
        };
        *tally = tally.saturating_add(1);
    }
    flow.median_turn = median(turn_lengths);

    // Turns are ordered by session, then start: each pair is one handoff back.
    let responses: Vec<i64> = facts
        .turns
        .windows(2)
        .filter_map(|pair| match pair {
            [before, after]
                if before.session_id == after.session_id && span.contains(after.started_at) =>
            {
                before
                    .completed_at
                    .map(|done| millis_between(done, after.started_at))
                    .filter(|gap| *gap >= 0)
            }
            _ => None,
        })
        .collect();
    flow.responses = count(responses.len());
    flow.median_response = median(responses);

    let approvals: Vec<i64> = facts
        .approvals
        .iter()
        .filter(|(_, answered)| span.contains(*answered))
        .map(|(asked, answered)| millis_between(*asked, *answered))
        .collect();
    flow.approvals = count(approvals.len());
    flow.median_approval = median(approvals);

    pull_request_flow(&mut flow, facts, span);
    flow
}

fn pull_request_flow(flow: &mut MetricsFlow, facts: &Facts, span: Span) {
    let mut merge_times = Vec::new();
    for pr in &facts.pull_requests {
        let failures = pr
            .checks_failed
            .iter()
            .filter(|at| span.contains(**at))
            .count();
        flow.checks_failed = flow.checks_failed.saturating_add(count(failures));
        if failures > 0 {
            flow.pull_requests_with_failed_checks =
                flow.pull_requests_with_failed_checks.saturating_add(1);
        }
        let requests = pr.changes_requested.iter().filter(|at| span.contains(**at));
        flow.changes_requested = flow
            .changes_requested
            .saturating_add(count(requests.count()));
        if let Some(merged_at) = pr.merged_at.filter(|at| span.contains(*at)) {
            merge_times.push(millis_between(pr.attached_at, merged_at).max(0));
            if pr.checks_failed.is_empty() {
                flow.merged_without_failures = flow.merged_without_failures.saturating_add(1);
            }
        }
    }
    flow.median_time_to_merge = median(merge_times);
}

fn compute_metrics(facts: &Facts, window: Window, now: Timestamp) -> Metrics {
    let current = period_totals(facts, window.span());
    let previous = period_totals(facts, window.previous());
    let flow = flow(facts, window.span());
    let buckets = window.buckets();
    let merged_turns =
        merged_turn_intervals(&facts.turns, window.series_start.min(window.start), now);
    let series = build_series(facts, &buckets, &merged_turns, now);
    let (wins, opportunities) = insights(&current, &previous, &flow);
    Metrics {
        start: window.start,
        end: window.end,
        grain: window.grain,
        agent_running_time: merged_running_time(
            &merged_turns,
            Span {
                start: window.start,
                end: now,
            },
        ),
        elapsed_time: millis_between(window.start, now),
        models: model_usage(facts, window.span()),
        tokens_since: facts.tokens_since,
        current,
        previous,
        series,
        flow,
        wins,
        opportunities,
    }
}

impl Core {
    pub fn metrics(&self, query: &MetricsQuery) -> Result<Metrics, CoreError> {
        let now = self.now();
        let window = Window::new(query, now)?;
        let facts = {
            let conn = self.lock()?;
            Facts::load(&conn, query.repository_id, window)?
        };
        Ok(compute_metrics(&facts, window, now))
    }
}

// ---- insights ---------------------------------------------------------------

/// A duration in rough, readable words: "40 minutes", "3 hours", "2 days".
fn duration_text(millis: i64) -> String {
    let (amount, unit) = if millis < HOUR {
        ((millis / MINUTE).max(1), "minute")
    } else if millis < 2 * DAY {
        ((millis + HOUR / 2) / HOUR, "hour")
    } else {
        ((millis + DAY / 2) / DAY, "day")
    };
    plural(amount, unit)
}

fn plural(amount: impl Into<i64>, unit: &str) -> String {
    let amount = amount.into();
    if amount == 1 {
        format!("1 {unit}")
    } else {
        format!("{amount} {unit}s")
    }
}

fn insight(id: &str, text: String) -> Insight {
    Insight {
        id: id.to_owned(),
        text,
    }
}

/// What went well, and where work waited or repeated, over the period. Pure
/// rules over the numbers; each fires only when there's enough to say
/// something true. Nothing here is about the present: other views show that.
fn insights(
    current: &PeriodTotals,
    previous: &PeriodTotals,
    flow: &MetricsFlow,
) -> (Vec<Insight>, Vec<Insight>) {
    (
        wins(current, previous, flow),
        [agent_opportunities(flow), work_opportunities(current)].concat(),
    )
}

fn wins(current: &PeriodTotals, previous: &PeriodTotals, flow: &MetricsFlow) -> Vec<Insight> {
    let mut wins = Vec::new();
    let finished = current.streams_finished;
    if finished > 0 && finished > previous.streams_finished && previous.streams_finished > 0 {
        wins.push(insight(
            "finished_more",
            format!(
                "You finished {}, up from {} the period before.",
                plural(finished, "stream"),
                previous.streams_finished
            ),
        ));
    } else if finished > 0 {
        wins.push(insight(
            "finished",
            format!("You finished {}.", plural(finished, "stream")),
        ));
    }
    if let (Some(now_median), Some(before)) = (
        current.median_time_to_finish,
        previous.median_time_to_finish,
    ) && now_median.saturating_mul(5) <= before.saturating_mul(4)
    {
        wins.push(insight(
            "finishing_faster",
            format!(
                "Streams are finishing faster: a median of {}, down from {}.",
                duration_text(now_median),
                duration_text(before)
            ),
        ));
    }
    if flow.agent_working >= HOUR {
        let turns = flow
            .turns_completed
            .saturating_add(flow.turns_interrupted)
            .saturating_add(flow.turns_failed);
        wins.push(insight(
            "agent_time",
            format!(
                "Agents worked {} for you, across {}.",
                duration_text(flow.agent_working),
                plural(turns, "turn")
            ),
        ));
    }
    if current.pull_requests_merged >= 3
        && flow.merged_without_failures.saturating_mul(10)
            >= current.pull_requests_merged.saturating_mul(7)
    {
        wins.push(insight(
            "green_merges",
            format!(
                "{} of {} merged pull requests never failed a check.",
                flow.merged_without_failures, current.pull_requests_merged
            ),
        ));
    }
    let tokens = &current.tokens;
    if tokens.input >= 100_000 && tokens.cached_input.saturating_mul(2) >= tokens.input {
        wins.push(insight(
            "cache",
            format!(
                "{}% of the input agents read came from cache.",
                tokens.cached_input.saturating_mul(100) / tokens.input
            ),
        ));
    }
    wins
}

/// Where handoffs between agents, reviewers, and you slow things down.
fn agent_opportunities(flow: &MetricsFlow) -> Vec<Insight> {
    let mut found = Vec::new();
    if let (Some(response), Some(turn)) = (flow.median_response, flow.median_turn)
        && flow.responses >= 5
        && response > turn
        && response >= 10 * MINUTE
    {
        found.push(insight(
            "slow_response",
            format!(
                "Agents wait on you longer than they work: a median of {} after each turn, \
                 against {} of work. Reviewing results sooner is the quickest speed-up.",
                duration_text(response),
                duration_text(turn)
            ),
        ));
    }
    if flow.pull_requests_with_failed_checks >= 2 {
        found.push(insight(
            "failed_checks",
            format!(
                "Checks failed {} on {}. Having agents run the checks before they push saves round trips.",
                plural(flow.checks_failed, "time"),
                plural(flow.pull_requests_with_failed_checks, "pull request")
            ),
        ));
    }
    if flow.changes_requested >= 3 {
        found.push(insight(
            "changes_requested",
            format!(
                "Reviewers asked for changes {}. A review session before asking for review could catch some of it.",
                plural(flow.changes_requested, "time")
            ),
        ));
    }
    let turns = flow
        .turns_completed
        .saturating_add(flow.turns_interrupted)
        .saturating_add(flow.turns_failed);
    let unfinished = flow.turns_interrupted.saturating_add(flow.turns_failed);
    if turns >= 10 && unfinished.saturating_mul(5) >= turns {
        found.push(insight(
            "unfinished_turns",
            format!(
                "{unfinished} of {turns} agent turns were interrupted or failed. \
                 Smaller, clearer asks tend to finish."
            ),
        ));
    }
    if let Some(median) = flow.median_approval
        && flow.approvals >= 3
        && median >= 10 * MINUTE
    {
        found.push(insight(
            "slow_approvals",
            format!(
                "Approvals took a median of {}, with the agent stopped meanwhile.",
                duration_text(median)
            ),
        ));
    }
    found
}

/// Where work piled up.
fn work_opportunities(current: &PeriodTotals) -> Vec<Insight> {
    let mut found = Vec::new();
    if current.streams_started >= 5
        && current.streams_started >= current.streams_finished.saturating_mul(2)
    {
        found.push(insight(
            "growing_wip",
            format!(
                "You started {} and finished {}. Finishing before starting keeps work in progress down.",
                plural(current.streams_started, "stream"),
                current.streams_finished
            ),
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::events::EventPayload;
    use crate::pulls::PullRequestChange;

    #[test]
    fn running_time_counts_union_within_elapsed_period() {
        let span = Span {
            start: Timestamp::from_millis(100),
            end: Timestamp::from_millis(200),
        };
        let turn = |start, end: Option<i64>| TurnFact {
            session_id: SessionId::generate(),
            status: if end.is_some() {
                TurnStatus::Completed
            } else {
                TurnStatus::InProgress
            },
            started_at: Timestamp::from_millis(start),
            completed_at: end.map(Timestamp::from_millis),
        };
        assert_eq!(agent_running_time(&[], span), 0);
        let turns = [
            turn(170, None),
            turn(50, Some(120)),
            turn(110, Some(140)),
            turn(115, Some(125)),
            turn(0, Some(80)),
            turn(210, None),
        ];
        assert_eq!(agent_running_time(&turns, span), 70);
        assert_eq!(agent_running_time(&[turn(0, None)], span), 100);
    }

    fn thousands_of_steps<T>(
        conn: &mut Connection,
        run: impl FnOnce(&Connection) -> T,
    ) -> (T, u64) {
        use std::sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
        };
        let steps = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&steps);
        conn.progress_handler(
            1000,
            Some(move || {
                let _previous = counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        let value = run(conn);
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        (value, steps.load(Ordering::Relaxed))
    }

    fn reference_load_pull_requests(
        conn: &Connection,
        repository: Option<RepositoryId>,
    ) -> Vec<PullRequestFact> {
        let mut by_id: HashMap<PullRequestId, PullRequestFact> = conn
            .prepare(&format!(
                "SELECT p.id, p.created_at FROM pull_requests p
                 JOIN streams s ON s.id = p.stream_id WHERE {IN_REPOSITORY}"
            ))
            .unwrap()
            .query_map(params![repository], |row| {
                Ok((
                    row.get(0)?,
                    PullRequestFact {
                        attached_at: row.get(1)?,
                        merged_at: None,
                        checks_failed: Vec::new(),
                        changes_requested: Vec::new(),
                    },
                ))
            })
            .unwrap()
            .collect::<Result<HashMap<_, _>, _>>()
            .unwrap();
        let mut statement = conn
            .prepare(&format!(
                "SELECT e.payload_json, e.occurred_at FROM events e
                 JOIN streams s ON s.id = e.stream_id
                 WHERE e.kind = 'pull_request_changed' AND {IN_REPOSITORY}
                 ORDER BY e.occurred_at"
            ))
            .unwrap();
        let rows = statement
            .query_map(params![repository], |row| {
                Ok((
                    db::json_column::<EventPayload>(row, 0)?,
                    row.get::<_, Timestamp>(1)?,
                ))
            })
            .unwrap();
        for row in rows {
            let (payload, at) = row.unwrap();
            if let EventPayload::PullRequestChanged {
                pull_request_id,
                changes,
                ..
            } = payload
                && let Some(fact) = by_id.get_mut(&pull_request_id)
            {
                for change in changes {
                    match change {
                        PullRequestChange::Merged => fact.merged_at = Some(at),
                        PullRequestChange::ChecksFailed { .. } => fact.checks_failed.push(at),
                        PullRequestChange::ChangesRequested { .. } => {
                            fact.changes_requested.push(at);
                        }
                        PullRequestChange::MergeQueueRejected { .. }
                        | PullRequestChange::Closed
                        | PullRequestChange::Reopened
                        | PullRequestChange::ReadyForReview
                        | PullRequestChange::ConvertedToDraft
                        | PullRequestChange::ReviewRequested { .. }
                        | PullRequestChange::ViewerReviewRequested
                        | PullRequestChange::ViewerMentioned
                        | PullRequestChange::ReviewUpdated
                        | PullRequestChange::Approved { .. }
                        | PullRequestChange::ChecksPassed
                        | PullRequestChange::ChecksSettled
                        | PullRequestChange::ConflictsAppeared
                        | PullRequestChange::ConflictsResolved
                        | PullRequestChange::Pushed
                        | PullRequestChange::Updated => {}
                    }
                }
            }
        }
        by_id.into_values().collect()
    }

    fn reference_load_facts(conn: &Connection, repository: Option<RepositoryId>) -> Facts {
        let streams = conn
            .prepare(&format!(
                "SELECT s.origin, s.attention, s.created_at, s.updated_at,
                        (SELECT MAX(e.occurred_at) FROM events e
                         WHERE e.stream_id = s.id AND e.kind = 'attention_changed'
                           AND json_extract(e.payload_json, '$.to') = 'done')
                 FROM streams s WHERE s.origin != 'oracle' AND {IN_REPOSITORY}"
            ))
            .unwrap()
            .query_map(params![repository], |row| {
                let attention: Attention = row.get(1)?;
                let updated_at: Timestamp = row.get(3)?;
                let done_at: Option<Timestamp> = row.get(4)?;
                Ok(StreamFact {
                    origin: row.get(0)?,
                    created_at: row.get(2)?,
                    finished_at: (attention == Attention::Done)
                        .then(|| done_at.unwrap_or(updated_at)),
                })
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let sessions = load_sessions(conn, repository).unwrap();
        let turns = conn
            .prepare(&format!(
                "SELECT t.session_id, t.status, t.started_at, t.completed_at
                 FROM session_turns t JOIN sessions x ON x.id = t.session_id
                 JOIN streams s ON s.id = x.stream_id
                 WHERE s.origin != 'oracle' AND {IN_REPOSITORY}
                 ORDER BY t.session_id, t.started_at"
            ))
            .unwrap()
            .query_map(params![repository], |row| {
                Ok(TurnFact {
                    session_id: row.get(0)?,
                    status: row.get(1)?,
                    started_at: row.get(2)?,
                    completed_at: row.get(3)?,
                })
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let usage = conn
            .prepare(&format!(
                "SELECT u.session_id, u.model, u.input_tokens, u.cached_input_tokens,
                        u.output_tokens, u.reasoning_tokens, u.recorded_at
                 FROM session_usage u JOIN sessions x ON x.id = u.session_id
                 JOIN streams s ON s.id = x.stream_id
                 WHERE s.origin != 'oracle' AND {IN_REPOSITORY}"
            ))
            .unwrap()
            .query_map(params![repository], |row| {
                Ok(UsageFact {
                    session_id: row.get(0)?,
                    model: row.get(1)?,
                    tokens: Tokens {
                        input: row.get(2)?,
                        cached_input: row.get(3)?,
                        output: row.get(4)?,
                        reasoning: row.get(5)?,
                    },
                    recorded_at: row.get(6)?,
                })
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let approvals = conn
            .prepare(&format!(
                "SELECT a.created_at, a.resolved_at FROM approvals a
                 JOIN sessions x ON x.id = a.session_id JOIN streams s ON s.id = x.stream_id
                 WHERE s.origin != 'oracle' AND a.status IN ('accepted', 'declined')
                   AND a.resolved_at IS NOT NULL AND {IN_REPOSITORY}"
            ))
            .unwrap()
            .query_map(params![repository], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let tokens_since = usage.iter().map(|u| u.recorded_at).min();
        Facts {
            streams,
            sessions,
            turns,
            usage,
            tokens_since,
            pull_requests: reference_load_pull_requests(conn, repository),
            approvals,
        }
    }

    /// Reference implementation of metrics directly from full-history facts,
    /// used to verify equivalence across periods, grains, repositories, and offsets.
    fn reference_metrics(conn: &Connection, query: &MetricsQuery, now: Timestamp) -> Metrics {
        let window = Window::new(query, now).unwrap();
        let facts = reference_load_facts(conn, query.repository_id);
        let current = period_totals(&facts, window.span());
        let previous = period_totals(&facts, window.previous());
        let flow = flow(&facts, window.span());
        let series = window
            .buckets()
            .into_iter()
            .map(|span| MetricsBucket {
                start: span.start,
                agent_running_time: agent_running_time(
                    &facts.turns,
                    Span {
                        start: span.start,
                        end: span.end.min(now),
                    },
                ),
                elapsed_time: millis_between(span.start, span.end.min(now)).max(0),
                totals: period_totals(&facts, span),
                models: model_usage(&facts, span),
            })
            .collect();
        let (wins, opportunities) = insights(&current, &previous, &flow);
        Metrics {
            start: window.start,
            end: window.end,
            grain: window.grain,
            agent_running_time: agent_running_time(
                &facts.turns,
                Span {
                    start: window.start,
                    end: now,
                },
            ),
            elapsed_time: millis_between(window.start, now),
            models: model_usage(&facts, window.span()),
            tokens_since: facts.tokens_since,
            current,
            previous,
            series,
            flow,
            wins,
            opportunities,
        }
    }

    fn seed_streams_and_prs(
        conn: &Connection,
        repo_a: RepositoryId,
        repo_b: RepositoryId,
        base_ms: i64,
        now_ms: i64,
    ) {
        conn.execute_batch(&format!(
            "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
             VALUES ('{repo_a}', 'acme', 'alpha', '/tmp/alpha', 'main', {base_ms}),
                    ('{repo_b}', 'acme', 'beta', '/tmp/beta', 'main', {base_ms});
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
             SELECT printf('00000000-0000-7000-2000-%012d', i),
                    CASE WHEN i % 2 = 0 THEN '{repo_a}' ELSE '{repo_b}' END,
                    printf('Stream %d', i), '',
                    CASE WHEN i % 4 = 0 THEN 'pull_request_sync' ELSE 'user' END,
                    CASE WHEN i % 2 = 0 THEN 'done' ELSE 'active' END,
                    {base_ms} + (i * {DAY} * 360 / 400),
                    {base_ms} + (i * {DAY} * 360 / 400) + {HOUR}
             FROM n;
             INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
             VALUES ('00000000-0000-7000-2000-000000009999', NULL, 'Oracle', '', 'oracle', 'done', {base_ms}, {now_ms});
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at)
             SELECT printf('00000000-0000-7000-3000-%012d', i),
                    printf('00000000-0000-7000-2000-%012d', i),
                    CASE WHEN i % 2 = 0 THEN '{repo_a}' ELSE '{repo_b}' END,
                    'worktree', printf('/tmp/wt-%d', i), printf('branch-%d', i), 'origin/main',
                    '0000000000000000000000000000000000000000', 'retired', {base_ms}, {base_ms}
             FROM n;
             INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at)
             VALUES ('00000000-0000-7000-3000-000000009999', '00000000-0000-7000-2000-000000009999',
                     NULL, 'standalone', '/tmp/wt-oracle', '', '', '', 'retired', {base_ms}, {base_ms});
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             SELECT printf('00000000-0000-7000-4000-%012d', i),
                    printf('00000000-0000-7000-2000-%012d', i), 'attention_changed',
                    CASE WHEN i % 2 = 0 THEN '{{\"type\":\"attention_changed\",\"from\":\"active\",\"to\":\"done\"}}'
                         ELSE '{{\"type\":\"attention_changed\",\"from\":\"active\",\"to\":\"snoozed\"}}' END,
                    {base_ms} + (i * {DAY} * 360 / 400) + (2 * {DAY}), i
             FROM n;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
             SELECT printf('00000000-0000-7000-5000-%012d', i),
                    printf('00000000-0000-7000-2000-%012d', i), 'acme',
                    CASE WHEN i % 2 = 0 THEN 'alpha' ELSE 'beta' END, i,
                    CASE WHEN i % 2 = 0 THEN 'merged' ELSE 'open' END, '{{}}', {now_ms},
                    {base_ms} + (i * {DAY} * 360 / 400) + {HOUR}
             FROM n;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 12000)
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             SELECT printf('00000000-0000-7000-6000-%012d', i),
                    printf('00000000-0000-7000-2000-%012d', ((i - 1) % 400) + 1), 'pull_request_changed',
                    printf('{{\"type\":\"pull_request_changed\",\"pullRequestId\":\"00000000-0000-7000-5000-%012d\",\"number\":%d,\"changes\":[%s]}}',
                        ((i - 1) % 400) + 1, ((i - 1) % 400) + 1,
                        CASE
                            WHEN ((i - 1) / 400) = 29 AND (((i - 1) % 400) + 1) % 2 = 0 THEN '{{\"type\":\"merged\"}}'
                            WHEN ((i - 1) / 400) = 10 AND (((i - 1) % 400) + 1) % 3 = 0 THEN '{{\"type\":\"checks_failed\",\"checks\":[\"ci\"]}}'
                            WHEN ((i - 1) / 400) = 15 AND (((i - 1) % 400) + 1) % 4 = 0 THEN '{{\"type\":\"changes_requested\",\"by\":\"reviewer\"}}'
                            WHEN ((i - 1) / 400) % 3 = 0 THEN '{{\"type\":\"pushed\"}}'
                            WHEN ((i - 1) / 400) % 3 = 1 THEN '{{\"type\":\"checks_passed\"}}'
                            ELSE '{{\"type\":\"updated\"}}'
                        END),
                    {base_ms} + ((((i - 1) % 400) + 1) * {DAY} * 360 / 400) + (2 * {HOUR}) + (((i - 1) / 400) * {HOUR}),
                    1000 + i
             FROM n;
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             VALUES ('00000000-0000-7000-6000-999999999901', '00000000-0000-7000-2000-000000000398',
                     'pull_request_changed',
                     '{{\"type\":\"pull_request_changed\",\"pullRequestId\":\"00000000-0000-7000-5000-000000000398\",\"number\":398,\"changes\":[{{\"type\":\"checks_failed\",\"checks\":[\"ci\"]}}]}}',
                     {now_ms} - (90 * {DAY}), 99999);"
        ))
        .unwrap();
    }

    fn seed_sessions_and_activity(conn: &Connection, base_ms: i64, now_ms: i64) {
        conn.execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at, model)
             SELECT printf('00000000-0000-7000-7000-%012d', i),
                    printf('00000000-0000-7000-2000-%012d', ((i - 1) % 400) + 1),
                    printf('00000000-0000-7000-3000-%012d', ((i - 1) % 400) + 1),
                    CASE i % 4 WHEN 0 THEN 'claude_code' WHEN 1 THEN 'codex' WHEN 2 THEN 'pi' ELSE 'antigravity' END,
                    printf('thread-%d', i), printf('Session %d', i), '', 'idle',
                    {base_ms} + (i * {DAY} * 364 / 1000), {base_ms} + (i * {DAY} * 364 / 1000) + {HOUR},
                    CASE i % 4 WHEN 0 THEN 'claude-opus-4-6' WHEN 1 THEN 'gpt-5.3-codex' WHEN 2 THEN 'anthropic/claude-sonnet-4-5' ELSE 'gemini-2.5-pro' END
             FROM n;
             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at, model)
             VALUES ('00000000-0000-7000-7000-000000009999', '00000000-0000-7000-2000-000000009999',
                     '00000000-0000-7000-3000-000000009999', 'claude_code', 'thread-oracle',
                     'Oracle', '', 'idle', {now_ms} - {DAY}, {now_ms}, 'claude-opus-4-6');
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
             INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
             SELECT printf('00000000-0000-7000-7000-%012d', ((i - 1) % 1000) + 1), printf('turn-%d', i),
                    CASE WHEN i = 10000 THEN 'in_progress' WHEN i % 25 = 0 THEN 'failed' WHEN i % 17 = 0 THEN 'interrupted' ELSE 'completed' END,
                    {base_ms} + ((((i - 1) % 1000) + 1) * {DAY} * 364 / 1000) + (((i - 1) / 1000) * 15 * {MINUTE}),
                    CASE WHEN i = 10000 THEN NULL
                         ELSE {base_ms} + ((((i - 1) % 1000) + 1) * {DAY} * 364 / 1000) + (((i - 1) / 1000) * 15 * {MINUTE}) + (5 * {MINUTE}) END
             FROM n;
             INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
             VALUES ('00000000-0000-7000-7000-000000009999', 'oracle-turn', 'completed', {now_ms} - {HOUR}, {now_ms} - {MINUTE}),
                    ('00000000-0000-7000-7000-000000000001', 'turn-old-handoff', 'completed', {now_ms} - (120 * {DAY}), {now_ms} - (120 * {DAY}) + (4 * {MINUTE})),
                    ('00000000-0000-7000-7000-000000000001', 'turn-resumed', 'completed', {now_ms} - (2 * {DAY}), {now_ms} - (2 * {DAY}) + (3 * {MINUTE}));
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
             INSERT INTO session_usage (session_id, conversation_id, turn_id, model, input_tokens, cached_input_tokens, output_tokens, reasoning_tokens, recorded_at)
             SELECT printf('00000000-0000-7000-7000-%012d', ((i - 1) % 1000) + 1), 'conv-1', printf('turn-%d', i),
                    CASE (((i - 1) % 1000) + 1) % 4 WHEN 0 THEN 'claude-opus-4-6' WHEN 1 THEN 'gpt-5.3-codex' WHEN 2 THEN 'anthropic/claude-sonnet-4-5' ELSE 'gemini-2.5-pro' END,
                    12000, 8000, 1500, 300,
                    {base_ms} + ((((i - 1) % 1000) + 1) * {DAY} * 364 / 1000) + (((i - 1) / 1000) * 15 * {MINUTE}) + (5 * {MINUTE})
             FROM n;
             INSERT INTO session_usage (session_id, conversation_id, turn_id, model, input_tokens, cached_input_tokens, output_tokens, reasoning_tokens, recorded_at)
             VALUES ('00000000-0000-7000-7000-000000009999', 'conv-1', 'oracle-turn', 'claude-opus-4-6', 999999, 0, 999999, 0, {base_ms} - {DAY});
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO approvals (id, session_id, turn_id, kind, rpc_request_id, connection_generation, request_json, status, created_at, resolved_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i), printf('00000000-0000-7000-7000-%012d', i),
                    printf('turn-%d', i), 'command', '1', 1, '{{}}',
                    CASE WHEN i % 10 = 0 THEN 'declined' ELSE 'accepted' END,
                    {base_ms} + (i * {DAY} * 364 / 1000) + {MINUTE},
                    {base_ms} + (i * {DAY} * 364 / 1000) + (3 * {MINUTE})
             FROM n;"
        ))
        .unwrap();
    }

    /// Seeds a realistic 1-year multi-repository database:
    /// 400 streams (+ 1 oracle stream), 400 PRs, 12,000 PR change events,
    /// 1,000 sessions, 10,000 turns, 10,000 usage rows, 1,000 approvals.
    fn seed_metrics_history_fixture() -> (Connection, RepositoryId, Timestamp) {
        let conn = db::open(None).unwrap();
        let now_ms = 1_760_000_000_000_i64;
        let base_ms = now_ms - 365 * DAY;
        let repo_a = RepositoryId::parse("00000000-0000-7000-1000-000000000001").unwrap();
        let repo_b = RepositoryId::parse("00000000-0000-7000-1000-000000000002").unwrap();
        conn.execute_batch("BEGIN;").unwrap();
        seed_streams_and_prs(&conn, repo_a, repo_b, base_ms, now_ms);
        seed_sessions_and_activity(&conn, base_ms, now_ms);
        conn.execute_batch("COMMIT;").unwrap();
        (conn, repo_a, Timestamp::from_millis(now_ms))
    }

    #[test]
    fn metrics_matches_full_history_reference_and_bounds_database_work() {
        let (mut conn, repo_a, now) = seed_metrics_history_fixture();
        let q = |days, repo, offset, grain| MetricsQuery {
            days,
            repository_id: repo,
            utc_offset_minutes: offset,
            grain: Some(grain),
        };
        let cases = [
            ("7d/day/all", q(7, None, 0, MetricsGrain::Day), None),
            (
                "30d/day/all",
                q(30, None, -480, MetricsGrain::Day),
                Some(90),
            ),
            ("30d/week/all", q(30, None, -480, MetricsGrain::Week), None),
            ("90d/day/all", q(90, None, 0, MetricsGrain::Day), None),
            ("90d/month/all", q(90, None, 120, MetricsGrain::Month), None),
            (
                "365d/day/all",
                q(365, None, 120, MetricsGrain::Day),
                Some(240),
            ),
            ("365d/week/all", q(365, None, 0, MetricsGrain::Week), None),
            (
                "365d/quarter/all",
                q(365, None, 0, MetricsGrain::Quarter),
                None,
            ),
            (
                "30d/day/repo",
                q(30, Some(repo_a), 0, MetricsGrain::Day),
                Some(80),
            ),
            (
                "365d/week/repo",
                q(365, Some(repo_a), 0, MetricsGrain::Week),
                None,
            ),
        ];

        for (label, query, step_budget) in cases {
            let expected = reference_metrics(&conn, &query, now);
            let (actual, steps) = thousands_of_steps(&mut conn, |c| {
                let window = Window::new(&query, now).unwrap();
                let facts = Facts::load(c, query.repository_id, window).unwrap();
                compute_metrics(&facts, window, now)
            });
            assert_eq!(actual, expected, "metrics diverged for {label}");
            if let Some(limit) = step_budget {
                assert!(
                    steps < limit,
                    "{label} took {steps}k VM steps (expected < {limit}k)"
                );
            }
        }
    }
}
