//! Metrics: how work moved over a period, where it waited, and what the
//! agents used. Historical only; other views show what's happening now. Read-only, computed from recorded facts each time it's asked,
//! like readiness. The observations it offers (`insights`) are deterministic
//! rules over those numbers; no model runs.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::automation_score::{
    CommandFact, HandsOffScore, StepFact, StepHabit, StepKey, Suggestion, command_suggestions,
    score,
};
use crate::db;
use crate::domain::{Attention, StreamOrigin};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, PullRequestId, RepositoryId, SessionId};
use crate::pulls::PullRequestChange;
use crate::service::Core;
use crate::sessions::claude::model_display_name;
use crate::sessions::usage::base_model;
use crate::sessions::{SessionProvider, TurnStatus};
use crate::time::Timestamp;
use crate::workflows::automation::{Proposal, propose, step_facts};

const MINUTE: i64 = 60 * 1000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const HOURS_IN_DAY: u32 = 24;
const HOURS_IN_WEEK: u32 = 7 * HOURS_IN_DAY;
/// One day is shown by the hour. Periods up to this many days are shown day by
/// day; longer ones by week.
const DAILY_UP_TO: u32 = 31;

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
    pub start: Timestamp,
    pub end: Timestamp,
    /// 1, 24, or 168.
    pub bucket_hours: u32,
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
    /// Oldest first.
    pub series: Vec<MetricsBucket>,
    /// Most tokens first.
    pub models: Vec<ModelUsage>,
    pub flow: MetricsFlow,
    pub hands_off: HandsOffScore,
    /// What could run by itself, from the last 30 days whatever the period.
    pub suggestions: Vec<Suggestion>,
    /// When token counts start: the earliest recorded. Older sessions have none.
    pub tokens_since: Option<Timestamp>,
    pub wins: Vec<Insight>,
    pub opportunities: Vec<Insight>,
}

/// The measured stretch of time and how it's divided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    start: Timestamp,
    end: Timestamp,
    bucket_hours: u32,
}

impl Window {
    /// Ends at the person's next midnight; whole days (or weeks) back from there.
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
        let bucket_hours = match query.days {
            1 => 1,
            2..=DAILY_UP_TO => HOURS_IN_DAY,
            _ => HOURS_IN_WEEK,
        };
        let hours = query
            .days
            .saturating_mul(HOURS_IN_DAY)
            .next_multiple_of(bucket_hours);
        let length = i64::from(hours).saturating_mul(HOUR);
        Ok(Self {
            start: Timestamp::from_millis(end.saturating_sub(length)),
            end: Timestamp::from_millis(end),
            bucket_hours,
        })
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
        let step = i64::from(self.bucket_hours).saturating_mul(HOUR);
        let mut spans = Vec::new();
        let mut start = self.start;
        while start < self.end {
            let end = start.plus_millis(step).min(self.end);
            spans.push(Span { start, end });
            start = end;
        }
        spans
    }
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
    pull_requests: Vec<PullRequestFact>,
    /// (requested, answered)
    approvals: Vec<(Timestamp, Timestamp)>,
}

/// Restricts a query on `s` (streams) to the repository, when there is one.
const IN_REPOSITORY: &str = "(?1 IS NULL OR s.repository_id = ?1)";

impl Facts {
    fn load(conn: &Connection, repository: Option<RepositoryId>) -> Result<Self, CoreError> {
        Ok(Self {
            streams: load_streams(conn, repository)?,
            sessions: load_sessions(conn, repository)?,
            turns: load_turns(conn, repository)?,
            usage: load_usage(conn, repository)?,
            pull_requests: load_pull_requests(conn, repository)?,
            approvals: load_approvals(conn, repository)?,
        })
    }
}

fn load_streams(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<StreamFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT s.origin, s.attention, s.created_at, s.updated_at,
                (SELECT MAX(e.occurred_at) FROM events e
                 WHERE e.stream_id = s.id AND e.kind = 'attention_changed'
                   AND json_extract(e.payload_json, '$.to') = 'done')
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
    repository: Option<RepositoryId>,
) -> Result<Vec<TurnFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT t.session_id, t.status, t.started_at, t.completed_at
         FROM session_turns t JOIN sessions x ON x.id = t.session_id
         JOIN streams s ON s.id = x.stream_id WHERE s.origin != 'oracle' AND {IN_REPOSITORY}
         ORDER BY t.session_id, t.started_at"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
        Ok(TurnFact {
            session_id: row.get(0)?,
            status: row.get(1)?,
            started_at: row.get(2)?,
            completed_at: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_usage(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<UsageFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT u.session_id, u.model, u.input_tokens, u.cached_input_tokens, u.output_tokens,
                u.reasoning_tokens, u.recorded_at
         FROM session_usage u JOIN sessions x ON x.id = u.session_id
         JOIN streams s ON s.id = x.stream_id WHERE s.origin != 'oracle' AND {IN_REPOSITORY}"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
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
    Ok(rows.collect::<Result<_, _>>()?)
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
    let mut statement = conn.prepare(&format!(
        "SELECT e.payload_json, e.occurred_at FROM events e
         JOIN streams s ON s.id = e.stream_id
         WHERE e.kind = 'pull_request_changed' AND {IN_REPOSITORY}
         ORDER BY e.occurred_at"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
        Ok((
            db::json_column::<EventPayload>(row, 0)?,
            row.get::<_, Timestamp>(1)?,
        ))
    })?;
    for row in rows {
        let (payload, at) = row?;
        let EventPayload::PullRequestChanged {
            pull_request_id,
            changes,
            ..
        } = payload
        else {
            return Err(CoreError::invalid(
                "A pull request change event has the wrong payload type.",
            ));
        };
        let Some(fact) = by_id.get_mut(&pull_request_id) else {
            continue;
        };
        for change in changes {
            match change {
                PullRequestChange::Merged => fact.merged_at = Some(at),
                PullRequestChange::ChecksFailed { .. } => fact.checks_failed.push(at),
                PullRequestChange::ChangesRequested { .. } => fact.changes_requested.push(at),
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
    Ok(by_id.into_values().collect())
}

fn load_approvals(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<(Timestamp, Timestamp)>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT a.created_at, a.resolved_at FROM approvals a
         JOIN sessions x ON x.id = a.session_id JOIN streams s ON s.id = x.stream_id
         WHERE s.origin != 'oracle' AND a.status IN ('accepted', 'declined') AND a.resolved_at IS NOT NULL AND {IN_REPOSITORY}"
    ))?;
    let rows = statement.query_map(params![repository], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Commands a person approved or declined.
fn load_commands(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<CommandFact>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT a.session_id, json_extract(a.request_json, '$.command'),
                a.status = 'accepted', a.resolved_at
         FROM approvals a
         JOIN sessions x ON x.id = a.session_id JOIN streams s ON s.id = x.stream_id
         WHERE s.origin != 'oracle' AND a.kind = 'command'
           AND a.status IN ('accepted', 'declined') AND a.resolved_at IS NOT NULL
           AND json_extract(a.request_json, '$.command') IS NOT NULL AND {IN_REPOSITORY}"
    ))?;
    let rows = statement.query_map(params![repository], |row| {
        Ok(CommandFact {
            session: row.get(0)?,
            command: row.get(1)?,
            accepted: row.get(2)?,
            at: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn load_dismissed(conn: &Connection) -> Result<HashSet<String>, CoreError> {
    let mut statement = conn.prepare("SELECT id FROM dismissed_suggestions")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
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

fn model_usage(facts: &Facts, span: Span) -> Vec<ModelUsage> {
    let mut by_model: HashMap<(SessionProvider, String), ModelUsage> = HashMap::new();
    let mut bump = |provider: SessionProvider, model: &str, apply: &dyn Fn(&mut ModelUsage)| {
        let usage = by_model
            .entry((provider, model.to_owned()))
            .or_insert_with(|| ModelUsage {
                provider,
                model: model.to_owned(),
                name: model_name(provider, model),
                sessions_started: 0,
                turns_finished: 0,
                tokens: Tokens::default(),
            });
        apply(usage);
    };
    for session in facts.sessions.values() {
        if span.contains(session.created_at) {
            bump(session.provider, &session.model, &|usage| {
                usage.sessions_started = usage.sessions_started.saturating_add(1);
            });
        }
    }
    for turn in &facts.turns {
        if turn.completed_at.is_some_and(|at| span.contains(at))
            && let Some(session) = facts.sessions.get(&turn.session_id)
        {
            bump(session.provider, &session.model, &|usage| {
                usage.turns_finished = usage.turns_finished.saturating_add(1);
            });
        }
    }
    for recorded in &facts.usage {
        if span.contains(recorded.recorded_at)
            && let Some(session) = facts.sessions.get(&recorded.session_id)
        {
            let tokens = recorded.tokens;
            bump(session.provider, &recorded.model, &|usage| {
                usage.tokens.add(&tokens);
            });
        }
    }
    let mut models: Vec<ModelUsage> = by_model.into_values().collect();
    models.sort_by(|a, b| {
        b.tokens
            .total()
            .cmp(&a.tokens.total())
            .then(b.sessions_started.cmp(&a.sessions_started))
            .then(a.name.cmp(&b.name))
    });
    models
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

/// Union of turn spans, clipped to the elapsed part of the selected period.
fn agent_running_time(turns: &[TurnFact], span: Span) -> i64 {
    let mut intervals: Vec<_> = turns
        .iter()
        .map(|turn| {
            (
                turn.started_at.max(span.start),
                turn.completed_at.unwrap_or(span.end).min(span.end),
            )
        })
        .filter(|(start, end)| start < end)
        .collect();
    intervals.sort_unstable();
    let mut covered_until = span.start;
    let mut total = 0_i64;
    for (start, end) in intervals {
        if end > covered_until {
            total = total.saturating_add(millis_between(start.max(covered_until), end));
            covered_until = end;
        }
    }
    total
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

/// The Hands-off score for `span`, and what's worth automating as of `now`.
fn automation(
    conn: &Connection,
    repository: Option<RepositoryId>,
    span: Span,
    now: Timestamp,
) -> Result<(HandsOffScore, Vec<Suggestion>), CoreError> {
    let facts = step_facts(conn, repository)?;
    let dismissed = load_dismissed(conn)?;
    let mut by_step: BTreeMap<&StepKey, Vec<&StepFact>> = BTreeMap::new();
    for fact in &facts {
        by_step.entry(&fact.key).or_default().push(fact);
    }
    let mut left_out: HashSet<&StepKey> = HashSet::new();
    let mut steps = Vec::new();
    for (key, facts) in by_step {
        let id = key.suggestion_id();
        if dismissed.contains(&id) {
            let _new = left_out.insert(key);
            continue;
        }
        // Only a step that was once worth suggesting can count against anyone.
        if !facts
            .iter()
            .any(|fact| StepHabit::at(&facts, fact.at).is_suggested())
        {
            continue;
        }
        let habit = StepHabit::at(&facts, now);
        match propose(conn, key)? {
            Proposal::Impossible => {
                let _new = left_out.insert(key);
            }
            Proposal::Offer(offer) if habit.is_suggested() => steps.push(Suggestion::Step {
                id,
                label: offer.label,
                repository: offer.repository,
                by_hand: habit.by_hand,
                streams: habit.streams,
                accept: Box::new(offer.action),
                effects: offer.effects,
            }),
            Proposal::Offer(_) | Proposal::Accepted => {}
        }
    }
    let graded = score(
        &facts,
        |at| span.contains(at),
        |key| !left_out.contains(key),
    );
    let mut suggestions = steps;
    suggestions.extend(command_suggestions(&load_commands(conn, repository)?, now));
    suggestions.retain(|suggestion| !dismissed.contains(suggestion.id()));
    Ok((graded, suggestions))
}

impl Core {
    /// Hides a suggestion for good. A step's also leaves the score: the
    /// person decides what should run by itself.
    pub(crate) fn dismiss_suggestion(
        &self,
        id: ActionId,
        suggestion_id: String,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let span = Span {
                start: now,
                end: now,
            };
            let (_score, suggestions) = automation(tx, None, span, now)?;
            if !suggestions
                .iter()
                .any(|suggestion| suggestion.id() == suggestion_id)
            {
                return Err(CoreError::invalid("That suggestion isn’t there anymore."));
            }
            let _rows = tx.execute(
                "INSERT INTO dismissed_suggestions (id, dismissed_at) VALUES (?1, ?2)",
                params![suggestion_id, now],
            )?;
            Ok(ActionOutcome::SuggestionDismissed { suggestion_id })
        })
    }

    pub fn metrics(&self, query: &MetricsQuery) -> Result<Metrics, CoreError> {
        let now = self.now();
        let window = Window::new(query, now)?;
        let conn = self.lock()?;
        let facts = Facts::load(&conn, query.repository_id)?;
        let current = period_totals(&facts, window.span());
        let previous = period_totals(&facts, window.previous());
        let flow = flow(&facts, window.span());
        let (hands_off, suggestions) = automation(&conn, query.repository_id, window.span(), now)?;
        drop(conn);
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
        Ok(Metrics {
            start: window.start,
            end: window.end,
            bucket_hours: window.bucket_hours,
            agent_running_time: agent_running_time(
                &facts.turns,
                Span {
                    start: window.start,
                    end: now,
                },
            ),
            elapsed_time: millis_between(window.start, now),
            models: model_usage(&facts, window.span()),
            hands_off,
            suggestions,
            tokens_since: facts.usage.iter().map(|usage| usage.recorded_at).min(),
            current,
            previous,
            series,
            flow,
            wins,
            opportunities,
        })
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
}
