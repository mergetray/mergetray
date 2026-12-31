//! One-shot event watches: an agent names the sessions, streams or workflow
//! runs it waits for and ends its turn, and the runner wakes it once, with one
//! queued message, when something happens there.

use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use uuid::Uuid;

use super::{Session, SessionState, store};
use crate::actions::{Action, ActionOutcome, Actor};
use crate::db::{self, WORKFLOW_EXECUTING_STATUSES};
use crate::domain::{Attention, text_enum};
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::external_actions::{TargetState, latest_sequence, watch_targets, watched_events};
use crate::ids::{ActionId, EventId, SessionId, StreamId};
use crate::service::Core;
use crate::time::Timestamp;

/// Wakeups in a row without a message from a person before MergeTray stops.
const MAX_WAKEUPS: u32 = 10;
const MAX_TARGETS: usize = 20;
/// The rest are counted; the agent can read them with `list_events`.
const MAX_LISTED_EVENTS: usize = 20;

text_enum!(
    EventWatchStatus {
        Armed => "armed",
        /// It woke its session.
        Fired => "fired",
        Cancelled => "cancelled",
        /// It would have woken its session, but the session had been woken
        /// too often without a person.
        Stopped => "stopped",
    }
);

impl EventWatchStatus {
    /// Whether the session says so: it's waiting, or a person should know why
    /// it no longer is.
    pub(crate) const fn is_shown(self) -> bool {
        matches!(self, Self::Armed | Self::Stopped)
    }
}

/// What a watch waits for: any event of these kinds in any of these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventWatchFilter {
    pub session_ids: Vec<SessionId>,
    pub stream_ids: Vec<StreamId>,
    /// Workflow runs, and streams' attached workflow runs.
    pub run_ids: Vec<Uuid>,
    /// `None` for the outcomes a coordinator usually waits for.
    pub kinds: Option<Vec<String>>,
}

impl EventWatchFilter {
    const fn targets(&self) -> usize {
        self.session_ids
            .len()
            .saturating_add(self.stream_ids.len())
            .saturating_add(self.run_ids.len())
    }
}

/// A session's latest watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventWatch {
    pub filter: EventWatchFilter,
    /// It fires on events recorded after this one.
    #[ts(type = "number")]
    pub cursor: i64,
    pub status: EventWatchStatus,
    /// Why it was cancelled or stopped.
    pub reason: Option<String>,
    /// How often the session was woken since a person last sent it a message.
    pub wakeups: u32,
}

impl EventWatch {
    pub(crate) const fn wakeups_left(&self) -> u32 {
        MAX_WAKEUPS.saturating_sub(self.wakeups)
    }
}

pub(crate) fn load(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<EventWatch>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT filter_json, cursor, status, reason, wakeups
             FROM session_event_watches WHERE session_id = ?1",
            [session_id],
            |row| {
                Ok(EventWatch {
                    filter: db::json_column(row, 0)?,
                    cursor: row.get(1)?,
                    status: row.get(2)?,
                    reason: row.get(3)?,
                    wakeups: row.get(4)?,
                })
            },
        )
        .optional()?)
}

fn event(session: &Session, id: Option<ActionId>, payload: EventPayload, now: Timestamp) -> Event {
    Event {
        id: EventId::generate(),
        stream_id: Some(session.stream_id),
        repository_id: None,
        action_id: id,
        payload,
        occurred_at: now,
    }
}

/// Takes back the message that wakes the session, unless it's on its way.
fn remove_unsent(conn: &Connection, session_id: SessionId) -> Result<bool, CoreError> {
    Ok(conn.execute(
        "DELETE FROM session_queued_messages WHERE sending = 0 AND id =
             (SELECT message_id FROM session_event_watches WHERE session_id = ?1)",
        [session_id],
    )? > 0)
}

fn end(
    conn: &Connection,
    session: &Session,
    status: EventWatchStatus,
    reason: &str,
    id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE session_event_watches SET status = ?2, reason = ?3 WHERE session_id = ?1",
        params![session.id, status, reason],
    )?;
    db::insert_event(
        conn,
        &event(
            session,
            id,
            EventPayload::SessionWatchEnded {
                session_id: session.id,
                reason: reason.to_owned(),
            },
            now,
        ),
    )
}

/// Cancels the session's watch, or the wakeup it queued but hasn't sent.
/// Returns whether there was one.
pub(crate) fn cancel(
    conn: &Connection,
    session: &Session,
    reason: &str,
    id: Option<ActionId>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let unsent = remove_unsent(conn, session.id)?;
    let armed =
        load(conn, session.id)?.is_some_and(|watch| watch.status == EventWatchStatus::Armed);
    if armed || unsent {
        end(conn, session, EventWatchStatus::Cancelled, reason, id, now)?;
    }
    Ok(armed || unsent)
}

pub(crate) fn cancel_for_closed_stream(
    conn: &Connection,
    stream_id: StreamId,
    id: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    for session in store::sessions_for_stream(conn, stream_id, u32::MAX)? {
        let _cancelled = cancel(conn, &session, "The stream was closed.", Some(id), now)?;
    }
    Ok(())
}

/// Whether the stream is snoozed, as the person sees it.
fn is_snoozed(conn: &Connection, stream_id: StreamId, now: Timestamp) -> Result<bool, CoreError> {
    let snoozes = crate::snooze::load_tree(conn, now, stream_id)?;
    let stream = db::require_stream(conn, stream_id)?;
    Ok(crate::snooze::effective_attention(&stream, snoozes.get(&stream_id)) == Attention::Snoozed)
}

/// Whether the session's next queued message is a wakeup its stream's snooze holds.
pub(crate) fn holds_next_message(
    conn: &Connection,
    session_id: SessionId,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let Some(next) = store::next_queued_message(conn, session_id)? else {
        return Ok(false);
    };
    let wakes: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM session_event_watches WHERE session_id = ?1 AND message_id = ?2)",
        params![session_id, next.id],
        |row| row.get(0),
    )?;
    Ok(wakes
        && is_snoozed(
            conn,
            store::require_session(conn, session_id)?.stream_id,
            now,
        )?)
}

/// What to do about an armed watch now.
enum Verdict {
    Wait,
    Fire(Vec<Event>, Vec<TargetState>),
    End(EventWatchStatus, String),
}

fn evaluate(
    conn: &Connection,
    session: &Session,
    watch: &EventWatch,
    now: Timestamp,
) -> Result<Verdict, CoreError> {
    if session.state != SessionState::Idle
        || session.ended_at.is_some()
        || store::next_queued_message(conn, session.id)?.is_some()
        || is_snoozed(conn, session.stream_id, now)?
    {
        return Ok(Verdict::Wait);
    }
    // Permissions and the stream tree can have changed since it was set.
    let targets = match watch_targets(conn, session, &watch.filter) {
        Ok(targets) => targets,
        Err(error @ (CoreError::Invalid(_) | CoreError::NotFound { .. })) => {
            return Ok(Verdict::End(EventWatchStatus::Cancelled, error.to_string()));
        }
        Err(error) => return Err(error),
    };
    let events = watched_events(conn, session, &watch.filter, watch.cursor)?;
    Ok(if events.is_empty() {
        Verdict::Wait
    } else if watch.wakeups_left() == 0 {
        Verdict::End(
            EventWatchStatus::Stopped,
            format!(
                "Something happened, but MergeTray stopped after {MAX_WAKEUPS} wakeups in a row without a message from you."
            ),
        )
    } else {
        Verdict::Fire(events, targets)
    })
}

/// The runner's armed watches that have something to do.
fn due(conn: &Connection, now: Timestamp) -> Result<Vec<SessionId>, CoreError> {
    let armed = conn
        .prepare_cached(
            "SELECT w.session_id FROM session_event_watches w JOIN sessions s ON s.id = w.session_id
             WHERE w.status = 'armed' AND s.state = 'idle' AND s.ended_at IS NULL",
        )?
        .query_map([], |row| row.get::<_, SessionId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut due = Vec::new();
    for session_id in armed {
        let session = store::require_session(conn, session_id)?;
        let Some(watch) = load(conn, session_id)? else {
            continue;
        };
        match evaluate(conn, &session, &watch, now) {
            Ok(Verdict::Wait) => {}
            Ok(Verdict::Fire(..) | Verdict::End(..)) => due.push(session_id),
            Err(error) => {
                tracing::warn!(%session_id, %error, "couldn't check a session's event watch");
            }
        }
    }
    Ok(due)
}

/// One line about an event: its kind, outcome and ids, never its text.
fn describe(event: &Event) -> Result<String, CoreError> {
    let payload = serde_json::to_value(&event.payload)?;
    let text = |key| payload.get(key).and_then(Value::as_str);
    let mut line = event.payload.kind().to_owned();
    if let Some(outcome) = text("status").or_else(|| text("state")) {
        let _written = write!(line, " ({outcome})");
    }
    if let Some(changes) = payload.get("changes").and_then(Value::as_array) {
        let changes: Vec<_> = changes
            .iter()
            .filter_map(|change| change.get("type").and_then(Value::as_str))
            .collect();
        let _written = write!(line, " ({})", changes.join(", "));
    }
    for (label, id) in [
        ("session", text("sessionId").map(str::to_owned)),
        ("workflow run", text("runId").map(str::to_owned)),
        ("stream", event.stream_id.map(|id| id.to_string())),
    ] {
        if let Some(id) = id {
            let _written = write!(line, ", {label} {id}");
        }
    }
    Ok(line)
}

/// The interface recognizes this message's header in `lib/eventWatch.ts`.
fn message(events: &[Event], targets: &[TargetState], cursor: i64) -> Result<String, CoreError> {
    let mut text = "MergeTray: something you were watching happened.\n\nEvents:\n".to_owned();
    for event in events.iter().take(MAX_LISTED_EVENTS) {
        let _written = writeln!(text, "- {}", describe(event)?);
    }
    if let Some(more) = events
        .len()
        .checked_sub(MAX_LISTED_EVENTS)
        .filter(|more| *more > 0)
    {
        let _written = writeln!(text, "- and {more} more");
    }
    text.push_str("\nNow:\n");
    for target in targets {
        let _written = writeln!(
            text,
            "- {} {}: {}{}",
            target.kind.replace('_', " "),
            target.id,
            target.state,
            if target.waiting_on_person {
                ", waiting on a person"
            } else {
                ""
            }
        );
    }
    let _written = write!(
        text,
        "\nThis watch is used up. To wait for more, call watch_events with after: {cursor} and end your turn."
    );
    Ok(text)
}

impl Action {
    pub(crate) const fn is_session_message(&self) -> bool {
        matches!(
            self,
            Self::SendFollowUp { .. }
                | Self::SteerSession { .. }
                | Self::QueueSessionMessage { .. }
                | Self::RetrySession { .. }
                | Self::AnswerSessionQuestion { .. }
        )
    }
}

impl Core {
    pub(crate) fn watch_events(
        &self,
        id: ActionId,
        session_id: SessionId,
        filter: &EventWatchFilter,
        after: Option<i64>,
    ) -> Result<ActionOutcome, CoreError> {
        if !(1..=MAX_TARGETS).contains(&filter.targets()) {
            return Err(CoreError::invalid(format!(
                "Watch between 1 and {MAX_TARGETS} sessions, streams and workflow runs."
            )));
        }
        if filter.session_ids.contains(&session_id) {
            return Err(CoreError::invalid("A session can't watch itself."));
        }
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            let stream = db::require_stream(tx, session.stream_id)?;
            if stream.attention == Attention::Done {
                return Err(CoreError::invalid(
                    "This stream is closed, so nothing would wake this session.",
                ));
            }
            let runs_step: bool = tx.query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM stream_runs WHERE session_id = ?1 AND active = 1)
                     OR EXISTS(SELECT 1 FROM workflow_runs WHERE session_id = ?1 AND status IN {WORKFLOW_EXECUTING_STATUSES})"
                ),
                [session_id],
                |row| row.get(0),
            )?;
            if runs_step {
                return Err(CoreError::invalid(
                    "This session is running a workflow step, which finishes when its turn ends. Use wait_for_events instead.",
                ));
            }
            let _targets = watch_targets(tx, &session, filter)?;
            let latest = latest_sequence(tx)?;
            let cursor = after.map_or(latest, |after| after.min(latest));
            let _replaced = remove_unsent(tx, session_id)?;
            let _rows = tx.execute(
                "INSERT INTO session_event_watches (session_id, filter_json, cursor, status)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(session_id) DO UPDATE SET filter_json = excluded.filter_json,
                 cursor = excluded.cursor, status = excluded.status, reason = NULL, message_id = NULL",
                params![
                    session_id,
                    serde_json::to_string(filter)?,
                    cursor,
                    EventWatchStatus::Armed
                ],
            )?;
            db::insert_event(
                tx,
                &event(
                    &session,
                    Some(id),
                    EventPayload::SessionWatchStarted { session_id },
                    self.now(),
                ),
            )?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(session),
            })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    pub(crate) fn cancel_event_watch(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            if !cancel(
                tx,
                &session,
                "The wait was cancelled.",
                Some(id),
                self.now(),
            )? {
                return Err(CoreError::invalid("This session isn't watching anything."));
            }
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
            })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    pub(crate) fn fire_event_watches(&self) -> Result<(), CoreError> {
        let due = due(&*self.lock()?, self.now())?;
        for session_id in due {
            if let Err(error) =
                self.dispatch(Actor::Automation, Action::FireEventWatch { session_id })
            {
                tracing::warn!(%session_id, %error, "couldn't fire a session's event watch");
            }
        }
        Ok(())
    }

    /// Uses up the watch and queues its message together, so a restart can't
    /// lose or repeat the wakeup.
    pub(crate) fn fire_event_watch(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            let stream = db::require_stream(tx, session.stream_id)?;
            let watch = load(tx, session_id)?
                .filter(|watch| watch.status == EventWatchStatus::Armed)
                .ok_or_else(|| CoreError::invalid("This session isn't watching anything."))?;
            match evaluate(tx, &session, &watch, now)? {
                Verdict::Wait => Err(CoreError::invalid(
                    "There's nothing to wake this session for yet.",
                )),
                Verdict::End(status, reason) => {
                    end(tx, &session, status, &reason, Some(id), now)?;
                    Ok(ActionOutcome::SessionUpdated {
                        stream,
                        session: Box::new(session),
                    })
                }
                Verdict::Fire(events, targets) => {
                    let message_id = Uuid::now_v7().to_string();
                    let text = message(&events, &targets, latest_sequence(tx)?)?;
                    store::enqueue_message(tx, session_id, &message_id, &text, &[], false, now)?;
                    let _rows = tx.execute(
                        "UPDATE session_event_watches
                         SET status = ?2, message_id = ?3, wakeups = wakeups + 1
                         WHERE session_id = ?1",
                        params![session_id, EventWatchStatus::Fired, message_id],
                    )?;
                    db::insert_event(
                        tx,
                        &event(
                            &session,
                            Some(id),
                            EventPayload::SessionWatchFired {
                                session_id,
                                events: u32::try_from(events.len()).unwrap_or(u32::MAX),
                            },
                            now,
                        ),
                    )?;
                    Ok(ActionOutcome::SessionMessageQueued {
                        stream,
                        session: Box::new(session),
                        message_id,
                    })
                }
            }
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    /// A person sent the session a message, so it can be woken again.
    pub(crate) fn allow_wakeups(&self, outcome: &ActionOutcome) -> Result<(), CoreError> {
        let (ActionOutcome::SessionUpdated { session, .. }
        | ActionOutcome::SessionMessageQueued { session, .. }) = outcome
        else {
            return Ok(());
        };
        let _rows = self.lock()?.execute(
            "UPDATE session_event_watches SET wakeups = 0,
             status = CASE status WHEN 'stopped' THEN 'cancelled' ELSE status END
             WHERE session_id = ?1",
            [session.id],
        )?;
        Ok(())
    }
}
