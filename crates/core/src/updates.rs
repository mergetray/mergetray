//! Explicit app updates. The core owns admission, status and action history;
//! the desktop injects the platform updater, with no updater access in the UI.
use std::fmt::Debug;
use std::sync::TryLockError;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::db::SESSION_WORKING_STATES;
use crate::error::CoreError;
use crate::ids::ActionId;
use crate::settings::UpdateChannel;

pub trait AppUpdater: Debug + Send + Sync {
    /// Cancel in-flight feed checks during engine shutdown.
    /// Adapters with no blocking I/O need no cancellation work.
    fn cancel_pending(&self) {}

    fn current_version(&self) -> String;
    /// Reads the channel's feed. A later download installs what this found.
    fn check(&self, channel: UpdateChannel) -> Result<Option<UpdateInfo>, CoreError>;
    /// Downloads and verifies the cryptographic update signature.
    fn download(&self, progress: &dyn Fn(usize, Option<u64>)) -> Result<Vec<u8>, CoreError>;
    fn install(&self, bytes: &[u8]) -> Result<(), CoreError>;
    fn restart(&self);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Available,
    UpToDate,
    Downloading,
    Installing,
    Restarting,
    Failed,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateStatus {
    pub configured: bool,
    pub current_version: Option<String>,
    pub phase: UpdatePhase,
    pub update: Option<UpdateInfo>,
    pub downloaded_bytes: usize,
    #[ts(type = "number | null")]
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
    pub running_terminals: usize,
    pub running_streams: u32,
}

impl Core {
    pub fn update_status(&self) -> Result<UpdateStatus, CoreError> {
        let mut status = self
            .updates
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .clone();
        status.configured = self.deps.updater.is_some();
        status.current_version = self
            .deps
            .updater
            .as_ref()
            .map(|updater| updater.current_version());
        status.running_terminals =
            self.running_terminals()?.len() + self.running_setup_terminals()?.len();
        let conn = self.lock()?;
        status.running_streams = conn.query_row(
            &format!("SELECT COUNT(DISTINCT stream_id) FROM sessions WHERE ended_at IS NULL AND state IN {SESSION_WORKING_STATES}"),
            [],
            |row| row.get(0),
        )?;
        Ok(status)
    }

    fn update_progress(&self, change: impl FnOnce(&mut UpdateStatus)) -> Result<(), CoreError> {
        {
            let mut status = self
                .updates
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            change(&mut status);
        }
        self.notify_change();
        Ok(())
    }

    pub(crate) fn run_update_action(
        &self,
        id: ActionId,
        version: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let mut check =
            if version.is_none() {
                Some(self.update_check.try_lock().map_err(|_busy| {
                    CoreError::invalid("An update check is already in progress.")
                })?)
            } else {
                None
            };
        let channel = self.update_channel()?;
        if let Some(last_check) = check.as_mut() {
            **last_check = Some((self.now(), channel));
        }
        let result = match version {
            Some(version) => self.update_and_restart(id, version),
            None => self.check_for_updates(id, channel),
        };
        if let Err(error) = &result {
            self.update_failure(error)?;
        }
        result
    }

    /// Observes the public feed when due, without attributing an action to a person.
    /// The desktop wakes this observer; scheduling and admission belong to the core.
    pub fn poll_app_updates(&self) -> Result<(), CoreError> {
        if self.deps.updater.is_none() || self.is_stopping() {
            return Ok(());
        }
        let _admission = match self.action_gate.try_read() {
            Ok(lease) => lease,
            Err(TryLockError::WouldBlock) => return Ok(()),
            Err(TryLockError::Poisoned(_)) => return Err(CoreError::LockPoisoned),
        };
        let mut last_check = match self.update_check.try_lock() {
            Ok(check) => check,
            Err(TryLockError::WouldBlock) => return Ok(()),
            Err(TryLockError::Poisoned(_)) => return Err(CoreError::LockPoisoned),
        };
        let now = self.now();
        let channel = self.update_channel()?;
        if last_check.is_some_and(|(last, checked)| {
            checked == channel && now < last.plus_millis(30 * 60_000)
        }) {
            return Ok(());
        }
        *last_check = Some((now, channel));
        let result = self.observe_app_update(channel);
        if let Err(error) = &result {
            self.update_failure(error)?;
        }
        result
    }

    fn update_failure(&self, error: &CoreError) -> Result<(), CoreError> {
        self.update_progress(|status| {
            status.phase = UpdatePhase::Failed;
            status.error = Some(error.to_string());
        })
    }

    fn update_channel(&self) -> Result<UpdateChannel, CoreError> {
        Ok(self.lock()?.query_row(
            "SELECT update_channel FROM settings WHERE id = 1",
            [],
            |row| row.get(0),
        )?)
    }

    /// Drops what the previous channel offered. The next poll checks the new one.
    pub(crate) fn forget_available_update(&self) -> Result<(), CoreError> {
        self.update_progress(|status| {
            status.phase = UpdatePhase::Idle;
            status.update = None;
            status.error = None;
        })
    }

    fn check_for_updates(
        &self,
        id: ActionId,
        channel: UpdateChannel,
    ) -> Result<ActionOutcome, CoreError> {
        self.observe_app_update(channel)?;
        let status = self.update_status()?;
        self.commit(id, |_| Ok(ActionOutcome::UpdateStatusChanged { status }))
    }

    fn observe_app_update(&self, channel: UpdateChannel) -> Result<(), CoreError> {
        let updater =
            self.deps.updater.as_ref().ok_or_else(|| {
                CoreError::invalid("App updates are not configured for this build.")
            })?;
        self.update_progress(|status| {
            status.phase = UpdatePhase::Checking;
            status.error = None;
        })?;
        let result = updater.check(channel);
        if self.is_stopping() {
            return Ok(());
        }
        let update = result?;
        {
            let mut status = self
                .updates
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            // Read under the status lock: a channel saved after this clears the
            // status once we let go of it.
            if self.update_channel()? != channel {
                return Ok(());
            }
            status.phase = if update.is_some() {
                UpdatePhase::Available
            } else {
                UpdatePhase::UpToDate
            };
            status.update = update;
        }
        self.notify_change();
        Ok(())
    }

    fn update_and_restart(&self, id: ActionId, version: &str) -> Result<ActionOutcome, CoreError> {
        let updater =
            self.deps.updater.as_ref().ok_or_else(|| {
                CoreError::invalid("App updates are not configured for this build.")
            })?;
        let update = self
            .update_status()?
            .update
            .ok_or_else(|| CoreError::invalid("Check for updates before updating."))?;
        if update.version != version {
            return Err(CoreError::invalid(
                "The available update changed. Close this dialog and review the new version.",
            ));
        }
        self.update_progress(|status| {
            status.phase = UpdatePhase::Downloading;
            status.error = None;
            status.downloaded_bytes = 0;
            status.total_bytes = None;
        })?;
        let bytes = updater.download(&|downloaded, total| {
            if let Ok(mut status) = self.updates.lock() {
                status.downloaded_bytes = downloaded;
                status.total_bytes = total;
            }
        });
        let bytes = match bytes {
            Err(CoreError::UpdateDownloadNotFound) => {
                self.observe_app_update(self.update_channel()?)?;
                if self
                    .update_status()?
                    .update
                    .is_some_and(|latest| latest.version != version)
                {
                    return Err(CoreError::invalid(
                        "A newer update is available. Please try again to download the new version.",
                    ));
                }
                return Err(CoreError::UpdateDownloadNotFound);
            }
            result => result?,
        };
        self.update_progress(|status| status.phase = UpdatePhase::Installing)?;
        updater.install(&bytes)?;
        self.update_progress(|status| status.phase = UpdatePhase::Restarting)?;
        let status = self.update_status()?;
        let outcome = self.commit(id, |_| Ok(ActionOutcome::UpdateStatusChanged { status }))?;
        self.shutdown();
        updater.restart();
        Ok(outcome)
    }
}
