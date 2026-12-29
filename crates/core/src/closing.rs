//! Closing a stream (archiving it as Done or Cancelled) stops everything
//! still running for it, whoever closes it: its preview servers, the workflow
//! runs working in it, its agent sessions, and its terminals. Every way of
//! closing goes through `SetAttention`, which calls `stop_stream_processes`;
//! closing a branch closes each sub-stream with its own `SetAttention`.
//! Only the stream's own processes are touched.

use std::time::{Duration, Instant};

use crate::actions::Actor;
use crate::db;
use crate::domain::{Attention, TerminalEndReason};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, SessionId, StreamId};
use crate::service::Core;
use crate::sessions::Session;
use crate::sessions::store;

/// How long closing waits for its terminals to exit before moving on.
const TERMINAL_STOP_WAIT: Duration = Duration::from_secs(3);

impl Core {
    /// Sessions closing leaves running: the agent closing its own stream is
    /// still in the turn that asked, and the workflow step session automation
    /// just stopped is already winding down.
    pub(crate) fn closing_exemptions(
        &self,
        actor: Actor,
        stream_id: StreamId,
    ) -> Result<Vec<SessionId>, CoreError> {
        Ok(match actor {
            Actor::Agent { session_id } => vec![session_id],
            Actor::Automation => self
                .closing_past
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?
                .get(&stream_id)
                .copied()
                .into_iter()
                .collect(),
            Actor::Human
            | Actor::Hook
            | Actor::Sync
            | Actor::External { .. }
            | Actor::Source { .. } => Vec::new(),
        })
    }

    /// Stops everything still running for `stream_id` as part of closing it
    /// (action `id`), apart from the sessions in `keep`, and returns the
    /// sessions it interrupted. A preview that can't be torn down refuses the
    /// close before anything else is stopped.
    ///
    /// This runs before the close commits, since stopping can't happen inside
    /// its transaction. If a later step fails, or the commit's recheck
    /// refuses (a required sub-stream opened meanwhile), the stream stays open
    /// with what was already stopped staying stopped: those are all things
    /// the person can start again, and the refusal is in the action log.
    pub(crate) fn stop_stream_processes(
        &self,
        id: ActionId,
        stream_id: StreamId,
        keep: &[SessionId],
    ) -> Result<Vec<SessionId>, CoreError> {
        self.tear_down_preview(id, stream_id, None)?;
        self.stop_runs_for_closed_stream(id, stream_id, keep)?;
        let interrupted = self.stop_stream_sessions(id, stream_id, keep)?;
        self.close_stream_terminals(id, stream_id)?;
        Ok(interrupted)
    }

    /// Ends the stream's idle sessions and interrupts its working ones (a
    /// headless agent's process is stopped with everything it started).
    /// Returns the interrupted ones, which `end_after_close` ends once the
    /// close has committed and their turn has settled.
    fn stop_stream_sessions(
        &self,
        id: ActionId,
        stream_id: StreamId,
        keep: &[SessionId],
    ) -> Result<Vec<SessionId>, CoreError> {
        let sessions = store::sessions_for_stream(&*self.lock()?, stream_id, u32::MAX)?;
        let mut interrupted = Vec::new();
        for session in sessions
            .into_iter()
            .filter(|session| session.ended_at.is_none() && !keep.contains(&session.id))
        {
            if !session.state.is_active() {
                self.end_inactive_session(id, session.id)?;
            } else if let Err(error) = self.stop_turn(session.id) {
                // It may have finished on its own since it was listed.
                if store::require_session(&*self.lock()?, session.id)?
                    .state
                    .is_active()
                {
                    return Err(error);
                }
                interrupted.push(session.id);
            } else {
                interrupted.push(session.id);
            }
        }
        Ok(interrupted)
    }

    /// After closing (action `id`) committed, ends the sessions it
    /// interrupted: at once where their turn has settled, otherwise from the
    /// runner once it does.
    pub(crate) fn end_after_close(
        &self,
        id: ActionId,
        interrupted: &[SessionId],
    ) -> Result<(), CoreError> {
        if interrupted.is_empty() {
            return Ok(());
        }
        self.ending_after_close
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .extend(interrupted.iter().map(|session_id| (*session_id, id)));
        self.end_sessions_closing_interrupted()
    }

    /// Ends the sessions closing interrupted once their turn has settled, as
    /// part of the closing action. A session whose stream was reopened in the
    /// meantime, or is gone, is left alone. One that fails to end is logged
    /// and retried on the next pass without holding up the others.
    ///
    /// The pending list is only in memory: a session interrupted just before
    /// MergeTray quits stays interrupted but not ended after a restart. It
    /// holds nothing running, and ending it by hand still works.
    pub(crate) fn end_sessions_closing_interrupted(&self) -> Result<(), CoreError> {
        let pending: Vec<(SessionId, ActionId)> = self
            .ending_after_close
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .iter()
            .map(|(session_id, id)| (*session_id, *id))
            .collect();
        for (session_id, id) in pending {
            let end = {
                let conn = self.lock()?;
                match store::require_session(&conn, session_id) {
                    Ok(session) if session.state.is_active() => continue,
                    Ok(session) => {
                        session.ended_at.is_none()
                            && db::require_stream(&conn, session.stream_id)
                                .is_ok_and(|stream| stream.attention == Attention::Done)
                    }
                    Err(_missing) => false,
                }
            };
            if end && let Err(error) = self.end_inactive_session(id, session_id) {
                // Left pending to retry on the next pass.
                tracing::warn!(%session_id, %error, "could not end a closed stream's session");
                continue;
            }
            if let Ok(mut pending) = self.ending_after_close.lock() {
                let _settled = pending.remove(&session_id);
            }
        }
        Ok(())
    }

    /// Closes the stream's running terminals and waits briefly for them to
    /// exit, so the worktree can be retired. One still exiting keeps it, and
    /// the Worktrees page says why.
    fn close_stream_terminals(&self, id: ActionId, stream_id: StreamId) -> Result<(), CoreError> {
        let running = self.terminals.running_for_stream(stream_id)?;
        if running.is_empty() {
            return Ok(());
        }
        let mut closed = Vec::new();
        for terminal_id in running {
            match self.terminals.end(terminal_id, TerminalEndReason::Closed) {
                Ok(()) => closed.push(terminal_id),
                // It exited on its own since it was listed.
                Err(_) if !self.terminals.is_running(terminal_id)? => {}
                Err(error) => return Err(error),
            }
        }
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let stream = db::require_stream(&tx, stream_id)?;
            for terminal_id in &closed {
                db::insert_event(
                    &tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::TerminalClosed {
                            terminal_id: *terminal_id,
                        },
                    ),
                )?;
            }
            tx.commit()?;
        }
        let deadline = Instant::now() + TERMINAL_STOP_WAIT;
        while !self.terminals.running_for_stream(stream_id)?.is_empty() {
            if Instant::now() >= deadline {
                tracing::warn!(%stream_id, "a closed stream's terminal is still exiting");
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    /// A session of the stream still winding down, which its worktree's
    /// retirement waits for.
    pub(crate) fn stopping_session(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<Session>, CoreError> {
        Ok(
            store::sessions_for_stream(&*self.lock()?, stream_id, u32::MAX)?
                .into_iter()
                .find(|session| session.ended_at.is_none() && session.state.is_active()),
        )
    }
}
