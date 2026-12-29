//! Shared session and turn bookkeeping for providers running a JSONL child.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde_json::Value;

use crate::actions::ActionOutcome;
use crate::claude::process::ClaudeProcess;
use crate::db;
use crate::domain::Environment;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, RepositoryId, SessionId};
use crate::pi::process::PiProcess;
use crate::service::Core;

use super::ApprovalDecision;
use super::antigravity::Antigravity;
use super::processes::{Processes, Supervised};
use super::runtime::SessionRuntime;
use super::{
    ModelOption, Session, SessionItem, SessionItemRecord, SessionLaunch, SessionProvider,
    SessionState, TurnStatus, store,
};

/// How long an inactive headless agent process (Claude Code, Pi, or
/// Antigravity) stays warm before MergeTray stops it to reclaim memory.
/// The next follow-up resumes the conversation transparently.
pub const HEADLESS_IDLE_TIMEOUT_MILLIS: i64 = 10 * 60 * 1000;

pub(super) trait ApprovalResponder {
    fn respond_approval(&self, request_id: &Value, response: &Value) -> Result<(), CoreError>;
}

pub(super) trait HeadlessProvider: Supervised + ApprovalResponder + Sized {
    const PROVIDER: SessionProvider;
    /// Whether requested model and effort overrides are persisted before spawning.
    /// Providers that negotiate model/effort during spawn persist them there instead.
    const PERSISTS_MODEL_BEFORE_SPAWN: bool = true;
    /// Whether an active turn can be steered mid-turn.
    const SUPPORTS_STEER: bool = true;

    fn processes(runtime: &SessionRuntime) -> &Processes<Self>;
    fn check_launch(
        _conn: &rusqlite::Connection,
        _repository_id: Option<RepositoryId>,
    ) -> Result<(), CoreError> {
        Ok(())
    }
    fn check_effort(effort: &str) -> Result<(), CoreError>;
    fn initial_thread_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }
    fn spawn(
        core: &Core,
        session: &Session,
        environment: &Environment,
        resume: bool,
    ) -> Result<Arc<Self>, CoreError>;
    /// True when the provider handled the prompt without starting a model turn.
    fn start_turn(&self, core: &Core, text: &str) -> Result<bool, CoreError>;
    fn steer_unsupported() -> CoreError {
        CoreError::invalid(format!(
            "{} doesn't support steering mid-turn. Queue the message for the next turn instead.",
            Self::PROVIDER.name()
        ))
    }
    fn steer(&self, _text: &str) -> Result<(), CoreError> {
        Err(Self::steer_unsupported())
    }
    fn can_follow_up(&self) -> bool {
        true
    }
    fn has_background_tasks(&self) -> bool {
        false
    }
    fn interrupt(runtime: &SessionRuntime, session_id: SessionId) -> bool {
        Self::processes(runtime).stop(session_id)
    }
    fn approval_response(
        stored: &store::StoredApproval,
        decision: Option<ApprovalDecision>,
        answers: Option<BTreeMap<String, Vec<String>>>,
    ) -> Result<Value, CoreError>;
    fn models(core: &Core) -> Result<Vec<ModelOption>, CoreError>;
}

/// A model or effort as chosen: blank means "not chosen".
fn chosen(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

impl Core {
    pub(super) fn launch_headless_session<P: HeadlessProvider, F>(
        &self,
        id: ActionId,
        launch: &SessionLaunch<'_>,
        outcome: F,
    ) -> Result<ActionOutcome, CoreError>
    where
        F: FnOnce(
            &rusqlite::Transaction<'_>,
            Session,
            &str,
            bool,
        ) -> Result<ActionOutcome, CoreError>,
    {
        let SessionLaunch {
            ref execution_policy,
            approval_level,
            stream_id,
            prompt,
            files,
            model,
            effort,
            ref task,
            preview_setup,
            ..
        } = *launch;
        super::policy::validate(execution_policy, P::PROVIDER)?;
        let model = chosen(model);
        let effort = chosen(effort);
        if let Some(effort) = effort {
            P::check_effort(effort)?;
        }
        let (prompt, _files) = super::actions::prompt_with_files(prompt, files)?;
        {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, stream_id)?;
            P::check_launch(&conn, stream.repository_id)?;
        }
        let (environment, environment_created) = self.ensure_environment(id, stream_id)?;
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        let now = self.now();
        let session = Session {
            execution_policy: execution_policy.clone(),
            approval_level,
            id: SessionId::generate(),
            stream_id,
            environment_id: environment.id,
            provider: P::PROVIDER,
            provider_thread_id: P::initial_thread_id(),
            title: super::actions::session_title(&prompt, task.as_ref()),
            brief: self.brief_for(&stream, &environment, launch.brief_kind())?,
            state: SessionState::Starting,
            state_detail: None,
            current_turn_id: None,
            // The provider reports the resolved model after launch.
            model: model.map(ToOwned::to_owned),
            reasoning_effort: effort.map(ToOwned::to_owned),
            reviewed_turn_id: None,
            ended_at: None,
            task: task.clone(),
            created_at: now,
            updated_at: now,
        };
        let _was = self.sessions.set_spoken(session.id, launch.spoken);
        self.record_new_session(id, &session, stream.repository_id, launch)?;
        let started = P::spawn(self, &session, &environment, false).and_then(|process| {
            self.start_headless_turn(
                process.as_ref(),
                &session,
                &environment,
                &prompt,
                super::TurnPurpose::Task,
            )
        });
        let turn_id = match started {
            Ok(turn_id) => turn_id,
            Err(error) => {
                if preview_setup && let Some(repository_id) = stream.repository_id {
                    self.clear_preview_setup(repository_id, session.id);
                }
                let _stopped = P::processes(&self.sessions).stop(session.id);
                self.fail_session(id, session.id, &error.to_string())?;
                return Err(error);
            }
        };
        self.commit(id, |tx| {
            let current = store::require_session(tx, session.id)?;
            outcome(tx, current, &turn_id, environment_created)
        })
    }

    pub(super) fn steer_headless<P: HeadlessProvider>(
        &self,
        id: ActionId,
        session: &Session,
        turn_id: &str,
        text: &str,
    ) -> Result<ActionOutcome, CoreError> {
        if !P::SUPPORTS_STEER {
            return Err(P::steer_unsupported());
        }
        let process = P::processes(&self.sessions)
            .running(session.id)
            .ok_or_else(|| CoreError::invalid(format!("{} is not running.", P::PROVIDER.name())))?;
        store::upsert_item(
            &*self.lock()?,
            session.id,
            &SessionItemRecord {
                item_id: format!("prompt-{id}"),
                turn_id: turn_id.to_owned(),
                item: SessionItem::UserMessage {
                    text: text.to_owned(),
                },
                completed_at: self.now(),
            },
        )?;
        process.steer(text)?;
        self.commit(id, |tx| {
            let current = store::require_session(tx, session.id)?;
            self.sessions.wake_for_turn(tx, &current, Some(id))?;
            let stream = db::require_stream(tx, current.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(current),
            })
        })
    }

    pub(super) fn headless_follow_up<P: HeadlessProvider>(
        &self,
        id: ActionId,
        session: &Session,
        environment: &Environment,
        text: &str,
        options: super::TurnOptions<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        P::check_launch(&*self.lock()?, environment.repository_id)?;
        super::policy::validate(&session.execution_policy, P::PROVIDER)?;
        let model = chosen(options.model);
        let effort = chosen(options.effort);
        if let Some(effort) = effort {
            P::check_effort(effort)?;
        }
        let changes_launch = options
            .approval_level
            .is_some_and(|level| Some(level) != session.approval_level)
            || model.is_some_and(|model| session.model.as_deref() != Some(model))
            || effort.is_some_and(|effort| session.reasoning_effort.as_deref() != Some(effort));
        if P::PERSISTS_MODEL_BEFORE_SPAWN {
            store::save_session_model(&*self.lock()?, session.id, model, effort)?;
        }
        // The model, effort, and approval level are chosen at launch; the next process resumes with them.
        let process = P::processes(&self.sessions)
            .running(session.id)
            .filter(|process| !changes_launch && process.can_follow_up());
        let process = if let Some(process) = process {
            process
        } else {
            let mut current = store::require_session(&*self.lock()?, session.id)?;
            current.model = model.map(ToOwned::to_owned).or(current.model);
            current.reasoning_effort = effort.map(ToOwned::to_owned).or(current.reasoning_effort);
            current.approval_level = options.approval_level.or(current.approval_level);
            match P::spawn(self, &current, environment, true) {
                Ok(process) => {
                    store::save_approval_level(&*self.lock()?, session.id, options.approval_level)?;
                    process
                }
                Err(error) => {
                    self.fail_session(id, session.id, &error.to_string())?;
                    return Err(error);
                }
            }
        };
        let _turn_id = self.start_headless_turn(
            process.as_ref(),
            session,
            environment,
            text,
            options.purpose,
        )?;
        self.commit(id, |tx| {
            let current = store::require_session(tx, session.id)?;
            self.sessions.wake_for_turn(tx, &current, Some(id))?;
            let stream = db::require_stream(tx, current.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(current),
            })
        })
    }

    /// Records a new turn with the person's message, then sends it. Recorded
    /// first, so everything the provider says about the turn finds it.
    fn start_headless_turn<P: HeadlessProvider>(
        &self,
        process: &P,
        session: &Session,
        environment: &Environment,
        text: &str,
        purpose: super::TurnPurpose,
    ) -> Result<String, CoreError> {
        let turn_id = format!("turn-{}", uuid::Uuid::now_v7().simple());
        let session_id = session.id;
        self.sessions.clear_suggestion(session_id);
        self.sessions.clear_streaming_buffers(session_id);
        self.sessions
            .begin_turn_diff(session, environment, purpose)?;
        let now = self.now();
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut session = store::require_session(&tx, session_id)?;
            let _environment = super::actions::usable_environment_on(&tx, &session)?;
            if store::record_turn_started(&tx, session_id, &turn_id, now)? {
                self.sessions.wake_for_turn(&tx, &session, None)?;
                db::insert_event(
                    &tx,
                    &self.sessions.event(
                        &session,
                        EventPayload::SessionTurnStarted {
                            session_id,
                            turn_id: turn_id.clone(),
                        },
                    ),
                )?;
            }
            super::results::bind_turn(&tx, &session, &turn_id)?;
            store::upsert_item(
                &tx,
                session_id,
                &SessionItemRecord {
                    item_id: format!("prompt-{turn_id}"),
                    turn_id: turn_id.clone(),
                    item: SessionItem::UserMessage {
                        text: text.to_owned(),
                    },
                    completed_at: now,
                },
            )?;
            if !session.state.is_active() {
                crate::workflows::attached::clear_stopped_detail(&tx, session.stream_id, now)?;
            }
            session.state = SessionState::Working;
            session.state_detail = None;
            session.current_turn_id = Some(turn_id.clone());
            session.updated_at = now;
            store::save_session_state(&tx, &session)?;
            tx.commit()?;
        }
        self.sessions.changed(session_id);
        match process.start_turn(self, text) {
            Ok(true) => {
                self.sessions.finish_headless_turn(
                    session_id,
                    TurnStatus::Completed,
                    None,
                    None,
                )?;
            }
            Ok(false) => {}
            Err(error) => {
                self.sessions.finish_headless_turn(
                    session_id,
                    TurnStatus::Failed,
                    Some(&error.to_string()),
                    None,
                )?;
                return Err(error);
            }
        }
        Ok(turn_id)
    }

    pub(super) fn headless_approval_responder<P: HeadlessProvider + 'static>(
        &self,
        session_id: SessionId,
        generation: u64,
    ) -> Option<Arc<dyn ApprovalResponder>> {
        P::processes(&self.sessions)
            .running(session_id)
            .filter(|process| process.generation() == generation)
            .map(|process| -> Arc<dyn ApprovalResponder> { process })
    }

    /// Stops idle headless agent processes (Claude Code, Pi, Antigravity) that
    /// have been inactive for at least [`HEADLESS_IDLE_TIMEOUT_MILLIS`]. The
    /// next follow-up resumes the conversation transparently in a fresh process.
    /// Returns the number of processes stopped.
    pub fn reap_idle_headless_processes(&self) -> usize {
        if self.is_stopping() {
            return 0;
        }
        let now = self.now();
        self.reap_idle_for::<ClaudeProcess>(now)
            .saturating_add(self.reap_idle_for::<PiProcess>(now))
            .saturating_add(self.reap_idle_for::<Antigravity>(now))
    }

    fn reap_idle_for<P: HeadlessProvider>(&self, now: crate::time::Timestamp) -> usize {
        let mut reaped: usize = 0;
        for (session_id, generation) in P::processes(&self.sessions).running_entries() {
            if self.is_stopping() {
                break;
            }
            if self.reap_idle_headless_process::<P>(session_id, generation, now) {
                reaped = reaped.saturating_add(1);
            }
        }
        reaped
    }

    fn reap_idle_headless_process<P: HeadlessProvider>(
        &self,
        session_id: SessionId,
        generation: u64,
        now: crate::time::Timestamp,
    ) -> bool {
        let Ok(admission) = self.sessions.follow_up_admission(session_id) else {
            return false;
        };
        // Skip sessions with an in-flight follow-up, queued send, or end_session.
        let Ok(_admission) = admission.try_lock() else {
            return false;
        };
        if P::processes(&self.sessions)
            .running(session_id)
            .filter(|process| process.generation() == generation)
            .is_some_and(|process| process.has_background_tasks())
        {
            return false;
        }
        let should_reap = {
            let Ok(conn) = self.lock() else {
                return false;
            };
            match store::load_session(&conn, session_id) {
                Ok(Some(session)) => {
                    let idle_for = now
                        .as_millis()
                        .saturating_sub(session.updated_at.as_millis());
                    if session.state.is_active() || idle_for < HEADLESS_IDLE_TIMEOUT_MILLIS {
                        false
                    } else {
                        let has_runnable_queued = session.state == SessionState::Idle
                            && session.ended_at.is_none()
                            && store::next_queued_message(&conn, session_id).is_ok_and(|queued| {
                                queued.is_some_and(|message| message.send_error.is_none())
                            });
                        !has_runnable_queued
                    }
                }
                Ok(None) => true,
                Err(error) => {
                    tracing::warn!(%error, %session_id, "couldn't check session for idle reaping");
                    false
                }
            }
        };
        if !should_reap {
            return false;
        }
        let removed = P::processes(&self.sessions).remove_if_generation(session_id, generation);
        if removed {
            self.sessions
                .revoke_control_process(P::PROVIDER, generation);
            tracing::debug!(
                %session_id,
                provider = %P::PROVIDER,
                generation,
                "reaped idle headless agent process"
            );
        }
        removed
    }
}

impl SessionRuntime {
    pub(super) fn headless_closed<P: HeadlessProvider>(
        &self,
        process: &P,
        closed_error: impl FnOnce() -> String,
        finish_pending: impl FnOnce() -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        let session_id = process.session_id();
        self.revoke_control_process(P::PROVIDER, process.generation());
        if !P::processes(self).exited(process) {
            // A newer process took over (a model change); it owns the session now.
            return Ok(());
        }
        if self.quitting.load(Ordering::SeqCst) {
            return Ok(());
        }
        let session = {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            store::require_session(&conn, session_id)?
        };
        if !session.state.is_active() {
            return Ok(());
        }
        finish_pending()?;
        if process.was_stopped() {
            return self.finish_headless_turn(session_id, TurnStatus::Interrupted, None, None);
        }
        let message = closed_error();
        self.finish_headless_turn(session_id, TurnStatus::Failed, Some(&message), None)?;
        let Some(conn) = self.writable()? else {
            return Ok(());
        };
        db::insert_event(
            &conn,
            &self.event(
                &session,
                EventPayload::SessionFailed {
                    session_id,
                    message,
                },
            ),
        )?;
        Ok(())
    }
}
