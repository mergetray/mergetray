//! Engine startup and shutdown, independent of a desktop or transport.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::error::CoreError;
use crate::external_actions::ControlServer;
use crate::remote::RemoteHostManager;
use crate::remote_access::RemoteHostStatus;
use crate::triggers::sources::http::HttpServer;
use crate::{Core, CoreDeps};

const WORK_TICK: Duration = Duration::from_secs(15);

/// How long the runtime waits on its own. Hosts use the default; tests
/// shorten it so they don't sit out real-time ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// How often pull request sync, trigger sources, app update checks,
    /// workflow session classification and idle headless agent reaping look
    /// again when nothing wakes them.
    pub poll_tick: Duration,
    /// How long to keep trying for a data directory another process holds.
    pub ownership_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            poll_tick: Duration::from_secs(5),
            ownership_wait: crate::db::OWNERSHIP_WAIT,
        }
    }
}

/// Owns the engine's background workers and local servers. Keep this alive
/// while serving requests; explicit shutdown and dropping it both stop and
/// join its workers. Desktop services belong to the shell.
#[derive(Debug)]
pub struct Runtime {
    core: Arc<Core>,
    workers: Vec<JoinHandle<()>>,
    control: Option<ControlServer>,
    http: Option<HttpServer>,
    remote_host: Option<RemoteHostManager>,
    webhook_error: Option<io::Error>,
}

impl Runtime {
    /// Opens the engine and starts its services. A zero port requests an
    /// isolated webhook endpoint. As on desktop, an unavailable webhook port
    /// leaves the engine running; the host must report `webhook_error`.
    /// Other startup failures stop everything already started before returning.
    pub fn start(database: &Path, deps: CoreDeps, webhook_port: u16) -> Result<Self, CoreError> {
        Self::start_timed(database, deps, webhook_port, Timing::default())
    }

    /// [`Runtime::start`], waiting as `timing` says.
    pub fn start_timed(
        database: &Path,
        deps: CoreDeps,
        webhook_port: u16,
        timing: Timing,
    ) -> Result<Self, CoreError> {
        Self::start_core(database, Core::open(database, deps)?, webhook_port, timing)
    }

    fn start_core(
        database: &Path,
        core: Core,
        webhook_port: u16,
        timing: Timing,
    ) -> Result<Self, CoreError> {
        let poll_tick = timing.poll_tick;
        let mut runtime = Self {
            core: Arc::new(core),
            workers: Vec::new(),
            control: None,
            http: None,
            remote_host: None,
            webhook_error: None,
        };
        runtime.control = Some(
            ControlServer::start(
                Arc::clone(&runtime.core),
                database.with_extension("control.sock"),
            )
            .map_err(|error| {
                CoreError::Invalid(format!("Could not start agent control: {error}"))
            })?,
        );
        match HttpServer::start(Arc::clone(&runtime.core), webhook_port) {
            Ok(server) => runtime.http = Some(server),
            Err(error) => runtime.webhook_error = Some(error),
        }
        runtime.remote_host = Some(
            RemoteHostManager::start(Arc::clone(&runtime.core), poll_tick).map_err(|error| {
                CoreError::Invalid(format!("Could not start remote access manager: {error}"))
            })?,
        );
        runtime.spawn("pull-request-sync", move |core| {
            loop {
                core.wait_for_sync_work(poll_tick);
                if core.is_stopping() {
                    return;
                }
                let report = core.sync_due();
                for error in &report.errors {
                    tracing::warn!(%error, "pull request sync");
                }
                if report.updated + report.discovered > 0 {
                    core.notify_change();
                }
            }
        })?;
        runtime.poll("workflow-session-activity", poll_tick, |core| {
            if let Err(error) = core.classify_workflow_turns() {
                tracing::warn!(%error, "Workflow session classification");
            }
        })?;
        runtime.poll("trigger-sources", poll_tick, |core| {
            let pass = core.poll_sources();
            if pass.changed() {
                tracing::info!(?pass, "trigger sources");
            }
        })?;
        runtime.poll("app-update-checks", poll_tick, |core| {
            if let Err(error) = core.poll_app_updates() {
                tracing::warn!(%error, "app update check");
            }
        })?;
        runtime.poll("headless-agent-reaper", poll_tick, |core| {
            let reaped = core.reap_idle_headless_processes();
            if reaped > 0 {
                tracing::info!(reaped, "reaped idle headless agent processes");
            }
        })?;
        runtime.spawn("automations", |core| {
            while !core.is_stopping() {
                let pass = core.run_workflows();
                if pass.changed() {
                    tracing::info!(?pass, "automation runner");
                }
                core.wait_for_workflow_work(WORK_TICK);
            }
        })?;
        runtime.spawn("stream-naming", |core| {
            while !core.is_stopping() {
                if core.name_pending_streams() > 0 {
                    core.notify_change();
                }
                core.wait_for_naming_work(WORK_TICK);
            }
        })?;
        Ok(runtime)
    }

    /// Starts in an explicit data directory, exclusively owning the database's
    /// parent directory as well as its file. Use when that directory also holds
    /// worktrees and chats, so another database cannot run against those folders.
    pub fn start_in_data_dir(
        database: &Path,
        deps: CoreDeps,
        webhook_port: u16,
    ) -> Result<Self, CoreError> {
        Self::start_in_data_dir_timed(database, deps, webhook_port, Timing::default())
    }

    /// [`Runtime::start_in_data_dir`], waiting as `timing` says.
    pub fn start_in_data_dir_timed(
        database: &Path,
        deps: CoreDeps,
        webhook_port: u16,
        timing: Timing,
    ) -> Result<Self, CoreError> {
        if let Some(parent) = database.parent() {
            crate::fs_security::ensure_private_dir(parent)?;
        }
        let owner = crate::db::claim_ownership(
            &database.with_file_name(".mergetray-engine"),
            timing.ownership_wait,
        )?;
        let mut core = Core::open(database, deps)?;
        core.directory_owner = Some(owner);
        Self::start_core(database, core, webhook_port, timing)
    }

    pub const fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// A nonfatal webhook startup error, for the host's error presentation.
    pub const fn webhook_error(&self) -> Option<&io::Error> {
        self.webhook_error.as_ref()
    }

    /// Current nonfatal host-side remote access listener error, if remote access
    /// is enabled and the listener could not bind (for example, Tailscale is
    /// unavailable).
    pub fn remote_host_error(&self) -> Option<String> {
        match self.core.remote_host_status() {
            RemoteHostStatus::Error { message } => Some(message),
            RemoteHostStatus::Disabled | RemoteHostStatus::Listening { .. } => None,
        }
    }

    fn spawn(&mut self, name: &str, run: impl FnOnce(&Core) + Send + 'static) -> io::Result<()> {
        let core = Arc::clone(&self.core);
        self.workers.push(
            thread::Builder::new()
                .name(name.to_owned())
                .spawn(move || run(&core))
                .map_err(|error| {
                    io::Error::new(error.kind(), format!("Could not start {name}: {error}"))
                })?,
        );
        Ok(())
    }

    fn poll(&mut self, name: &str, tick: Duration, pass: fn(&Core)) -> io::Result<()> {
        self.spawn(name, move |core| {
            loop {
                thread::park_timeout(tick);
                if core.is_stopping() {
                    return;
                }
                pass(core);
            }
        })
    }

    /// Refuses new actions, wakes idle workers, stops agents and terminals,
    /// closes local servers and waits for all background passes to finish.
    pub fn shutdown(&mut self) {
        self.core.shutdown();
        for worker in &self.workers {
            worker.thread().unpark();
        }
        drop(self.control.take());
        drop(self.http.take());
        drop(self.remote_host.take());
        for worker in self.workers.drain(..) {
            if worker.join().is_err() {
                tracing::error!("engine worker panicked");
            }
        }
        // A pass already executing at shutdown may have been starting an
        // agent or terminal. Clean up after those passes have finished too.
        self.core.shutdown();
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.shutdown();
    }
}
