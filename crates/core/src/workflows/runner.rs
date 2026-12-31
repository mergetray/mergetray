//! The workflow runner: one pass admits due occurrences, stops runs past
//! their deadline, and starts queued runs while there's room. The app calls
//! it on a timer and whenever an action may have given it work; every change
//! it makes is an action by `Actor::Automation`.
//!
//! Due times are durable (each workflow's cursor), so a pass after a
//! restart, a wake from sleep, or a clock change decides from the database,
//! not from timers.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::{Action, ActionOutcome, Actor};
use crate::error::CoreError;
use crate::service::Core;
use crate::time::Timestamp;

/// How the scheduler is doing, for the Automations view.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SchedulerHealth {
    /// When the runner last looked for due work; `None` before its first pass.
    pub last_pass_at: Option<Timestamp>,
    /// The last thing that went wrong in a pass, if the latest pass had trouble.
    pub last_error: Option<String>,
    /// Runs waiting for a free slot.
    pub queued: u32,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunnerPass {
    pub admitted: u32,
    pub started: u32,
    pub stopped: u32,
}

impl RunnerPass {
    pub const fn changed(self) -> bool {
        self.admitted > 0 || self.started > 0 || self.stopped > 0
    }
}

/// Wakes the runner early when an action gives it work.
#[derive(Debug, Default)]
pub(crate) struct RunnerSignal {
    pending: Mutex<bool>,
    wake: Condvar,
}

impl RunnerSignal {
    pub(crate) fn notify(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = true;
            self.wake.notify_all();
        }
    }

    pub(crate) fn wait(&self, timeout: Duration) {
        let Ok(pending) = self.pending.lock() else {
            return;
        };
        if let Ok((mut pending, _timed_out)) =
            self.wake
                .wait_timeout_while(pending, timeout, |pending| !*pending)
        {
            *pending = false;
        }
    }
}

impl Core {
    /// One pass of the workflow runner. Does nothing once shutdown has begun.
    pub fn run_workflows(&self) -> RunnerPass {
        let mut pass = RunnerPass::default();
        if self.is_stopping() {
            return pass;
        }
        let mut errors = Vec::new();
        if let Err(error) = self.end_sessions_closing_interrupted() {
            errors.push(error.to_string());
        }
        if let Err(error) = self.retire_deferred_worktrees() {
            errors.push(error.to_string());
        }
        if let Err(error) = self.resume_refilled_sessions() {
            errors.push(error.to_string());
        }
        if let Err(error) = self.fire_event_watches() {
            errors.push(error.to_string());
        }
        if let Err(error) = self.send_queued_session_messages() {
            errors.push(error.to_string());
        }
        if let Err(error) = self.restart_after_design_work() {
            errors.push(error.to_string());
        }
        // What an agent or editor changed in an open sketch goes back home.
        if let Err(error) = self.save_sketches_back() {
            errors.push(error.to_string());
        }
        match self.expire_bounded_workflows() {
            Ok(stopped) => pass.stopped = pass.stopped.saturating_add(stopped),
            Err(error) => errors.push(error.to_string()),
        }
        match self.resume_workflow_waits() {
            Ok(resumed) => pass.started = pass.started.saturating_add(resumed),
            Err(error) => errors.push(error.to_string()),
        }
        if let Err(error) = self.admit_due(&mut pass, &mut errors) {
            errors.push(error.to_string());
        }
        if let Err(error) = self.stop_overdue(&mut pass, &mut errors) {
            errors.push(error.to_string());
        }
        if let Err(error) = self.start_queued(&mut pass, &mut errors) {
            errors.push(error.to_string());
        }
        if let Err(error) = self.advance_stream_runs(&mut pass, &mut errors) {
            errors.push(error.to_string());
        }
        if let Ok(mut health) = self.runner_health.lock() {
            health.last_pass_at = Some(self.now());
            health.last_error = errors.pop();
        }
        if pass.changed() {
            self.notify_change();
        }
        pass
    }

    /// Waits until an action gives the runner work, or `timeout` passes.
    pub fn wait_for_workflow_work(&self, timeout: Duration) {
        self.runner_signal.wait(timeout);
    }

    pub(crate) fn scheduler_health(&self) -> Result<SchedulerHealth, CoreError> {
        let mut health = self
            .runner_health
            .lock()
            .map(|health| health.clone())
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let conn = self.lock()?;
        health.queued =
            u32::try_from(crate::workflows::runs::count(&conn, false)?).unwrap_or(u32::MAX);
        Ok(health)
    }

    fn admit_due(&self, pass: &mut RunnerPass, errors: &mut Vec<String>) -> Result<(), CoreError> {
        let workflows = {
            let conn = self.lock()?;
            crate::workflows::runs::observe_events(&conn)?;
            crate::workflows::runs::due(&conn, self.now())?
        };
        for workflow_id in workflows {
            match self.dispatch(Actor::Automation, Action::AdmitWorkflowRun { workflow_id }) {
                Ok(ActionOutcome::WorkflowRunUpdated { .. }) => {
                    pass.admitted = pass.admitted.saturating_add(1);
                }
                Ok(_) => {}
                Err(error) => errors.push(error.to_string()),
            }
        }
        Ok(())
    }

    fn stop_overdue(
        &self,
        pass: &mut RunnerPass,
        errors: &mut Vec<String>,
    ) -> Result<(), CoreError> {
        let workflows = crate::workflows::runs::overdue(&*self.lock()?, self.now())?;
        for run_id in workflows {
            match self.dispatch(Actor::Automation, Action::ExpireWorkflowRun { run_id }) {
                Ok(_) => pass.stopped = pass.stopped.saturating_add(1),
                Err(error) => errors.push(error.to_string()),
            }
        }
        Ok(())
    }

    /// Starts queued runs, oldest first, while fewer than the limit are
    /// executing. Waiting for an approval still counts as executing.
    fn start_queued(
        &self,
        pass: &mut RunnerPass,
        errors: &mut Vec<String>,
    ) -> Result<(), CoreError> {
        // Each start either moves a run out of the queue or fails it, so
        // this ends; the bound is a guard against a surprise.
        for _ in 0..64 {
            if self.is_stopping() {
                return Ok(());
            }
            let next = {
                let conn = self.lock()?;
                crate::workflows::runs::next_startable(&conn)?
            };
            let Some((run_id, _)) = next else {
                return Ok(());
            };
            let workflow_steps = crate::workflows::runs::load(&*self.lock()?, run_id)?
                .steps
                .len();
            match self.dispatch(Actor::Automation, Action::AdvanceWorkflowRun { run_id }) {
                Ok(_) => pass.started = pass.started.saturating_add(1),
                Err(error) => {
                    // A run that failed to start says why on the run itself.
                    // One that couldn't even be claimed is the runner's
                    // problem; don't spin on it.
                    let current = crate::workflows::runs::load(&*self.lock()?, run_id)?;
                    let still_queued = current.status
                        == crate::workflows::WorkflowRunStatus::Queued
                        && current.steps.len() == workflow_steps;
                    if still_queued {
                        errors.push(error.to_string());
                        return Ok(());
                    }
                    pass.started = pass.started.saturating_add(1);
                }
            }
        }
        Ok(())
    }
}
