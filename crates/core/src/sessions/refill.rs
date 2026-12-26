//! A single durable retry after a provider reports a quota reset.
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::{Session, SessionState, store};
use crate::actions::{Action, ActionOutcome, Actor};
use crate::domain::Attention;
use crate::error::CoreError;
use crate::ids::{ActionId, SessionId};
use crate::service::Core;
use crate::time::Timestamp;

pub(super) fn codex_reset(limits: &Value) -> Option<Timestamp> {
    let mut reset = None;
    for name in ["primary", "secondary"] {
        let Some(window) = limits.get(name).filter(|window| !window.is_null()) else {
            continue;
        };
        if window.get("usedPercent").and_then(Value::as_f64)? < 100.0 {
            continue;
        }
        let seconds = window.get("resetsAt").and_then(Value::as_i64)?;
        let at = Timestamp::from_millis(seconds.checked_mul(1000)?);
        reset = Some(reset.map_or(at, |previous: Timestamp| previous.max(at)));
    }
    reset
}

pub(super) fn schedule(
    conn: &Connection,
    session: &Session,
    reset: Timestamp,
    now: Timestamp,
) -> Result<(), CoreError> {
    let Some(turn) = session.current_turn_id.as_deref() else {
        return Ok(());
    };
    if reset <= now {
        return Ok(());
    }
    let rows = conn.execute(
        "INSERT INTO session_refill_resumes (session_id, turn_id, resume_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(session_id) DO UPDATE SET turn_id = excluded.turn_id,
         resume_at = excluded.resume_at, attempted = 0
         WHERE session_refill_resumes.turn_id != excluded.turn_id",
        params![session.id, turn, reset.plus_millis(60_000)],
    )?;
    if rows > 0 {
        crate::db::insert_event(
            conn,
            &crate::events::Event {
                id: crate::ids::EventId::generate(),
                stream_id: Some(session.stream_id),
                repository_id: None,
                action_id: None,
                payload: crate::events::EventPayload::SessionRefillScheduled {
                    session_id: session.id,
                    resume_at: reset.plus_millis(60_000),
                },
                occurred_at: now,
            },
        )?;
    }
    Ok(())
}

impl Core {
    pub(crate) fn cancel_refill_resume(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            let rows = tx.execute("UPDATE session_refill_resumes SET attempted = 1 WHERE session_id = ?1 AND attempted = 0", [session_id])?;
            if rows == 0 {
                return Err(CoreError::invalid("No automatic resume is scheduled."));
            }
            crate::db::insert_event(tx, &self.event(id, Some(session.stream_id), None,
                crate::events::EventPayload::SessionRefillCancelled { session_id }))?;
            Ok(ActionOutcome::SessionUpdated { stream: crate::db::require_stream(tx, session.stream_id)?, session: Box::new(session) })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    pub(crate) fn resume_refilled_sessions(&self) -> Result<(), CoreError> {
        let due = {
            let conn = self.lock()?;
            let mut statement = conn.prepare(
                "SELECT session_id FROM session_refill_resumes WHERE attempted = 0 AND resume_at <= ?1",
            )?;
            statement
                .query_map([self.now()], |row| row.get::<_, SessionId>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for session_id in due {
            if let Err(error) =
                self.dispatch(Actor::Automation, Action::ResumeAfterRefill { session_id })
            {
                tracing::warn!(%session_id, %error, "couldn't resume after credit refill");
            }
        }
        Ok(())
    }

    pub(crate) fn resume_after_refill(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let session = {
            let conn = self.lock()?;
            let turn: Option<String> = conn
                .query_row(
                    "UPDATE session_refill_resumes SET attempted = 1
                 WHERE session_id = ?1 AND attempted = 0 AND resume_at <= ?2 RETURNING turn_id",
                    params![session_id, self.now()],
                    |row| row.get(0),
                )
                .optional()?;
            let turn = turn.ok_or_else(|| CoreError::invalid("No credit refill resume is due."))?;
            let session = store::require_session(&conn, session_id)?;
            let newer: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM session_turns WHERE session_id = ?1 AND rowid >
                 (SELECT rowid FROM session_turns WHERE session_id = ?1 AND turn_id = ?2))",
                params![session_id, turn],
                |row| row.get(0),
            )?;
            if session.state != SessionState::Failed || session.ended_at.is_some() || newer {
                return Err(CoreError::invalid(
                    "This session no longer needs a credit refill resume.",
                ));
            }
            // As the person sees them: a woken stream can keep a branch
            // snooze for the rest of its branch.
            let snoozes = crate::snooze::load_tree(&conn, self.now(), session.stream_id)?;
            let mut cursor = Some(session.stream_id);
            while let Some(stream_id) = cursor {
                let stream = crate::db::require_stream(&conn, stream_id)?;
                if crate::snooze::effective_attention(&stream, snoozes.get(&stream_id))
                    != Attention::Active
                {
                    return Err(CoreError::invalid(
                        "Credit refill resume requires an active stream.",
                    ));
                }
                cursor = stream.parent_id;
            }
            session
        };
        let environment = self.usable_environment(&session)?;
        let _claim = self.claim_environment(&environment, Some(session_id))?;
        self.send_follow_up(
            id,
            session_id,
            "Continue from where you stopped before the usage limit.",
            &[],
            super::TurnOptions {
                approval_level: None,
                model: session.model.as_deref(),
                effort: session.reasoning_effort.as_deref(),
                purpose: super::TurnPurpose::Task,
                spoken: false,
            },
        )
    }
}
