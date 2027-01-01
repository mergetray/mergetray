//! The core service: owns the database and executes actions.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::thread;
use std::time::Duration;

use rusqlite::{Connection, Transaction};

use crate::actions::{Action, ActionOutcome, Actor, AttentionChange, SourceInput};
use crate::workflows::runner::RunnerSignal;
use crate::workflows::{SchedulerHealth, StopRequest};

use crate::codex::CodexServer;
use crate::db;
use crate::domain::{
    Attention, ClosureReason, LinkRole, LinkedSource, Repository, SnoozeScope, Stream,
    StreamClosure, StreamLink, StreamNote, StreamOrigin, TerminalEndReason,
};
use crate::error::CoreError;
use crate::events::{EditedField, Event, EventPayload};
use crate::ids::{
    ActionId, DeviceId, EnvironmentId, EventId, LinkId, RepositoryId, SessionId, StreamId,
};
use crate::pulls::store as pull_store;
use crate::queries::{BuildInfo, BuildKind};
use crate::sessions::agent_path::AgentPath;
use crate::sessions::runtime::SessionRuntime;
use crate::sessions::store as session_store;
use crate::signals::AgentSignals;
use crate::terminals::{TerminalExit, TerminalManager, TerminalMessage};
use crate::time::{Clock, SystemClock, Timestamp};
use crate::tools::env::ToolPaths;
use crate::tools::github::{GhCli, GitHub};

pub(crate) const MAX_TITLE_CHARS: usize = 200;
/// Long enough for any team's word for a kind of work.
const MAX_WORK_TYPE_CHARS: usize = 40;

const APP_QUIT_WHILE_WORKING: &str = "The app quit while the agent was working.";

/// How often running terminals' scrollback is saved.
const SCROLLBACK_FLUSH_INTERVAL: Duration = Duration::from_secs(2);

/// External facts already fetched by `Core`'s own internal sync paths, passed
/// through [`Core::dispatch_with_observation`] so the action records them
/// without a redundant second fetch. Never part of the public `Action` API.
pub(crate) enum CoreObservation {
    /// A snapshot with the observation ticket taken before it was fetched
    /// (see `pulls::order`), so a newer refresh saved meanwhile wins.
    PullRequest {
        snapshot: Box<crate::pulls::PullRequestSnapshot>,
        ticket: u64,
    },
    Issue(Box<crate::domain::IssueSnapshot>),
}

/// Called when state changes outside of `dispatch` (for example, a shell
/// exits on its own), so a transport can tell its views to refresh.
#[derive(Clone)]
pub struct ChangeNotifier(pub Arc<dyn Fn() + Send + Sync>);

impl fmt::Debug for ChangeNotifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChangeNotifier")
    }
}

/// External collaborators and settings, injected so tests can replace them.
#[derive(Debug, Clone)]
pub struct CoreDeps {
    pub tools: ToolPaths,
    pub github: Arc<dyn GitHub>,
    pub clock: Arc<dyn Clock>,
    /// Where stream worktrees are created: `<root>/<owner>-<repo>/<stream>`.
    pub worktrees_root: PathBuf,
    /// Persistent per-stream folders for sessions without a repository.
    pub chats_root: PathBuf,
    /// The shell terminals run, as a login shell.
    pub shell: PathBuf,
    /// How agent sessions reach their local MCP tools.
    pub signals: Option<AgentSignals>,
    /// What build of the app this is, for display.
    pub build: BuildInfo,
    pub on_change: Option<ChangeNotifier>,
    /// Opens a view in the app's window, for `mergetray://` links and
    /// `mergetray open`. `None` when there's no window.
    pub on_open: Option<crate::links::OpenHandler>,
    pub updater: Option<Arc<dyn crate::updates::AppUpdater>>,
    /// What setup terminals type to install each coding agent.
    pub setup_commands: crate::setup::AgentSetupCommands,
    /// Where Codex keeps its user config (`config.toml`), used to detect
    /// repositories Codex already trusts. `None` disables reading it.
    pub codex_home: Option<PathBuf>,
    /// Overrides the computer name used when creating a new database's device identity.
    /// `None` resolves the local computer's name from the OS.
    pub default_device_name: Option<String>,
    /// Application version advertised in remote handshakes.
    pub app_version: String,
    /// Where the OpenAI key for Dingus's voice is kept.
    pub secrets: Arc<dyn crate::voice::key::SecretStore>,
    /// The speech service behind Dingus's voice. `None` turns voice off.
    pub voice: Option<Arc<dyn crate::voice::provider::VoiceProvider>>,
}

impl CoreDeps {
    /// Real tools, `gh`-backed GitHub access, the system clock, and the user's shell.
    pub fn system(mut tools: ToolPaths, worktrees_root: PathBuf) -> Self {
        let shell = PathBuf::from(crate::tools::env::user_shell());
        tools.enable_git_discovery(shell.clone());
        let github = GhCli::discovering(tools.gh.clone(), tools.path_env.clone(), shell.clone());
        Self {
            tools,
            github: Arc::new(github),
            clock: Arc::new(SystemClock),
            chats_root: worktrees_root.with_file_name("chats"),
            worktrees_root,
            shell,
            signals: None,
            build: BuildInfo {
                kind: BuildKind::Dev,
                commit: None,
            },
            on_change: None,
            on_open: None,
            updater: None,
            setup_commands: crate::setup::AgentSetupCommands::default(),
            codex_home: crate::codex::default_codex_home(),
            default_device_name: None,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            secrets: Arc::new(crate::voice::key::CachedSecretStore::new(Arc::new(
                crate::voice::key::KeychainStore::openai(),
            ))),
            voice: None,
        }
    }
}

type SharedConnection = Arc<Mutex<Connection>>;

/// Broadcasts committed `events` inserts to waiting MCP long-poll callers.
#[derive(Debug, Default)]
pub(crate) struct EventSignal {
    version: Mutex<u64>,
    wake: Condvar,
}

impl EventSignal {
    pub(crate) fn version(&self) -> u64 {
        self.version.lock().map_or(0, |version| *version)
    }

    pub(crate) fn notify(&self) {
        if let Ok(mut version) = self.version.lock() {
            *version = version.wrapping_add(1);
            self.wake.notify_all();
        }
    }

    pub(crate) fn wait_for_change(&self, observed: u64, timeout: Duration) -> u64 {
        let Ok(version) = self.version.lock() else {
            return observed;
        };
        match self
            .wake
            .wait_timeout_while(version, timeout, |current| *current == observed)
        {
            Ok((guard, _timed_out)) => *guard,
            Err(_) => observed,
        }
    }
}

/// The application core. Cheap to share behind an `Arc`; internally serialized.
#[derive(Debug)]
pub struct Core {
    conn: SharedConnection,
    pub(crate) device_id: DeviceId,
    pub(crate) action_gate: RwLock<()>,
    pub(crate) updates: Mutex<crate::updates::UpdateStatus>,
    pub(crate) update_check: Mutex<Option<(Timestamp, crate::settings::UpdateChannel)>>,
    pub(crate) deps: CoreDeps,
    pub(crate) terminals: Arc<TerminalManager>,
    pub(crate) agent_path: AgentPath,
    pub(crate) codex: CodexServer,
    pub(crate) sessions: Arc<SessionRuntime>,
    /// Streams whose environment is being prepared, and repositories being removed.
    pub(crate) preparing: Mutex<crate::workspace::PreparingState>,
    /// Done streams whose worktree stayed because a session was still
    /// winding down in it, keyed to that session. The runner retries each
    /// once, after the stream's sessions have stopped.
    pub(crate) deferred_retirements: Mutex<HashMap<StreamId, SessionId>>,
    /// While automation closes a stream, the workflow step session it just
    /// stopped, which may still be winding its turn down. Closing leaves it
    /// running, like an agent closing its own stream.
    pub(crate) closing_past: Mutex<HashMap<StreamId, SessionId>>,
    /// Sessions closing interrupted, with the closing action, still to be
    /// ended once their turn settles. The runner ends each.
    pub(crate) ending_after_close: Mutex<HashMap<SessionId, ActionId>>,
    /// Which terminal serves each stream's preview.
    pub(crate) previews: crate::previews::Previews,
    /// Who watches which simulator, and the devices looked up this run.
    pub(crate) simulators: crate::simulator::Simulators,
    /// Environments a session is starting in right now (see `claim_environment`).
    pub(crate) starting: Mutex<HashSet<EnvironmentId>>,
    /// The signed-in GitHub user, once known.
    pub(crate) viewer: Mutex<Option<crate::pulls::Viewer>>,
    /// Pull request polling bookkeeping for this run.
    pub(crate) sync_schedule: Mutex<crate::pulls::SyncSchedule>,
    /// Serializes outbound review comment syncs, including inline and batch requests.
    pub(crate) review_comment_sync: Mutex<()>,
    /// One style write at a time for each stream; the next one waits its turn.
    pub(crate) style_writes: Mutex<HashMap<StreamId, Arc<Mutex<()>>>>,
    /// One sketch write at a time, across the canvas, save-back and retiring.
    pub(crate) sketch_writes: Mutex<()>,
    /// Each sketch's undo and redo for this run.
    pub(crate) sketch_steps: Mutex<crate::drafts::SketchSteps>,
    pub(crate) syncing_replies:
        Mutex<HashMap<crate::ids::ReviewReplyId, crate::ids::ReviewCommentId>>,
    /// Which pull request observation is newest, so overlapping refreshes
    /// never save an older one over a newer one.
    pub(crate) pull_observations: crate::pulls::ObservationOrder,
    /// Cached per-stream local git probe results for fast `stream_detail` refreshes.
    pub(crate) local_git: Mutex<HashMap<StreamId, crate::stream_code::CachedGitObservation>>,
    /// What this run last pushed to each stream's pull request, until GitHub
    /// reports it.
    pub(crate) pushed_heads: Mutex<HashMap<StreamId, crate::pulls::PushedHead>>,
    /// GitHub avatars fetched this run, for the pull request page.
    pub(crate) avatars: Mutex<crate::pulls::AvatarCache>,
    /// Images in pull request comments fetched this run.
    pub(crate) comment_images: Mutex<crate::pulls::CommentImageCache>,
    /// What Claude Code's model aliases last meant, for when it can't say.
    pub(crate) claude_models: crate::sessions::claude::KnownModels,
    /// Who is listening to Dingus right now.
    pub(crate) voices: crate::voice::Voices,
    stopping: AtomicBool,
    terminal_events: Sender<TerminalMessage>,
    terminal_persister: Mutex<Option<thread::JoinHandle<()>>>,
    database_path: Option<PathBuf>,
    /// Wakes the automation runner when an action gives it work.
    pub(crate) runner_signal: Arc<RunnerSignal>,
    /// Wakes pull request sync when a stream is focused or a session changes.
    pub(crate) sync_signal: Arc<RunnerSignal>,
    /// Wakes MCP event waiters whenever an event transaction commits or shutdown begins.
    pub(crate) event_signal: Arc<EventSignal>,
    /// What the automation runner's last pass found.
    pub(crate) runner_health: Mutex<SchedulerHealth>,
    /// Streams waiting for a generated title.
    pub(crate) naming: crate::naming::NamingQueue,
    /// Where the loopback HTTP endpoint accepts deliveries, while it runs.
    pub(crate) http_address: Mutex<Option<std::net::SocketAddr>>,
    /// Live status of this machine's host-side remote access WebSocket listener.
    pub(crate) remote_host_status: Mutex<crate::remote_access::RemoteHostStatus>,
    /// Broadcast and control hub for host-side remote WebSocket connections.
    pub(crate) remote_hub: Arc<crate::remote::hub::RemoteHostHub>,
    /// Held while this process owns the database file; the OS releases it
    /// if the process dies. `None` for an in-memory database.
    _owner: Option<std::fs::File>,
    /// An explicit data directory stays owned through outstanding requests too.
    /// Declared after `_owner` so fields drop the database lock first and the
    /// directory lock last: a restarting engine that wins the directory finds
    /// the database free.
    pub(crate) directory_owner: Option<std::fs::File>,
}

fn install_event_hooks(
    conn: &mut Connection,
    event_signal: &Arc<EventSignal>,
) -> Result<(), CoreError> {
    let event_inserted = Arc::new(AtomicBool::new(false));
    let inserted = Arc::clone(&event_inserted);
    conn.update_hook(Some(move |action, _db: &str, table: &str, _rowid: i64| {
        if action == rusqlite::hooks::Action::SQLITE_INSERT && table == "events" {
            inserted.store(true, Ordering::Release);
        }
    }))?;
    let inserted = Arc::clone(&event_inserted);
    let signal = Arc::clone(event_signal);
    conn.commit_hook(Some(move || {
        if inserted.swap(false, Ordering::AcqRel) {
            signal.notify();
        }
        false
    }))?;
    let inserted = Arc::clone(&event_inserted);
    conn.rollback_hook(Some(move || {
        inserted.store(false, Ordering::Release);
    }))?;
    Ok(())
}

fn compose_change_notifier(
    local_on_change: Option<ChangeNotifier>,
    hub: Arc<crate::remote::hub::RemoteHostHub>,
) -> ChangeNotifier {
    ChangeNotifier(Arc::new(move || {
        if let Some(notify) = &local_on_change {
            (notify.0)();
        }
        hub.notify_state_changed();
    }))
}

/// Ends what a previous run left going when it quit or crashed.
fn settle_previous_run(conn: &mut Connection, now: Timestamp) -> Result<(), CoreError> {
    let interrupted = db::fail_interrupted_actions(conn, now)?;
    if interrupted > 0 {
        tracing::warn!(
            interrupted,
            "marked actions from a previous run as interrupted"
        );
    }
    let orphaned_sessions =
        session_store::interrupt_active_sessions(conn, now, APP_QUIT_WHILE_WORKING)?;
    if orphaned_sessions > 0 {
        tracing::warn!(
            orphaned_sessions,
            "marked sessions from a previous run as interrupted"
        );
    }
    let held_messages = session_store::hold_interrupted_sends(conn)?;
    if held_messages > 0 {
        tracing::warn!(
            held_messages,
            "held queued messages a previous run was sending"
        );
    }
    crate::workflows::runs::recover(conn, now)?;
    crate::workflows::attached::recover(conn, now)?;
    let orphaned = db::end_orphaned_terminals(conn, now)?;
    if orphaned > 0 {
        tracing::warn!(orphaned, "marked terminals from a previous run as ended");
    }
    Ok(())
}

fn prepare_private_folders(deps: &CoreDeps, owned: bool) {
    let launch_dir = deps.chats_root.with_file_name("launch");
    let token_dir = deps.signals.as_ref().map(AgentSignals::token_dir);
    let mut folders = vec![
        deps.worktrees_root.clone(),
        deps.chats_root.clone(),
        deps.chats_root.with_file_name("context-images"),
        deps.chats_root.with_file_name("stream-files"),
        deps.chats_root.with_file_name("pi"),
        deps.chats_root.with_file_name("sandbox"),
        launch_dir.clone(),
    ];
    if let Some(dir) = &token_dir {
        folders.push(dir.clone());
    }
    for folder in folders {
        if let Err(error) = crate::fs_security::tighten_existing_dir(&folder) {
            tracing::warn!(path = %folder.display(), %error, "could not tighten MergeTray folder permissions");
        }
    }
    if owned {
        crate::signals::remove_stale_files(&launch_dir);
        if let Some(dir) = &token_dir {
            crate::signals::remove_stale_files(dir);
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Core {
    pub(crate) fn launch_dir(&self) -> PathBuf {
        self.deps.chats_root.with_file_name("launch")
    }

    pub(crate) fn launch_file(&self, contents: &[u8]) -> std::io::Result<tempfile::TempPath> {
        crate::signals::private_file_in(&self.launch_dir(), contents)
    }

    /// Opens (creating and migrating if needed) the database at `path`.
    pub fn open(path: &Path, deps: CoreDeps) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            crate::fs_security::ensure_private_dir(parent)?;
        }
        // One process owns a database: recovery below assumes that nothing
        // else is running its sessions and automations.
        let owner = db::claim_ownership(path, db::OWNERSHIP_WAIT)?;
        let now = deps.clock.now();
        let conn = db::open_for_core(Some(path), deps.default_device_name.as_deref(), now)?;
        Self::from_connection(conn, deps, Some(path.to_path_buf()), Some(owner))
    }

    /// Opens the database inside an explicit data directory, claiming exclusive
    /// ownership of both the directory (`.mergetray-engine`) and the database
    /// file, matching [`crate::runtime::Runtime::start_in_data_dir`].
    pub fn open_in_data_dir(path: &Path, deps: CoreDeps) -> Result<Self, CoreError> {
        Self::open_in_data_dir_timed(path, deps, db::OWNERSHIP_WAIT)
    }

    pub(crate) fn open_in_data_dir_timed(
        path: &Path,
        deps: CoreDeps,
        ownership_wait: Duration,
    ) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent() {
            crate::fs_security::ensure_private_dir(parent)?;
        }
        let owner = db::claim_ownership(&path.with_file_name(".mergetray-engine"), ownership_wait)?;
        let mut core = Self::open(path, deps)?;
        core.directory_owner = Some(owner);
        Ok(core)
    }

    /// Opens a private in-memory database. Intended for tests and previews.
    pub fn open_in_memory(deps: CoreDeps) -> Result<Self, CoreError> {
        let now = deps.clock.now();
        let conn = db::open_for_core(None, deps.default_device_name.as_deref(), now)?;
        Self::from_connection(conn, deps, None, None)
    }

    fn from_connection(
        mut conn: Connection,
        mut deps: CoreDeps,
        database_path: Option<PathBuf>,
        owner: Option<std::fs::File>,
    ) -> Result<Self, CoreError> {
        deps.tools.enable_git_discovery(deps.shell.clone());
        let now = deps.clock.now();
        let device_id = crate::device::require_identity(&conn)?.id;
        settle_previous_run(&mut conn, now)?;

        prepare_private_folders(&deps, owner.is_some());
        let agent_path = AgentPath::new(&deps.worktrees_root, &deps.tools.path_env)?;
        crate::worktrees::empty_trash_on_start(&deps.worktrees_root);
        let event_signal = Arc::new(EventSignal::default());
        install_event_hooks(&mut conn, &event_signal)?;
        let conn = Arc::new(Mutex::new(conn));
        let runner_signal = Arc::new(RunnerSignal::default());
        let sync_signal = Arc::new(RunnerSignal::default());
        let remote_hub = Arc::new(crate::remote::hub::RemoteHostHub::default());
        let change_notifier = Some(compose_change_notifier(
            deps.on_change.clone(),
            Arc::clone(&remote_hub),
        ));
        let sessions = Arc::new(SessionRuntime::new(
            Arc::clone(&conn),
            Arc::clone(&deps.clock),
            change_notifier.clone(),
            Arc::clone(&runner_signal),
            Arc::clone(&sync_signal),
            deps.tools.clone(),
        ));
        let (exits_tx, exits_rx) = mpsc::channel();
        let terminals = Arc::new(TerminalManager::new(exits_tx.clone()));
        let stopping = AtomicBool::new(false);
        let persister = Persister {
            conn: Arc::clone(&conn),
            terminals: Arc::clone(&terminals),
            clock: Arc::clone(&deps.clock),
            on_change: change_notifier,
        };
        let persister_thread = thread::Builder::new()
            .name("terminal-persister".to_owned())
            .spawn(move || persister.run(&exits_rx))?;
        let handler_runtime = Arc::clone(&sessions);
        let codex = CodexServer::new(
            deps.tools.codex.clone(),
            agent_path.value.clone(),
            Arc::new(move |rpc, incoming| handler_runtime.handle(rpc, incoming)),
        );

        Ok(Self {
            device_id,
            action_gate: RwLock::new(()),
            updates: Mutex::new(crate::updates::UpdateStatus::default()),
            update_check: Mutex::new(None),
            conn,
            deps,
            terminals,
            agent_path,
            codex,
            sessions,
            preparing: Mutex::new(crate::workspace::PreparingState::default()),
            deferred_retirements: Mutex::new(HashMap::new()),
            closing_past: Mutex::new(HashMap::new()),
            ending_after_close: Mutex::new(HashMap::new()),
            previews: crate::previews::Previews::default(),
            simulators: crate::simulator::Simulators::default(),
            starting: Mutex::new(HashSet::new()),
            viewer: Mutex::new(None),
            sync_schedule: Mutex::new(crate::pulls::SyncSchedule::default()),
            review_comment_sync: Mutex::new(()),
            style_writes: Mutex::default(),
            sketch_writes: Mutex::default(),
            sketch_steps: Mutex::default(),
            syncing_replies: Mutex::default(),
            pull_observations: crate::pulls::ObservationOrder::default(),
            local_git: Mutex::new(HashMap::new()),
            pushed_heads: Mutex::default(),
            avatars: Mutex::new(crate::pulls::AvatarCache::default()),
            comment_images: Mutex::new(crate::pulls::CommentImageCache::default()),
            claude_models: crate::sessions::claude::KnownModels::default(),
            voices: crate::voice::Voices::default(),
            runner_signal,
            sync_signal,
            event_signal,
            runner_health: Mutex::new(SchedulerHealth::default()),
            naming: crate::naming::NamingQueue::default(),
            http_address: Mutex::new(None),
            remote_host_status: Mutex::new(crate::remote_access::RemoteHostStatus::Disabled),
            remote_hub,
            _owner: owner,
            directory_owner: None,
            stopping,
            terminal_events: exits_tx,
            terminal_persister: Mutex::new(Some(persister_thread)),
            database_path,
        })
    }

    /// Ends running terminals and saves their scrollback. Call when the app quits;
    /// shells and processes belong to the app and do not outlive it.
    pub fn shutdown(&self) {
        self.voices.stop_all();
        self.stop_processes();
        let _sent = self.terminal_events.send(TerminalMessage::Shutdown);
        if let Ok(mut thread) = self.terminal_persister.lock()
            && let Some(thread) = thread.take()
            && thread.join().is_err()
        {
            tracing::error!("terminal persister panicked");
        }
    }

    fn stop_processes(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.simulators.stop_all();
        self.sessions.workflow_observations.cancel();
        self.deps.github.cancel_pending();
        if let Some(updater) = &self.deps.updater {
            updater.cancel_pending();
        }
        self.runner_signal.notify();
        self.sync_signal.notify();
        self.event_signal.notify();
        self.naming.notify();
        self.remote_hub.disconnect_all(
            crate::remote::DisconnectCode::HostShuttingDown,
            "The host is shutting down.",
        );
        self.remote_hub.notify_config_changed();
        self.remote_hub.notify_remote_hosts_changed();
        // Agent processes belong to the app too. Record why sessions stopped
        // before the process goes, so the closing connection isn't a "failure".
        self.sessions.quitting.store(true, Ordering::SeqCst);
        let interrupted = self.lock().and_then(|conn| {
            session_store::interrupt_active_sessions(&conn, self.now(), APP_QUIT_WHILE_WORKING)
        });
        if let Err(error) = interrupted {
            tracing::error!(%error, "could not record interrupted sessions while quitting");
        }
        self.codex.shutdown();
        self.sessions.stop_headless();
        let ended = match self.terminals.end_all() {
            Ok(ended) => ended,
            Err(error) => {
                tracing::error!(%error, "could not stop terminals");
                return;
            }
        };
        let now = self.now();
        let saved = self.lock().and_then(|conn| {
            for (id, scrollback) in &ended {
                let _recorded = db::end_terminal(
                    &conn,
                    *id,
                    &db::TerminalEnd {
                        at: now,
                        code: None,
                        reason: TerminalEndReason::AppQuit,
                        scrollback,
                    },
                )?;
            }
            Ok(())
        });
        if let Err(error) = saved {
            tracing::error!(%error, "could not save terminal scrollback while quitting");
        }
    }

    pub(crate) fn notify_change(&self) {
        if let Some(notify) = &self.deps.on_change {
            (notify.0)();
        }
        self.remote_hub.notify_state_changed();
    }

    pub(crate) fn notify_local_change(&self) {
        if let Some(notify) = &self.deps.on_change {
            (notify.0)();
        }
    }

    /// Application version advertised in remote handshakes.
    pub fn app_version(&self) -> &str {
        &self.deps.app_version
    }

    pub(crate) fn notify_events(&self) {
        self.event_signal.notify();
    }

    /// Whether `shutdown` has started; background loops should stop.
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    pub fn database_path(&self) -> Option<&Path> {
        self.database_path.as_deref()
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>, CoreError> {
        self.conn
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)
    }

    pub(crate) fn now(&self) -> Timestamp {
        self.deps.clock.now()
    }

    /// Executes an action on behalf of `actor` and records it in the action log.
    ///
    /// The log entry is written before execution starts. `commit` records success
    /// with its database writes. On failure the error is recorded; external
    /// effects and earlier committed steps may remain.
    pub fn dispatch(&self, actor: Actor, action: Action) -> Result<ActionOutcome, CoreError> {
        self.dispatch_internal(ActionId::generate(), actor, None, action, None)
    }

    /// Executes an action on behalf of `actor`, recording `actor_device_id` on
    /// the action log entry when invoked from another device.
    pub fn dispatch_with_device(
        &self,
        actor: Actor,
        actor_device_id: Option<DeviceId>,
        action: Action,
    ) -> Result<ActionOutcome, CoreError> {
        self.dispatch_internal(ActionId::generate(), actor, actor_device_id, action, None)
    }

    pub(crate) fn dispatch_with_observation(
        &self,
        actor: Actor,
        action: Action,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        self.dispatch_internal(ActionId::generate(), actor, None, action, observation)
    }

    fn notify_remote_access_outcome(&self, outcome: &ActionOutcome) {
        if let ActionOutcome::RemoteAccessConfigSaved { config } = outcome {
            if !config.enabled {
                self.remote_hub.disconnect_all(
                    crate::remote::DisconnectCode::HostDisabled,
                    "Remote access was turned off on this machine.",
                );
            }
            self.remote_hub.notify_config_changed();
        } else if matches!(
            outcome,
            ActionOutcome::RemoteHostSaved { .. } | ActionOutcome::RemoteHostRemoved { .. }
        ) {
            self.remote_hub.notify_remote_hosts_changed();
        }
    }

    fn dispatch_internal(
        &self,
        id: ActionId,
        actor: Actor,
        actor_device_id: Option<DeviceId>,
        action: Action,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        // Keep the lease through the entire action, including post-commit
        // cleanup. Replacement never waits behind work or cuts it off.
        let replacing = matches!(action, Action::UpdateAndRestart { .. });
        // Sync's own refreshes, and reading a pull request that's already
        // there, leave nothing on GitHub to settle. The desktop app's
        // `READS_PULL_REQUEST` (`api/queries.ts`) matches this.
        let follows_up = actor != Actor::Sync
            && !matches!(
                action,
                Action::AttachPullRequest { .. }
                    | Action::LinkPullRequest { .. }
                    | Action::TrackPullRequest { .. }
                    | Action::RefreshPullRequest { .. }
            );
        let read_lease = (!replacing).then(|| self.action_gate.try_read());
        let write_lease = replacing.then(|| self.action_gate.try_write());
        let admitted = read_lease.as_ref().is_none_or(Result::is_ok)
            && write_lease.as_ref().is_none_or(Result::is_ok);
        let arguments_json = action.logged_arguments()?;
        let policy = action.policy();
        db::log_action_started(
            &*self.lock()?,
            &db::ActionStart {
                id,
                actor,
                actor_device_id,
                kind: action.kind(),
                arguments_json: &arguments_json,
                stream_id: policy.stream_id,
                started_at: self.now(),
            },
        )?;
        tracing::info!(%id, actor = %actor.kind(), kind = action.kind(), "action started");

        // Marking a stream done also retires its worktree, when that loses
        // nothing, and archives the Issue parent it finished.
        let done = if let Action::SetAttention {
            stream_id,
            change: AttentionChange::Done | AttentionChange::Cancelled,
        } = &action
        {
            Some(*stream_id)
        } else {
            None
        };
        // Only a real close finishes an Issue: re-closing a done stream, or
        // changing only its reason, leaves an Issue reopened by hand alone.
        let was_open = done.is_some_and(|stream_id| {
            self.lock()
                .ok()
                .and_then(|conn| db::load_stream(&conn, stream_id).ok().flatten())
                .is_some_and(|stream| stream.attention != Attention::Done)
        });
        let person_message = actor == Actor::Human && action.is_session_message();
        let result = if !admitted {
            Err(CoreError::invalid(
                "An update or another action is in progress. Try again when it finishes.",
            ))
        } else if self.is_stopping() {
            Err(CoreError::invalid("The app is stopping."))
        } else {
            self.allows(actor, &action, policy)
                .and_then(|()| self.execute(id, actor, action, None, observation))
        };
        if let Err(error) = &result {
            tracing::warn!(%id, %error, "action failed");
            let message = error.to_string();
            let logged = self
                .lock()
                .and_then(|conn| db::log_action_failed(&conn, id, &message, self.now()));
            if let Err(log_error) = logged {
                tracing::error!(%id, %log_error, "could not record action failure");
            }
        }
        if let (Ok(_), Some(stream_id)) = (&result, done) {
            self.after_close(actor, actor_device_id, stream_id, was_open);
        }
        if matches!(actor, Actor::Agent { .. })
            && matches!(
                &result,
                Ok(ActionOutcome::SharedNodeSaved { .. }
                    | ActionOutcome::SharedNodeArchived { .. })
            )
        {
            self.notify_change();
        }
        self.remote_hub.notify_state_changed();
        if actor_device_id.is_some() {
            self.notify_local_change();
        }
        if let Ok(outcome) = &result {
            if person_message && let Err(error) = self.allow_wakeups(outcome) {
                tracing::warn!(%id, %error, "couldn't reset a session's wakeups");
            }
            self.notify_remote_access_outcome(outcome);
            if follows_up
                && let ActionOutcome::PullRequestRecorded { pull_request, .. }
                | ActionOutcome::PullRequestUpdated { pull_request, .. } = outcome
            {
                self.follow_up_pull_request(pull_request);
            }
        }
        if result.is_ok() && policy.wakes_runner {
            self.runner_signal.notify();
        }
        result
    }

    /// Follows a successful close of `stream_id`: retires its worktree when
    /// that loses nothing and, when it really moved to Done, archives the
    /// Issue parent it finished.
    fn after_close(
        &self,
        actor: Actor,
        actor_device_id: Option<DeviceId>,
        stream_id: StreamId,
        was_open: bool,
    ) {
        let (retire_actor, retire_device_id) = if matches!(actor, Actor::Agent { .. }) {
            (Actor::Automation, None)
        } else {
            (actor, actor_device_id)
        };
        if let Some(detail) = self.retire_when_done(retire_actor, retire_device_id, stream_id) {
            // A session closing stopped, or the agent that closed its own
            // stream, may still be winding down in the worktree.
            match self.stopping_session(stream_id) {
                Ok(Some(session)) => self.defer_retirement(stream_id, session.id),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(%stream_id, %error, "could not check the stream's sessions");
                }
            }
            tracing::info!(%stream_id, %detail, "done stream worktree retained");
        }
        if was_open {
            self.close_finished_issue(stream_id);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one exhaustive action router avoids duplicate partial routers and impossible fallback errors"
    )]
    pub(crate) fn execute(
        &self,
        id: ActionId,
        actor: Actor,
        action: Action,
        approval_tx: Option<&Transaction<'_>>,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        // Approved configuration changes write and log success with their approval.
        let write_configuration = |write: &dyn Fn(
            &Transaction<'_>,
        ) -> Result<ActionOutcome, CoreError>| {
            match approval_tx {
                Some(tx) => write(tx),
                None => self.commit(id, write),
            }
        };
        match action {
            Action::CheckForUpdates => self.run_update_action(id, None),
            Action::UpdateAndRestart { version } => self.run_update_action(id, Some(&version)),
            Action::SetSettings { settings } => self.set_settings(id, &settings),
            Action::SetAgentPreference { preference } => self.set_agent_preference(id, preference),
            Action::RenameDevice { name } => self.rename_device(id, &name),
            Action::SetOpenAiKey { key } => self.set_openai_key(id, &key),
            Action::ClearOpenAiKey => self.clear_openai_key(id),
            Action::SetDingusPersona { text } => self.set_dingus_persona(id, &text),
            Action::ResetDingusPersona => self.reset_dingus_persona(id),
            Action::SaveDingusSkin {
                skin_id,
                name,
                description,
                source,
                picture,
            } => self.save_dingus_skin(id, skin_id, &name, &description, &source, &picture),
            Action::RenameDingusSkin { skin_id, name } => {
                self.rename_dingus_skin(id, skin_id, &name)
            }
            Action::DescribeDingusSkin {
                skin_id,
                description,
            } => self.describe_dingus_skin(id, skin_id, &description),
            Action::DeleteDingusSkin { skin_id } => self.delete_dingus_skin(id, skin_id),
            Action::UseDingusSkin { skin_id } => self.use_dingus_skin(id, skin_id),
            Action::ImportDingusSkin { contents } => self.import_dingus_skin(id, &contents),
            Action::SetRemoteAccessConfig { enabled, port } => {
                self.set_remote_access_config(id, enabled, port)
            }
            Action::CreatePairingCode => self.create_pairing_code(id),
            Action::CancelPairingCode => self.cancel_pairing_code(id),
            Action::RevokePairedDevice { device_id } => self.revoke_paired_device(id, device_id),
            Action::SaveRemoteHost {
                device_id,
                name,
                address,
                tailscale_node_id,
                token,
            } => self.save_remote_host(
                id,
                device_id,
                &name,
                address.as_deref(),
                tailscale_node_id.as_deref(),
                token.as_deref(),
            ),
            Action::RemoveRemoteHost { device_id } => self.remove_remote_host(id, device_id),
            Action::SaveTaskDefinition {
                id: definition_id,
                expected_revision,
                name,
                template,
                parameters,
                result_schema,
                execution_policy,
            } => self.save_task_definition(
                id,
                (definition_id, expected_revision),
                &name,
                template,
                parameters,
                (result_schema, execution_policy),
            ),
            Action::SetTaskMapping {
                rule,
                definition_id,
            } => self.set_task_mapping(id, rule, definition_id),
            Action::RegisterRepository { path } => self.register_repository(id, &path),
            Action::RemoveRepository {
                repository_id,
                remove_archived_streams,
            } => self.remove_repository(id, repository_id, remove_archived_streams),
            Action::SetRepositoryCommands {
                repository_id,
                launch_command,
                checks_command,
            } => {
                self.set_repository_commands(id, repository_id, [&launch_command, &checks_command])
            }
            Action::SetRepositoryServers {
                repository_id,
                servers,
            } => self.set_repository_servers(id, repository_id, &servers),
            Action::RediscoverPreviewServers {
                repository_id,
                provider,
            } => self.rediscover_preview_servers(id, actor, repository_id, provider),
            Action::SetRepositoryAgentConfigTrust {
                repository_id,
                trusted,
            } => self.set_repository_agent_config_trust(id, repository_id, trusted),
            Action::SetRepositoryPostAgentReviewsToGithub {
                repository_id,
                enabled,
            } => self.set_repository_post_agent_reviews_to_github(id, repository_id, enabled),
            Action::SetRepositoryExcludedFiles {
                repository_id,
                patterns,
            } => self.set_repository_excluded_files(id, repository_id, patterns),
            Action::CreateStream {
                title,
                intent,
                repository_id,
                parent_id,
                source,
                local_checkout,
                kind,
            } => {
                if let Actor::Agent { session_id } = actor {
                    self.count_child_creation(session_id)?;
                }
                self.create_stream(
                    id,
                    actor,
                    (&title, &intent),
                    (repository_id, parent_id),
                    (source, kind),
                    local_checkout,
                )
            }
            Action::EnsureOracleStream => self.ensure_oracle_stream(id, actor),
            Action::EditStream {
                stream_id,
                title,
                intent,
            } => self.edit_stream(id, actor, stream_id, title.as_deref(), intent.as_deref()),
            Action::AddContextImage { stream_id, path } => {
                self.add_context_image(id, actor, stream_id, &path)
            }
            Action::UploadContextImage {
                stream_id,
                file_name,
                data_base64,
            } => self.upload_context_image(id, stream_id, &file_name, &data_base64),
            Action::UploadStreamFile {
                stream_id,
                file_name,
                data_base64,
            } => self.upload_stream_file(id, stream_id, &file_name, &data_base64),
            Action::NameStream {
                stream_id,
                title,
                replacing,
            } => self.name_stream(id, stream_id, &title, &replacing),
            Action::MoveStream {
                stream_id,
                repository_id,
            } => self.move_stream(id, stream_id, repository_id),
            Action::SetParent {
                stream_ids,
                parent_id,
            } => self.set_parent(id, &stream_ids, parent_id),
            Action::SetStreamWorkflow {
                stream_id,
                template,
                stage,
                expected_stage,
                expected_head,
            } => self.set_stream_workflow(
                id,
                stream_id,
                template,
                stage,
                expected_stage,
                expected_head.as_deref(),
            ),
            Action::SetInvolvement {
                stream_id,
                involvement,
            } => self.commit(id, |tx| {
                let stream = db::require_stream(tx, stream_id)?;
                let _rows = tx.execute(
                    "UPDATE streams SET involvement_override = ?2, updated_at = ?3 WHERE id = ?1",
                    rusqlite::params![stream_id, involvement, self.now()],
                )?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::InvolvementChanged { involvement },
                    ),
                )?;
                Ok(ActionOutcome::InvolvementSet {
                    stream: db::require_stream(tx, stream_id)?,
                    involvement,
                })
            }),
            Action::SetAttention { stream_id, change } => {
                self.set_attention(id, actor, stream_id, change)
            }
            Action::SetNote { stream_id, text } => self.set_note(id, stream_id, &text),
            Action::SetWorkType {
                stream_id,
                work_type,
            } => self.set_work_type(id, stream_id, &work_type),
            Action::SetStreamKind { stream_id, kind } => self.set_stream_kind(id, stream_id, kind),
            Action::SetStreamPinned { stream_id, pinned } => {
                self.set_stream_pinned(id, stream_id, pinned)
            }
            Action::CommitChanges {
                stream_id,
                paths,
                title,
                body,
                staged,
            } => {
                if staged {
                    self.commit_staged(id, stream_id, &paths, &title, &body)
                } else {
                    self.commit_changes(id, stream_id, &paths, &title, &body)
                }
            }
            Action::MergeIntoBase { stream_id } => self.merge_into_base(id, stream_id),
            Action::CommitAndMergeIntoBase {
                stream_id,
                paths,
                title,
                body,
            } => self.commit_and_merge_into_base(
                id,
                stream_id,
                &crate::local_merge::LocalCommit { paths, title, body },
            ),
            Action::ClearReviewComments { stream_id } => self.clear_review_comments(id, stream_id),
            Action::SyncReviewCommentsToGithub {
                stream_id,
                comment_ids,
            } => self.sync_review_comments_to_github(id, stream_id, &comment_ids),
            Action::AddReviewComment {
                stream_id,
                path,
                side,
                line,
                line_text,
                body,
            } => self.add_review_comment(
                id,
                actor,
                stream_id,
                (&path, side, line, &line_text),
                &body,
                None,
            ),
            Action::AddReviewFinding {
                stream_id,
                path,
                side,
                line,
                line_text,
                body,
                severity,
            } => self.add_review_comment(
                id,
                actor,
                stream_id,
                (&path, side, line, &line_text),
                &body,
                Some((crate::policy::agent_session(actor)?, severity)),
            ),
            Action::ReplyToReviewComment { comment_id, body } => {
                self.reply_to_review_comment(id, actor, comment_id, &body)
            }
            Action::EditReviewComment {
                comment_id,
                reply_id,
                body,
            } => self.edit_review_comment(id, actor, comment_id, reply_id, &body),
            Action::DeleteReviewComment {
                comment_id,
                reply_id,
            } => self.delete_review_comment(id, actor, comment_id, reply_id),
            Action::UpdateReviewComment {
                comment_id,
                status,
                reply,
            } => self.update_review_comment(
                id,
                crate::policy::agent_session(actor)?,
                comment_id,
                status,
                reply.as_deref(),
            ),
            Action::SetReviewCommentStatus { comment_id, status } => {
                self.set_review_comment_status(id, actor, comment_id, status)
            }
            Action::ReportReviewCoverage {
                session_id,
                paths,
                complete,
            } => self.report_review_coverage(id, session_id, &paths, complete),
            Action::EditPageStyles {
                stream_id,
                rule,
                changes,
                written,
            } => self.edit_page_styles(id, stream_id, &rule, &changes, written.as_ref()),
            Action::StageFiles { stream_id, paths } => {
                self.stage_files(id, stream_id, &paths, true)
            }
            Action::UnstageFiles { stream_id, paths } => {
                self.stage_files(id, stream_id, &paths, false)
            }
            Action::EditContext {
                stream_id,
                base_revision,
                markdown,
                reason,
            } => self.edit_context(id, actor, stream_id, base_revision, &markdown, &reason),
            Action::AgentEditContext {
                stream_id,
                doc,
                section,
                edit,
                reason,
                base_revision,
            } => self.agent_edit_context(
                id,
                crate::policy::agent_session(actor)?,
                (stream_id, base_revision),
                (doc.as_deref(), section.as_deref()),
                &edit,
                &reason,
            ),
            Action::AcceptContextEdits {
                stream_id,
                proposal_ids,
            } => self.decide_context_edits(id, stream_id, &proposal_ids, true),
            Action::UndoContextEdits {
                stream_id,
                proposal_ids,
            } => self.decide_context_edits(id, stream_id, &proposal_ids, false),
            Action::RestoreContextVersion {
                stream_id,
                revision,
                base_revision,
            } => self.restore_context_version(id, actor, stream_id, revision, base_revision),
            Action::AddContextComment {
                stream_id,
                reply_to,
                section,
                quote,
                body,
            } => self.add_context_comment(
                id,
                actor,
                stream_id,
                reply_to,
                (section.as_deref(), quote.as_deref()),
                &body,
            ),
            Action::EditContextComment {
                stream_id,
                comment_id,
                base,
                body,
            } => {
                self.edit_context_comment(id, actor, stream_id, comment_id, base.as_deref(), &body)
            }
            Action::CheckContextCommentTasks {
                stream_id,
                comment_id,
                base,
                body,
            } => self.check_context_comment_tasks(id, stream_id, comment_id, &base, &body),
            Action::DeleteContextComment {
                stream_id,
                comment_id,
            } => self.delete_context_comment(id, stream_id, comment_id),
            Action::ReactToContextComment {
                stream_id,
                comment_id,
                emoji,
                add,
            } => self.react_to_context_comment(id, actor, stream_id, comment_id, &emoji, add),
            Action::ResolveContextThread {
                stream_id,
                thread_id,
                resolved,
            } => self.resolve_context_thread(id, actor, stream_id, thread_id, resolved),
            Action::DiscardStream { stream_id } => self.discard_stream(id, stream_id),
            Action::LinkSource { stream_id, source } => {
                self.link_source(id, actor, stream_id, source)
            }
            Action::UnlinkSource { stream_id, link_id } => {
                self.unlink_source(id, stream_id, link_id)
            }
            Action::RefreshSource { stream_id, link_id } => {
                self.refresh_source_with(id, stream_id, link_id, observation)
            }
            Action::SetCommentState {
                stream_id,
                link_id,
                comment_id,
                change,
            } => self.set_comment_state(id, stream_id, link_id, &comment_id, change),
            Action::SetPullRequestCommentState {
                stream_id,
                number,
                comment_id,
                dismissed,
            } => self.set_pull_request_comment_state(id, stream_id, number, &comment_id, dismissed),
            Action::EnsureEnvironment { stream_id } => {
                self.ensure_environment_action(id, stream_id)
            }
            Action::PullLatest { stream_id } => self.pull_latest(id, stream_id),
            Action::UseLocalCheckout { stream_id } => self.use_local_checkout(id, stream_id),
            Action::RetireEnvironment { stream_id, force } => {
                self.retire_environment(id, actor, stream_id, None, force)
            }
            Action::ReleaseEnvironment {
                stream_id,
                environment_id,
            } => self.retire_environment(id, actor, stream_id, Some(environment_id), false),
            Action::RecreateEnvironment { stream_id } => self.recreate_environment(id, stream_id),
            Action::OpenTerminal {
                stream_id,
                rows,
                cols,
            } => self.open_terminal(id, stream_id, rows, cols),
            Action::RunRepositoryCommand {
                stream_id,
                command,
                rows,
                cols,
            } => self.run_repository_command(id, stream_id, command, rows, cols),
            Action::CloseTerminal { terminal_id } => self.close_terminal(id, terminal_id),
            Action::StartPreview {
                stream_id,
                server_id,
                rows,
                cols,
            } => self.start_preview(id, stream_id, server_id, (rows, cols)),
            Action::StopPreview {
                stream_id,
                server_id,
                teardown_command,
            } => self.stop_preview(id, stream_id, server_id, teardown_command.as_deref()),
            Action::SimulatorInput {
                stream_id,
                server_id,
                input,
            } => self.simulator_input(id, stream_id, server_id, &input),
            Action::SetUpPreview {
                stream_id,
                provider,
            } => self.set_up_preview(id, stream_id, provider),
            Action::RestartPreview {
                stream_id,
                server_id,
            } => self.restart_preview(id, stream_id, server_id),
            Action::DetectDesignSystem {
                stream_id,
                provider,
                packages,
            } => self.detect_design_system(id, stream_id, provider, &packages),
            Action::CreateDesignSystem {
                stream_id,
                provider,
            } => self.create_design_system(id, stream_id, provider),
            Action::CreateSketch { stream_id, name } => self.create_sketch(id, stream_id, &name),
            Action::RenameSketch {
                stream_id,
                sketch_id,
                name,
            } => self.rename_sketch(id, stream_id, sketch_id, &name),
            Action::ReorderSketches {
                stream_id,
                sketch_ids,
            } => self.reorder_sketches(id, stream_id, &sketch_ids),
            Action::DeleteSketch {
                stream_id,
                sketch_id,
            } => self.delete_sketch(id, stream_id, sketch_id),
            Action::OpenSketch {
                stream_id,
                sketch_id,
            } => self.open_sketch(id, stream_id, sketch_id),
            Action::EditDraft {
                stream_id,
                sketch_id,
                ops,
            } => self.edit_draft(id, stream_id, sketch_id, &ops),
            Action::UndoDraft {
                stream_id,
                sketch_id,
                redo,
            } => self.undo_draft(id, stream_id, sketch_id, redo),
            Action::StampDraftIds {
                stream_id,
                sketch_id,
            } => self.stamp_draft_ids(id, stream_id, sketch_id),
            Action::ConvertDraft {
                stream_id,
                sketch_id,
                node,
                name,
                folder,
                props,
            } => self.convert_draft(id, stream_id, sketch_id, &node, &name, &folder, &props),
            Action::AddDesignTokens {
                stream_id,
                provider,
                tokens,
            } => self.add_design_tokens(id, stream_id, provider, &tokens),
            Action::SavePreviewSetup { stream_id, setup } => match approval_tx {
                Some(tx) => self.save_preview_setup_in_tx(tx, id, stream_id, &setup),
                None => self.save_preview_setup(id, stream_id, &setup),
            },
            Action::OpenSetupTerminal { target, rows, cols } => {
                self.open_setup_terminal(id, target, rows, cols)
            }
            Action::CloseSetupTerminal { terminal_id } => {
                self.close_setup_terminal(id, terminal_id)
            }
            Action::StartSession {
                approval_level,
                execution_policy,
                provider,
                stream_id,
                prompt,
                files,
                model,
                effort,
                spoken,
            } => {
                if matches!(actor, Actor::Agent { .. }) {
                    self.validate_agent_model(provider, model.as_deref())?;
                }
                if spoken {
                    self.require_spoken_to_dingus(actor, stream_id)?;
                }
                let sent = if spoken {
                    crate::voice::note::wrap(&prompt)
                } else {
                    prompt.clone()
                };
                let approval_level =
                    self.resolve_agent_approval_level(actor, provider, approval_level)?;
                let outcome = self.start_session(
                    id,
                    &crate::sessions::SessionLaunch {
                        provider,
                        stream_id,
                        prompt: &sent,
                        files: &files,
                        model: model.as_deref(),
                        effort: effort.as_deref(),
                        task: None,
                        approval_level,
                        execution_policy,
                        preview_setup: false,
                        workflow_memory: false,
                        purpose: crate::sessions::LaunchPurpose::Chat,
                        spoken,
                    },
                )?;
                self.queue_typed_session_name(actor, &prompt, &outcome);
                Ok(outcome)
            }
            Action::NameSession {
                session_id,
                title,
                replacing,
            } => self.name_session(id, session_id, &title, &replacing),
            Action::SuggestSessionFollowUp {
                session_id,
                turn_id,
            } => self.suggest_session_follow_up(id, session_id, &turn_id),
            Action::SendFollowUp {
                approval_level,
                session_id,
                text,
                files,
                model,
                effort,
                spoken,
            } => {
                if matches!(actor, Actor::Agent { .. }) && model.is_some() {
                    let provider =
                        crate::sessions::store::require_session(&*self.lock()?, session_id)?
                            .provider;
                    self.validate_agent_model(provider, model.as_deref())?;
                }
                let options = crate::sessions::TurnOptions {
                    model: model.as_deref(),
                    effort: effort.as_deref(),
                    purpose: crate::sessions::TurnPurpose::Message,
                    approval_level,
                    spoken,
                };
                if spoken {
                    self.send_spoken(id, actor, session_id, &text, &files, options)
                } else {
                    self.send_follow_up(id, session_id, &text, &files, options)
                }
            }
            Action::RetrySession {
                approval_level,
                session_id,
                model,
                effort,
            } => {
                if matches!(actor, Actor::Agent { .. }) && model.is_some() {
                    let provider =
                        crate::sessions::store::require_session(&*self.lock()?, session_id)?
                            .provider;
                    self.validate_agent_model(provider, model.as_deref())?;
                }
                self.send_follow_up(
                    id,
                    session_id,
                    "Continue where you left off.",
                    &[],
                    crate::sessions::TurnOptions {
                        model: model.as_deref(),
                        effort: effort.as_deref(),
                        purpose: crate::sessions::TurnPurpose::Message,
                        approval_level,
                        spoken: false,
                    },
                )
            }
            Action::CancelRefillResume { session_id } => self.cancel_refill_resume(id, session_id),
            Action::ResumeAfterRefill { session_id } => self.resume_after_refill(id, session_id),
            Action::WatchEvents {
                session_id,
                filter,
                after,
            } => self.watch_events(id, session_id, &filter, after),
            Action::CancelEventWatch { session_id } => self.cancel_event_watch(id, session_id),
            Action::FireEventWatch { session_id } => self.fire_event_watch(id, session_id),
            Action::SteerSession {
                session_id,
                text,
                files,
                spoken,
            } => {
                if spoken {
                    // Goes where he can take it by then: his turn may have
                    // ended, or (on Antigravity) it waits for the next one.
                    let options = crate::sessions::TurnOptions {
                        model: None,
                        effort: None,
                        purpose: crate::sessions::TurnPurpose::Message,
                        approval_level: None,
                        spoken,
                    };
                    self.send_spoken(id, actor, session_id, &text, &files, options)
                } else {
                    self.steer_session(id, session_id, &text, &files, false)
                }
            }
            Action::QueueSessionMessage {
                session_id,
                text,
                files,
            } => self.queue_session_message(id, session_id, &text, &files, false),
            Action::CancelQueuedMessage {
                session_id,
                message_id,
            } => self.cancel_queued_message(id, session_id, &message_id),
            Action::SendQueuedMessage {
                session_id,
                message_id,
            } => self.send_queued_message(id, session_id, message_id.as_deref()),
            Action::InterruptSession { session_id } => self.interrupt_session(id, session_id),
            Action::ResolveApproval {
                approval_id,
                decision,
            } => self.resolve_approval(id, approval_id, decision),
            Action::AnswerSessionQuestion {
                approval_id,
                answers,
            } => self.answer_session_question(id, approval_id, answers),
            Action::SetSourcesRead {
                stream_id,
                sources,
                read,
            } => self.set_sources_read(id, stream_id, &sources, read),
            Action::MarkSessionReviewed { session_id } => {
                self.mark_session_reviewed(id, session_id)
            }
            Action::StartAgentTask {
                stream_id,
                task,
                provider,
                rows: _,
                cols: _,
            } => self.start_agent_task(id, actor, stream_id, &task, provider),
            Action::StartLocalReview {
                stream_id,
                provider,
                model,
                effort,
                approval_level,
            } => {
                if matches!(actor, Actor::Agent { .. })
                    && let Some(model) = &model
                {
                    let models = self.list_models(provider)?;
                    if !models.iter().any(|option| option.id == *model) {
                        let available = models
                            .into_iter()
                            .map(|option| option.id)
                            .collect::<Vec<_>>();
                        return Err(CoreError::invalid(format!(
                            "Unknown model '{model}'. Available models: {}",
                            available.join(", ")
                        )));
                    }
                }
                self.start_local_review(
                    id,
                    actor,
                    stream_id,
                    provider,
                    model.as_deref(),
                    effort.as_deref(),
                    approval_level,
                )
            }
            Action::StartBuilding { stream_id } => {
                self.start_building(id, crate::policy::agent_session(actor)?, stream_id)
            }
            Action::StartPlanning {
                approval_level,
                stream_id,
                provider,
                model,
                effort,
                prompt,
                files,
            } => {
                let outcome = self.start_planning(
                    id,
                    stream_id,
                    provider,
                    (model.as_deref(), effort.as_deref(), approval_level),
                    (&prompt, &files),
                )?;
                // Name the person's message, not the planning instructions.
                self.queue_typed_session_name(actor, &prompt, &outcome);
                Ok(outcome)
            }
            Action::StartStreamWork {
                stream_id,
                provider,
                rows: _,
                cols: _,
                model,
                effort,
                approval_level,
            } => {
                if matches!(actor, Actor::Agent { .. }) {
                    self.validate_agent_model(provider, model.as_deref())?;
                }
                let approval_level =
                    self.resolve_agent_approval_level(actor, provider, approval_level)?;
                self.start_stream_work(
                    id,
                    stream_id,
                    provider,
                    model.as_deref(),
                    effort.as_deref(),
                    approval_level,
                    matches!(actor, Actor::Human),
                )
            }
            Action::StartDelivery {
                stream_id,
                provider,
                model,
                effort,
                approval_level,
            } => {
                let approval_level =
                    self.resolve_agent_approval_level(actor, provider, approval_level)?;
                self.start_delivery(
                    id,
                    actor,
                    stream_id,
                    provider,
                    (model.as_deref(), effort.as_deref(), approval_level),
                )
            }
            Action::StartIssueWork {
                stream_id,
                provider,
                rows: _,
                cols: _,
                model,
                effort,
                approval_level,
            } => self.start_issue_work(
                id,
                stream_id,
                provider,
                model.as_deref(),
                effort.as_deref(),
                approval_level,
            ),
            Action::RespondToIssueComment {
                stream_id,
                link_id,
                comment_id,
                provider,
                approval_level,
            } => self.respond_to_issue_comment(
                id,
                stream_id,
                link_id,
                &comment_id,
                provider,
                approval_level,
            ),
            Action::RemoveWorktree {
                repository_id,
                path,
                force,
            } => self.remove_worktree(id, repository_id, &path, force),
            Action::PruneWorktrees { repository_id } => self.prune_worktrees(id, repository_id),
            Action::CleanUpWorktrees { force } => self.clean_up_worktrees(id, actor, force),
            Action::EndSession { session_id } => self.end_session(id, session_id),
            Action::PreparePullRequest {
                stream_id,
                provider,
                model,
                effort,
                approval_level,
            } => self.prepare_pull_request(
                id,
                stream_id,
                provider,
                model.as_deref(),
                effort.as_deref(),
                approval_level,
            ),
            Action::CreatePullRequest {
                stream_id,
                title,
                body,
                draft,
                commit_remaining,
            } => self.create_pull_request(id, stream_id, &title, &body, draft, commit_remaining),
            Action::AttachPullRequest { stream_id, number } => {
                self.attach_pull_request_with(id, stream_id, number, observation)
            }
            Action::LinkPullRequest { stream_id, number } => {
                self.link_pull_request(id, stream_id, number)
            }
            Action::TrackPullRequest {
                repository_id,
                number,
            } => self.track_pull_request(id, repository_id, number),
            Action::RefreshPullRequest { pull_request_id } => {
                self.refresh_pull_request_with(id, pull_request_id, observation)
            }
            Action::ReReviewPullRequest { session_id } => {
                self.re_review_pull_request(id, actor, session_id)
            }
            Action::RequestReview {
                stream_id,
                number,
                reviewers,
            } => self.request_review(id, stream_id, number, &reviewers),
            Action::MergePullRequest {
                stream_id,
                method,
                leave_local_work,
                when_ready,
            } => self.merge_pull_request(id, stream_id, method, leave_local_work, when_ready),
            Action::DismissReviewThreads { stream_id } => {
                self.dismiss_review_threads(id, stream_id)
            }
            Action::PostAgentReview { stream_id } => self.post_agent_review(id, stream_id),
            Action::ResolveReviewThreads {
                stream_id,
                thread_ids,
            } => self.resolve_review_threads(id, stream_id, &thread_ids),
            Action::AddressPullRequestComments {
                stream_id,
                thread_ids,
                provider,
            } => self.address_pull_request_comments(id, actor, stream_id, &thread_ids, provider),
            Action::AnswerWorkflowReview {
                run_id,
                step_index,
                choice_id,
            } => self.answer_workflow_review(id, run_id, step_index, &choice_id),
            Action::ExpireWorkflow { workflow_id } => self.expire_workflow(id, workflow_id),
            Action::ReviewWorkflowRun { run_id } => self.review_workflow_run(id, run_id),
            Action::DeleteWorkflowMemory { run_id } => self.delete_workflow_memory(id, run_id),
            Action::SaveWorkflowMemory {
                session_id,
                did,
                takeaway,
                learned,
                next_step,
            } => self.save_workflow_memory(
                id,
                session_id,
                &did,
                &takeaway,
                &learned,
                next_step.as_deref(),
            ),
            Action::CreateTrigger { definition, source } => {
                self.create_trigger(id, &definition, &source)
            }
            Action::DeleteTrigger { trigger_id } => self.delete_trigger(id, trigger_id),
            Action::ReceiveExternalEvent {
                trigger_id,
                source_id,
                headers,
                body,
                external_id,
            } => {
                // Only MergeTray's own poll names its items; the policy has
                // checked it.
                let polled_item = external_id.filter(|_| matches!(actor, Actor::Source { .. }));
                self.receive_external_event(
                    id,
                    trigger_id,
                    source_id,
                    &headers,
                    &body,
                    polled_item.as_deref(),
                )
            }
            Action::PauseTriggerSource { source_id } => self.pause_trigger_source(id, source_id),
            Action::DeleteTriggerSource { source_id } => self.delete_trigger_source(id, source_id),
            Action::StartWorkflowInStream {
                stream_id,
                workflow_id,
                provider,
                comment_ids,
            } => {
                let agent_stream = self.actor_agent_stream(actor)?;
                self.start_workflow_in_stream(
                    id,
                    stream_id,
                    workflow_id,
                    provider,
                    comment_ids.as_deref().unwrap_or_default(),
                    agent_stream,
                )
            }
            Action::RunWorkflowNow {
                workflow_id,
                request_id,
            } => {
                let agent_stream = self.actor_agent_stream(actor)?;
                self.run_workflow_now(id, workflow_id, &request_id, agent_stream)
            }
            Action::RetryWorkflowRun { run_id, request_id } => {
                let agent_stream = self.actor_agent_stream(actor)?;
                self.retry_workflow_run(id, run_id, &request_id, agent_stream)
            }
            Action::AdmitWorkflowRun { workflow_id } => self.admit_workflow_run(id, workflow_id),
            Action::AdvanceWorkflowRun { run_id } => self.advance_workflow_run(id, run_id),
            Action::ApproveWorkflow {
                workflow_id,
                revision,
            } => self.approve_workflow(id, workflow_id, revision),
            Action::AttachWorkflow {
                stream_id,
                workflow_id,
            } => self.attach_workflow(
                id,
                stream_id,
                workflow_id,
                matches!(actor, Actor::Agent { .. }),
            ),
            Action::SetRepositoryWorkflow {
                repository_id,
                workflow_id,
                kind,
            } => self.set_repository_workflow(id, repository_id, workflow_id, kind),
            Action::ContinueStreamRun {
                run_id,
                visit,
                choice,
            } => self.continue_stream_run(
                id,
                run_id,
                visit,
                choice,
                matches!(actor, Actor::Agent { .. }),
            ),
            Action::StopStreamRun { run_id } => self.stop_stream_run(id, run_id),
            Action::AdvanceStreamRun { run_id } => self.advance_stream_run(id, run_id),
            Action::SaveSharedNode {
                node_id,
                expected_revision,
                settings,
            } => write_configuration(&|tx| {
                self.save_shared_node(tx, id, actor, node_id, expected_revision, settings.clone())
            }),
            Action::ArchiveSharedNode { node_id } => self.archive_shared_node(id, node_id),
            Action::CancelWorkflowRun { run_id } => {
                self.stop_workflow_run(id, run_id, StopRequest::Cancel)
            }
            Action::ExpireWorkflowRun { run_id } => {
                self.stop_workflow_run(id, run_id, StopRequest::Deadline)
            }
            Action::DeleteTaskDefinition { definition_id } => {
                self.delete_task_definition(id, definition_id)
            }
            Action::CommentOnPullRequest { stream_id, body } => {
                self.comment_on_pull_request(id, stream_id, &body)
            }
            Action::SetPullRequestTask {
                stream_id,
                comment_id,
                index,
                checked,
                from_body,
            } => self.set_pull_request_task(
                id,
                stream_id,
                comment_id.as_deref(),
                index,
                checked,
                &from_body,
            ),
            Action::EditPullRequest {
                stream_id,
                number,
                title,
                body,
                from_title,
                from_body,
            } => self.edit_pull_request(
                id,
                stream_id,
                number,
                &crate::pulls::PullRequestText {
                    title: &title,
                    body: &body,
                },
                &crate::pulls::PullRequestText {
                    title: &from_title,
                    body: &from_body,
                },
            ),
            Action::MarkPullRequestReady { stream_id } => {
                self.mark_pull_request_ready(id, stream_id)
            }
            Action::ClosePullRequest { stream_id } => self.close_pull_request(id, stream_id),
            Action::ReopenPullRequest { stream_id } => self.reopen_pull_request(id, stream_id),
            Action::PushPullRequest { stream_id } => self.push_pull_request(id, stream_id),
            Action::UpdatePullRequest {
                stream_id,
                title,
                body,
                reply_comment_ids,
            } => self.update_pull_request(id, stream_id, &title, &body, &reply_comment_ids),
            Action::CreateAttachedWorkflow => self.create_attached_workflow(id),
            Action::CopyWorkflow { workflow_id } => self.copy_workflow(id, workflow_id),
            Action::ImportWorkflow { yaml } => self.import_workflow(id, &yaml),
            Action::CreateWorkflow {
                repository_id,
                time_zone,
            } => self.create_workflow(id, repository_id, &time_zone),
            Action::EditWorkflow {
                definition,
                expected_revision,
            } => write_configuration(&|tx| {
                self.edit_workflow(tx, id, actor, &definition, expected_revision)
            }),
            Action::EnableWorkflow { workflow_id } => {
                write_configuration(&|tx| self.enable_workflow(tx, id, actor, workflow_id))
            }
            Action::ArchiveWorkflow { workflow_id } => {
                write_configuration(&|tx| self.archive_workflow(tx, id, workflow_id))
            }
            Action::EditTrigger {
                trigger_id,
                definition,
            } => write_configuration(&|tx| self.edit_trigger(tx, id, trigger_id, &definition)),
            Action::SaveTriggerSource {
                trigger_id,
                source_id,
                source,
            } => write_configuration(&|tx| {
                self.save_trigger_source(tx, id, trigger_id, source_id, &source)
            }),
            Action::EnableTriggerSource { source_id } => {
                write_configuration(&|tx| self.enable_trigger_source(tx, id, source_id))
            }
            Action::PauseWorkflow { workflow_id } => self.pause_workflow(id, workflow_id),
        }
    }

    fn actor_agent_stream(&self, actor: Actor) -> Result<Option<StreamId>, CoreError> {
        match actor {
            Actor::Agent { session_id } => Ok(Some(
                session_store::require_session(&*self.lock()?, session_id)?.stream_id,
            )),
            Actor::Human
            | Actor::Hook
            | Actor::Sync
            | Actor::Automation
            | Actor::Source { .. }
            | Actor::External { .. } => Ok(None),
        }
    }

    /// Runs `write` in a transaction and completes the action log entry in it.
    pub(crate) fn commit<F>(&self, id: ActionId, write: F) -> Result<ActionOutcome, CoreError>
    where
        F: FnOnce(&Transaction<'_>) -> Result<ActionOutcome, CoreError>,
    {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let outcome = write(&tx)?;
        db::log_action_succeeded(&tx, id, &outcome, self.now())?;
        tx.commit()?;
        Ok(outcome)
    }

    pub(crate) fn event(
        &self,
        action_id: ActionId,
        stream_id: Option<StreamId>,
        repository_id: Option<RepositoryId>,
        payload: EventPayload,
    ) -> Event {
        Event {
            id: EventId::generate(),
            stream_id,
            repository_id,
            action_id: Some(action_id),
            payload,
            occurred_at: self.now(),
        }
    }

    fn validate_agent_model(
        &self,
        provider: crate::sessions::SessionProvider,
        model: Option<&str>,
    ) -> Result<(), CoreError> {
        let Some(model) = model else {
            return Ok(());
        };
        let models = self.list_models(provider)?;
        if !models.iter().any(|option| option.id == model) {
            let available = models
                .into_iter()
                .map(|option| option.id)
                .collect::<Vec<_>>();
            return Err(CoreError::invalid(format!(
                "Unknown model '{model}'. Available models: {}",
                available.join(", ")
            )));
        }
        Ok(())
    }

    fn resolve_agent_approval_level(
        &self,
        actor: Actor,
        provider: crate::sessions::SessionProvider,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<Option<crate::sessions::ApprovalLevel>, CoreError> {
        let Actor::Agent { session_id } = actor else {
            return Ok(approval_level);
        };
        let level = if let Some(level) = approval_level {
            level
        } else {
            let parent = crate::sessions::store::require_session(&*self.lock()?, session_id)?;
            if parent.provider == provider {
                parent.approval_level
            } else {
                None
            }
            .unwrap_or_else(|| crate::sessions::ApprovalLevel::default_for(provider))
        };
        Ok(Some(level))
    }

    fn register_repository(&self, id: ActionId, path: &str) -> Result<ActionOutcome, CoreError> {
        // Inspection shells out to git (and possibly gh); keep that outside the lock.
        let inspection = self.inspect_repository(path)?;
        if let Some(existing) = inspection.existing_repository_id {
            return Err(CoreError::Conflict {
                message: format!("{} is already added as a repository.", inspection.path),
                stream_id: None,
                repository_id: Some(existing),
            });
        }
        let repository = Repository {
            id: RepositoryId::generate(),
            repo: inspection.repo,
            clone_path: inspection.path,
            default_branch: inspection.default_branch,
            created_at: self.now(),
            launch_command: String::new(),
            checks_command: String::new(),
            excluded_files: Vec::new(),
            merge_method: None,
            preview_unavailable: String::new(),
            agent_config_trusted: None,
            post_agent_reviews_to_github: false,
        };
        self.commit(id, |tx| {
            // Re-check inside the transaction in case another registration raced us.
            if let Some(existing) = repository
                .repo
                .as_ref()
                .map(|repo| db::find_repository_by_repo(tx, repo))
                .transpose()?
                .flatten()
                .or(db::find_repository_by_path(tx, &repository.clone_path)?)
            {
                return Err(CoreError::Conflict {
                    message: format!("{existing} is already added as a repository."),
                    stream_id: None,
                    repository_id: Some(existing.id),
                });
            }
            db::insert_repository(tx, &repository)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository.id),
                    EventPayload::RepositoryRegistered {
                        repo: repository.repo.clone(),
                        clone_path: repository.clone_path.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::RepositoryRegistered { repository })
        })
    }

    /// Why a repository can't be removed right now, if anything; otherwise its
    /// archived streams. Checked before any worktree is deleted and again in
    /// the removal's transaction.
    fn repository_removal_check(
        &self,
        conn: &Connection,
        repository_id: RepositoryId,
    ) -> Result<Vec<StreamId>, CoreError> {
        let open_streams = db::open_streams_in_repository(conn, repository_id)?;
        let (routines, workflows) = crate::workflows::store::using_repository(conn, repository_id)?;
        if !open_streams.is_empty() || !routines.is_empty() || !workflows.is_empty() {
            return Err(CoreError::invalid(repository_removal_blocker_message(
                open_streams.len(),
                &routines,
                &workflows,
            )));
        }
        if let Some(unfinished) =
            crate::workflows::store::unfinished_run_for_repository(conn, repository_id)?
        {
            let message = match unfinished {
                crate::workflows::store::UnfinishedRepositoryRun::Executing => {
                    "A routine run is still in progress for this repository. Wait for it to finish before removing the repository."
                }
                crate::workflows::store::UnfinishedRepositoryRun::QueuedOrWaiting => {
                    "A routine run is still queued or waiting for this repository. Cancel it or let it finish before removing the repository."
                }
            };
            return Err(CoreError::invalid(message));
        }
        let archived_stream_ids = db::archived_stream_ids_in_repository(conn, repository_id)?;
        if db::has_working_session_in_streams(conn, &archived_stream_ids)? {
            return Err(CoreError::invalid(
                "An agent session is still running on an archived stream in this repository. Wait for it to finish or stop it before removing the repository.",
            ));
        }
        let has_running_terminal = db::has_open_terminal_in_streams(conn, &archived_stream_ids)?
            || archived_stream_ids.iter().try_fold(
                false,
                |found, &stream_id| -> Result<bool, CoreError> {
                    Ok(found || !self.terminals.running_for_stream(stream_id)?.is_empty())
                },
            )?;
        if has_running_terminal {
            return Err(CoreError::invalid(
                "A terminal is still running on an archived stream in this repository. Close it before removing the repository.",
            ));
        }
        Ok(archived_stream_ids)
    }

    fn remove_repository(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        remove_archived_streams: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let _removing = self.begin_removing_repository(repository_id)?;
        let repository = {
            let conn = self.lock()?;
            let repository = db::require_repository(&conn, repository_id)?;
            let _archived = self.repository_removal_check(&conn, repository_id)?;
            repository
        };
        // Worktrees only move to the trash here; they're deleted once the
        // removal commits, and put back if it doesn't (say, a stream was
        // reopened meanwhile and the check below now refuses).
        let staged = self.stage_repository_worktrees(&repository)?;
        let worktrees_removed = staged.count();
        let mut archived_stream_ids = Vec::new();
        let mut archived_session_ids = Vec::new();
        let committed = self.commit(id, |tx| {
            let repository = db::require_repository(tx, repository_id)?;
            archived_stream_ids = self.repository_removal_check(tx, repository_id)?;
            archived_session_ids = db::session_ids_for_streams(tx, &archived_stream_ids)?;
            let now = self.now();
            let archived_streams_removed = if remove_archived_streams {
                for &stream_id in &archived_stream_ids {
                    self.try_remove_context_images_dir(stream_id)?;
                    self.try_remove_stream_files_dir(stream_id)?;
                }
                db::purge_archived_streams(tx, &archived_stream_ids, id, now)?;
                u32::try_from(archived_stream_ids.len()).unwrap_or(u32::MAX)
            } else {
                0
            };
            db::detach_repository_records(tx, repository_id, id, now)?;
            db::delete_repository(tx, repository_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    EventPayload::RepositoryRemoved {
                        repository_id: repository.id,
                        repo: repository.repo.clone(),
                        clone_path: repository.clone_path.clone(),
                        archived_streams_removed,
                        worktrees_removed,
                    },
                ),
            )?;
            Ok(ActionOutcome::RepositoryRemoved {
                repository,
                archived_streams_removed,
                worktrees_removed,
            })
        });
        let outcome = match committed {
            Ok(outcome) => {
                self.finish_repository_worktrees(staged);
                outcome
            }
            Err(error) => {
                staged.restore();
                return Err(error);
            }
        };
        for session_id in archived_session_ids {
            self.sessions.remove_headless(session_id);
            self.revoke_control_session(session_id);
        }
        for stream_id in archived_stream_ids {
            self.evict_git_observation(stream_id);
        }
        Ok(outcome)
    }

    fn set_repository_commands(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        [launch_command, checks_command]: [&str; 2],
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut repository = db::require_repository(tx, repository_id)?;
            launch_command
                .trim()
                .clone_into(&mut repository.launch_command);
            checks_command
                .trim()
                .clone_into(&mut repository.checks_command);
            db::update_repository_commands(tx, &repository)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::RepositoryCommandsUpdated,
                ),
            )?;
            Ok(ActionOutcome::RepositoryCommandsSaved { repository })
        })
    }

    fn set_repository_agent_config_trust(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        trusted: bool,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let _rows = tx.execute(
                "UPDATE repositories SET agent_config_trusted = ?1 WHERE id = ?2",
                rusqlite::params![trusted, repository_id],
            )?;
            let repository = db::require_repository(tx, repository_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::RepositoryAgentConfigTrustUpdated,
                ),
            )?;
            Ok(ActionOutcome::RepositoryAgentConfigTrustSaved { repository })
        })
    }

    fn set_repository_post_agent_reviews_to_github(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        enabled: bool,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let _rows = tx.execute(
                "UPDATE repositories SET post_agent_reviews_to_github = ?1 WHERE id = ?2",
                rusqlite::params![enabled, repository_id],
            )?;
            let repository = db::require_repository(tx, repository_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::RepositoryPostAgentReviewsToGithubUpdated,
                ),
            )?;
            Ok(ActionOutcome::RepositoryPostAgentReviewsToGithubSaved { repository })
        })
    }

    fn set_repository_excluded_files(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        patterns: Vec<String>,
    ) -> Result<ActionOutcome, CoreError> {
        let patterns = patterns
            .into_iter()
            .map(|pattern| pattern.trim().to_owned())
            .filter(|pattern| !pattern.is_empty())
            .collect::<Vec<_>>();
        for pattern in &patterns {
            let _validated = glob::Pattern::new(pattern).map_err(|error| {
                CoreError::invalid(format!("Invalid file pattern {pattern}: {error}"))
            })?;
        }
        self.commit(id, |tx| {
            let mut repository = db::require_repository(tx, repository_id)?;
            repository.excluded_files = patterns;
            db::update_repository_excluded_files(tx, &repository)?;
            for mut pull_request in
                crate::pulls::store::all(tx)?
                    .into_iter()
                    .filter(|pull_request| {
                        repository
                            .repo
                            .as_ref()
                            .is_some_and(|repo| pull_request.repo.key() == repo.key())
                    })
            {
                pull_request.snapshot.filtered_additions = None;
                pull_request.snapshot.filtered_deletions = None;
                if !repository.excluded_files.is_empty() {
                    crate::pulls::apply_file_exclusions(
                        &mut pull_request.snapshot,
                        &repository.excluded_files,
                    )?;
                }
                crate::pulls::store::save_stored_snapshot(tx, &pull_request)?;
            }
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::RepositoryExcludedFilesUpdated,
                ),
            )?;
            Ok(ActionOutcome::RepositoryExcludedFilesSaved { repository })
        })
    }

    /// Creates a Delivery stream in `repository_id` for a task the core
    /// starts itself, such as discovering preview servers. The task does
    /// the work, so the stream doesn't plan.
    pub(crate) fn create_stream_for(
        &self,
        id: ActionId,
        actor: Actor,
        title: &str,
        repository_id: RepositoryId,
    ) -> Result<ActionOutcome, CoreError> {
        self.create_stream(
            id,
            actor,
            (title, ""),
            (Some(repository_id), None),
            (None, Some(crate::domain::StreamKind::Delivery)),
            false,
        )
    }

    pub(crate) fn create_stream(
        &self,
        id: ActionId,
        actor: Actor,
        (title, intent): (&str, &str),
        (repository_id, parent_id): (Option<RepositoryId>, Option<StreamId>),
        (source, kind): (Option<SourceInput>, Option<crate::domain::StreamKind>),
        local_checkout: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let explicit_title = if title.trim().is_empty() {
            None
        } else {
            Some(validate_title(title)?)
        };
        let intent = intent.trim().to_owned();
        let stream_id = StreamId::generate();
        // Planned before the stream exists, so a checkout that can't be used
        // leaves nothing behind.
        let environment = if local_checkout {
            let repository_id = repository_id.ok_or_else(|| {
                CoreError::invalid("Only a stream in a repository can work in its local checkout.")
            })?;
            let repository = db::require_repository(&*self.lock()?, repository_id)?;
            Some(self.plan_local_checkout(stream_id, &repository)?)
        } else {
            None
        };

        // Fetched outside the lock: this may take a network round trip.
        let source = source.map(|input| self.fetch_source(input)).transpose()?;

        // A person may leave the title blank: the stream starts with its
        // issue's title or its intent's first line, and a generated title
        // replaces that later. Other actors name what they create.
        let mut needs_name = false;
        let title = match explicit_title {
            Some(title) => title,
            None if actor == Actor::Human => {
                if let Some(source) = &source {
                    crate::naming::clean_title(source.title())?
                } else if let Ok(title) = crate::naming::clean_title(&intent) {
                    needs_name = true;
                    title
                } else if repository_id.is_some() || parent_id.is_some() {
                    crate::domain::UNTITLED_STREAM.to_owned()
                } else {
                    validate_title("")?
                }
            }
            None if repository_id.is_some() && source.is_none() => {
                crate::domain::UNTITLED_STREAM.to_owned()
            }
            None => validate_title("")?,
        };

        let now = self.now();
        let stream = Stream {
            id: stream_id,
            repository_id,
            parent_id,
            title,
            intent,
            origin: if source.is_some() {
                StreamOrigin::Issue
            } else {
                StreamOrigin::User
            },
            attention: Attention::Active,
            parent_relation: crate::domain::ParentRelation::Work,
            closure: None,
            snoozed_until: None,
            snoozed_at: None,
            snooze_scope: None,
            woken_at: None,
            note: None,
            work_type: None,
            kind: kind.map_or_else(|| self.default_stream_kind(source.is_some(), parent_id), Ok)?,
            pinned_at: None,
            device_id: Some(self.device_id),
            created_at: now,
            updated_at: now,
        };

        let outcome = self.commit(id, |tx| {
            if let Some(repository_id) = stream.repository_id {
                let _repository = db::require_repository(tx, repository_id)?;
            }
            if let Some(parent_id) = stream.parent_id {
                let _parent = db::require_stream(tx, parent_id)?;
            }
            db::insert_stream(tx, &stream)?;
            self.start_stream_in_planning(tx, id, &stream)?;
            crate::context::seed(tx, id, &stream, actor)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::StreamCreated {
                        origin: stream.origin,
                        parent_id: stream.parent_id,
                        repository_id: stream.repository_id,
                    },
                ),
            )?;
            self.reopen_work_ancestors(tx, id, &stream)?;
            if let Some(source) = source {
                let _link = self.insert_link(tx, id, &stream, source, LinkRole::Origin)?;
            }
            if let Some(environment) = &environment {
                self.record_environment(tx, id, environment)?;
            }
            Ok(ActionOutcome::StreamCreated { stream })
        })?;
        if needs_name && let ActionOutcome::StreamCreated { stream } = &outcome {
            self.naming.push(stream.id, &stream.intent, &stream.title);
        }
        Ok(outcome)
    }

    /// New streams are Issues: they plan first. A linked GitHub issue is
    /// already written, and a sub-stream of an Issue delivers it, so those
    /// are Delivery.
    fn default_stream_kind(
        &self,
        from_issue: bool,
        parent_id: Option<StreamId>,
    ) -> Result<crate::domain::StreamKind, CoreError> {
        let under_issue = match parent_id {
            Some(parent_id) => {
                db::require_stream(&*self.lock()?, parent_id)?.kind
                    == crate::domain::StreamKind::Issue
            }
            None => false,
        };
        Ok(if from_issue || under_issue {
            crate::domain::StreamKind::Delivery
        } else {
            crate::domain::StreamKind::Issue
        })
    }

    /// Spoken turns are a person talking to Dingus, and nothing else.
    pub(crate) fn require_spoken_to_dingus(
        &self,
        actor: Actor,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        if actor != Actor::Human || !db::is_oracle_stream(&*self.lock()?, stream_id)? {
            return Err(CoreError::invalid(
                "Only a person talking to Dingus can send a spoken message.",
            ));
        }
        Ok(())
    }

    fn ensure_oracle_stream(&self, id: ActionId, actor: Actor) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            if let Some(stream) = db::load_oracle_stream(tx)? {
                return Ok(ActionOutcome::OracleStreamReady {
                    stream,
                    created: false,
                });
            }
            let now = self.now();
            let stream = Stream {
                id: StreamId::generate(),
                repository_id: None,
                parent_id: None,
                title: "Oracle".to_owned(),
                intent: String::new(),
                origin: StreamOrigin::Oracle,
                attention: Attention::Active,
                parent_relation: crate::domain::ParentRelation::Work,
                closure: None,
                snoozed_until: None,
                snoozed_at: None,
                snooze_scope: None,
                woken_at: None,
                note: None,
                work_type: None,
                kind: crate::domain::StreamKind::Delivery,
                pinned_at: None,
                device_id: Some(self.device_id),
                created_at: now,
                updated_at: now,
            };
            db::insert_stream(tx, &stream)?;
            crate::context::seed(tx, id, &stream, actor)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    None,
                    EventPayload::StreamCreated {
                        origin: stream.origin,
                        parent_id: None,
                        repository_id: None,
                    },
                ),
            )?;
            Ok(ActionOutcome::OracleStreamReady {
                stream,
                created: true,
            })
        })
    }

    fn edit_stream(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        title: Option<&str>,
        intent: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let intent = intent.map(|intent| intent.trim().to_owned());
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            // Clearing the title leaves a stream untitled, as it started, when
            // it has a repository or parent to place it; otherwise it needs one.
            let title = match title {
                Some(title)
                    if title.trim().is_empty()
                        && (stream.repository_id.is_some() || stream.parent_id.is_some()) =>
                {
                    Some(crate::domain::UNTITLED_STREAM.to_owned())
                }
                other => other.map(validate_title).transpose()?,
            };
            let mut fields = Vec::new();
            if let Some(title) = title.filter(|title| *title != stream.title) {
                stream.title = title;
                fields.push(EditedField::Title);
            }
            if let Some(intent) = intent.filter(|intent| *intent != stream.intent) {
                let author = crate::context::Authorship::of(actor, "edit_stream", "");
                let _revision =
                    crate::context::write(tx, id, stream_id, &intent, &author, self.now())?;
                stream.intent = intent;
                fields.push(EditedField::Intent);
            }
            if !fields.is_empty() {
                stream.updated_at = self.now();
                db::update_stream(tx, &stream)?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream.id),
                        stream.repository_id,
                        EventPayload::StreamEdited { fields },
                    ),
                )?;
            }
            Ok(ActionOutcome::StreamEdited { stream })
        })
    }

    fn name_stream(
        &self,
        id: ActionId,
        stream_id: StreamId,
        title: &str,
        replacing: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let title = crate::naming::clean_title(title)?;
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            if stream.title != replacing || stream.title == title {
                return Ok(ActionOutcome::StreamEdited { stream });
            }
            stream.title.clone_from(&title);
            stream.updated_at = self.now();
            db::update_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::StreamNamed { title },
                ),
            )?;
            Ok(ActionOutcome::StreamEdited { stream })
        })
    }

    fn name_session(
        &self,
        id: ActionId,
        session_id: SessionId,
        title: &str,
        replacing: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let title = crate::naming::clean_title(title)?;
        self.commit(id, |tx| {
            let mut session = session_store::require_session(tx, session_id)?;
            let stream = db::require_stream(tx, session.stream_id)?;
            if session.title == replacing && session.title != title {
                session.title.clone_from(&title);
                session_store::save_session_title(tx, &session)?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream.id),
                        stream.repository_id,
                        EventPayload::SessionNamed { session_id, title },
                    ),
                )?;
            }
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(session),
            })
        })
    }

    fn move_stream(
        &self,
        id: ActionId,
        stream_id: StreamId,
        repository_id: Option<RepositoryId>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            let from = stream.repository_id;
            if from == repository_id {
                return Ok(ActionOutcome::StreamMoved { stream });
            }
            if let Some(repository_id) = repository_id {
                let _repository = db::require_repository(tx, repository_id)?;
            }
            // Preparation reads the repository outside this transaction; a move
            // now would leave the new worktree in the old repository.
            if self.is_preparing(stream_id)? {
                return Err(CoreError::Conflict {
                    message: "This stream's working folder is being prepared, so it can't move to another repository now.".to_owned(),
                    stream_id: Some(stream_id),
                    repository_id: from,
                });
            }
            // A worktree (even a retired one) and a pull request belong to the
            // repository the stream is in now; moving would strand them.
            let pinned_by = if db::environment_for_stream(tx, stream_id)?.is_some() {
                Some("a worktree")
            } else if pull_store::for_stream(tx, stream_id)?.is_some() {
                Some("a pull request")
            } else {
                None
            };
            if let Some(what) = pinned_by {
                let repo = from
                    .map(|repository_id| db::load_repository(tx, repository_id))
                    .transpose()?
                    .flatten()
                    .map_or_else(
                        || "its repository".to_owned(),
                        |repository| repository.to_string(),
                    );
                return Err(CoreError::Conflict {
                    message: format!(
                        "This stream has {what} in {repo}, so it can't move to another repository."
                    ),
                    stream_id: Some(stream_id),
                    repository_id: from,
                });
            }
            self.change_repository(tx, id, &mut stream, repository_id)?;
            Ok(ActionOutcome::StreamMoved { stream })
        })
    }

    /// Puts a stream that nothing ties to its repository in another one.
    fn change_repository(
        &self,
        tx: &Transaction<'_>,
        id: ActionId,
        stream: &mut Stream,
        repository_id: Option<RepositoryId>,
    ) -> Result<(), CoreError> {
        let from = stream.repository_id;
        stream.repository_id = repository_id;
        stream.updated_at = self.now();
        db::update_stream(tx, stream)?;
        self.follow_repository_default(tx, id, stream)?;
        db::insert_event(
            tx,
            &self.event(
                id,
                Some(stream.id),
                repository_id,
                EventPayload::StreamMoved {
                    from,
                    to: repository_id,
                },
            ),
        )
    }

    /// Moves a stream to the repository of the first issue a person links to
    /// it, so its work starts where the issue is. The stream stays put once
    /// anything has started in it, when the issue's repository isn't
    /// registered, or when its workflow can't make the move.
    fn follow_first_issue(
        &self,
        tx: &Transaction<'_>,
        id: ActionId,
        stream: &mut Stream,
        source: &LinkedSource,
    ) -> Result<(), CoreError> {
        let LinkedSource::GithubIssue { issue, .. } = source else {
            return Ok(());
        };
        let current = stream
            .repository_id
            .map(|repository_id| db::require_repository(tx, repository_id))
            .transpose()?
            .and_then(|repository| repository.repo);
        // Two clones can share a GitHub repository; keep the one it's in.
        if current.is_some_and(|repo| repo.key() == issue.repo.key()) {
            return Ok(());
        }
        let Some(repository) = db::find_repository_by_repo(tx, &issue.repo)? else {
            return Ok(());
        };
        let started = self.is_preparing(stream.id)?
            || db::environment_for_stream(tx, stream.id)?.is_some()
            || pull_store::for_stream(tx, stream.id)?.is_some()
            || !session_store::sessions_for_stream(tx, stream.id, 1)?.is_empty();
        if started || !db::links_for_stream(tx, stream.id)?.is_empty() {
            return Ok(());
        }
        let mut moved = stream.clone();
        tx.execute_batch("SAVEPOINT follow_first_issue")?;
        match self.change_repository(tx, id, &mut moved, Some(repository.id)) {
            Ok(()) => *stream = moved,
            // The workflow can't move, which shouldn't stop the issue linking.
            Err(CoreError::Invalid(reason)) => {
                tracing::info!(%reason, "stream kept its repository when an issue was linked");
                tx.execute_batch("ROLLBACK TO follow_first_issue")?;
            }
            Err(error) => return Err(error),
        }
        tx.execute_batch("RELEASE follow_first_issue")?;
        Ok(())
    }

    fn set_parent(
        &self,
        id: ActionId,
        stream_ids: &[StreamId],
        parent_id: Option<StreamId>,
    ) -> Result<ActionOutcome, CoreError> {
        if stream_ids.is_empty() {
            return Err(CoreError::invalid("Choose streams to move."));
        }
        self.commit(id, |tx| {
            if let Some(parent_id) = parent_id {
                // Walk up from the new parent: none of the moved streams may be
                // on that path, or a stream would end up inside itself.
                let mut cursor = Some(parent_id);
                while let Some(ancestor) = cursor {
                    if stream_ids.contains(&ancestor) {
                        return Err(CoreError::invalid(
                            "A stream can't go inside itself or one of its own sub-streams.",
                        ));
                    }
                    cursor = db::require_stream(tx, ancestor)?.parent_id;
                }
            }
            let mut moved = Vec::new();
            for &stream_id in stream_ids {
                let mut stream = db::require_stream(tx, stream_id)?;
                let from = stream.parent_id;
                let relation = crate::lifecycle::parent_relation(tx, stream_id, parent_id)?;
                let from_relation = stream.parent_relation;
                if from != parent_id || from_relation != relation {
                    stream.parent_id = parent_id;
                    stream.parent_relation = relation;
                    stream.updated_at = self.now();
                    db::update_stream(tx, &stream)?;
                }
                if from != parent_id {
                    db::insert_event(
                        tx,
                        &self.event(
                            id,
                            Some(stream.id),
                            stream.repository_id,
                            EventPayload::ParentChanged {
                                from,
                                to: parent_id,
                            },
                        ),
                    )?;
                }
                if from_relation != relation {
                    db::insert_event(
                        tx,
                        &self.event(
                            id,
                            Some(stream.id),
                            stream.repository_id,
                            EventPayload::ParentRelationChanged {
                                from: from_relation,
                                to: relation,
                            },
                        ),
                    )?;
                }
                if from != parent_id || from_relation != relation {
                    self.reopen_work_ancestors(tx, id, &stream)?;
                }
                moved.push(stream);
            }
            Ok(ActionOutcome::ParentSet { streams: moved })
        })
    }

    /// Deletes a stream nobody has put anything in. Its events and read marks
    /// go with it; the action log keeps what was done.
    pub(crate) fn discard_stream(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let outcome = self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let in_use = stream.note.is_some()
                || stream.pinned_at.is_some()
                || !stream.intent.trim().is_empty()
                || db::stream_has_records(tx, stream_id)?;
            if in_use {
                return Err(CoreError::invalid(
                    "This stream has work in it. Archive it instead.",
                ));
            }
            db::delete_stream(tx, stream_id)?;
            Ok(ActionOutcome::StreamDiscarded { stream_id })
        })?;
        self.evict_git_observation(stream_id);
        self.remove_context_images_dir(stream_id);
        self.remove_stream_files_dir(stream_id);
        Ok(outcome)
    }

    fn set_note(
        &self,
        id: ActionId,
        stream_id: StreamId,
        text: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let text = text.trim();
        let now = self.now();
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            let payload = match (&stream.note, text.is_empty()) {
                (None, true) => return Ok(ActionOutcome::NoteSet { stream }),
                (Some(note), false) if note.text == text => {
                    return Ok(ActionOutcome::NoteSet { stream });
                }
                (Some(note), true) => EventPayload::NoteCleared {
                    text: note.text.clone(),
                },
                (_, false) => EventPayload::NoteWritten {
                    text: text.to_owned(),
                },
            };
            stream.note = (!text.is_empty()).then(|| StreamNote {
                text: text.to_owned(),
                written_at: now,
            });
            stream.updated_at = now;
            db::update_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(id, Some(stream.id), stream.repository_id, payload),
            )?;
            Ok(ActionOutcome::NoteSet { stream })
        })
    }

    fn set_work_type(
        &self,
        id: ActionId,
        stream_id: StreamId,
        work_type: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let work_type = work_type.trim();
        if work_type.contains(['\n', '\r']) {
            return Err(CoreError::invalid(
                "A label is one line, such as Epic or Project.",
            ));
        }
        if work_type.chars().count() > MAX_WORK_TYPE_CHARS {
            return Err(CoreError::invalid(format!(
                "A label is at most {MAX_WORK_TYPE_CHARS} characters."
            )));
        }
        let to = (!work_type.is_empty()).then(|| work_type.to_owned());
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            if stream.work_type == to {
                return Ok(ActionOutcome::WorkTypeSet { stream });
            }
            let from = std::mem::replace(&mut stream.work_type, to.clone());
            stream.updated_at = self.now();
            db::update_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::WorkTypeChanged { from, to },
                ),
            )?;
            Ok(ActionOutcome::WorkTypeSet { stream })
        })
    }

    fn set_stream_pinned(
        &self,
        id: ActionId,
        stream_id: StreamId,
        pinned: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            if stream.pinned_at.is_some() == pinned {
                return Ok(ActionOutcome::StreamPinnedSet { stream });
            }
            stream.pinned_at = pinned.then_some(now);
            stream.updated_at = now;
            db::update_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::StreamPinnedChanged { pinned },
                ),
            )?;
            Ok(ActionOutcome::StreamPinnedSet { stream })
        })
    }

    fn set_stream_kind(
        &self,
        id: ActionId,
        stream_id: StreamId,
        kind: crate::domain::StreamKind,
    ) -> Result<ActionOutcome, CoreError> {
        use crate::domain::StreamKind;
        // Counted outside the transaction: they run git.
        let (commits, uncommitted) = if kind == StreamKind::Issue {
            (
                self.commits_ahead_of_base(stream_id)?,
                self.inspect_environment(stream_id)?
                    .and_then(|inspection| inspection.changed_paths)
                    .unwrap_or(0),
            )
        } else {
            (0, 0)
        };
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            if stream.kind == kind {
                return Ok(ActionOutcome::StreamKindSet { stream });
            }
            if kind == StreamKind::Issue {
                // Work that ships, or is being built, belongs to a Delivery stream.
                let refusal = if pull_store::for_stream(tx, stream_id)?.is_some() {
                    Some("has a pull request".to_owned())
                } else if commits > 0 {
                    Some(if commits == 1 {
                        "has 1 commit ahead of its base".to_owned()
                    } else {
                        format!("has {commits} commits ahead of its base")
                    })
                } else if uncommitted > 0 {
                    Some("has uncommitted changes".to_owned())
                } else if Self::building_now(tx, stream_id)? {
                    Some("is building right now".to_owned())
                } else {
                    None
                };
                if let Some(why) = refusal {
                    return Err(CoreError::Conflict {
                        message: format!(
                            "This stream {why}, so it stays a Delivery stream. Create an Issue stream to plan instead."
                        ),
                        stream_id: Some(stream_id),
                        repository_id: stream.repository_id,
                    });
                }
            }
            let from = std::mem::replace(&mut stream.kind, kind);
            stream.updated_at = self.now();
            db::update_stream(tx, &stream)?;
            if kind == StreamKind::Issue {
                // An Issue plans: it goes back to Planning if it had left.
                let _moved = crate::workflows::attached::return_to_planning(
                    tx,
                    stream_id,
                    Some(id),
                    stream.updated_at,
                )?;
                if crate::stream_workflow::stored_decision(tx, stream_id)?
                    .is_none_or(|stage| stage != crate::stream_workflow::StreamWorkflowStage::Planning)
                {
                    self.record_workflow_decision(
                        tx,
                        id,
                        &stream,
                        crate::stream_workflow::StreamWorkflowStage::Planning,
                    )?;
                }
            }
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::StreamKindChanged { from, to: kind },
                ),
            )?;
            Ok(ActionOutcome::StreamKindSet { stream })
        })
    }

    /// Turns an Issue stream that took on work to ship, such as a linked issue
    /// or a pull request, into a Delivery stream. Changes nothing on one that
    /// already is.
    pub(crate) fn make_delivery(
        &self,
        tx: &Connection,
        id: ActionId,
        stream: &mut Stream,
    ) -> Result<(), CoreError> {
        let to = crate::domain::StreamKind::Delivery;
        let from = std::mem::replace(&mut stream.kind, to);
        if from == to {
            return Ok(());
        }
        stream.updated_at = self.now();
        db::update_stream(tx, stream)?;
        db::insert_event(
            tx,
            &self.event(
                id,
                Some(stream.id),
                stream.repository_id,
                EventPayload::StreamKindChanged { from, to },
            ),
        )
    }

    /// Whether a workflow step is starting or running, or a session other than
    /// Plan's is working in the stream's environment. Either may be building.
    fn building_now(tx: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
        use crate::workflows::attached::{self, StreamRunState};
        if attached::active(tx, stream_id)?.is_some_and(|run| {
            matches!(run.state(), StreamRunState::Ready | StreamRunState::Running)
        }) {
            return Ok(true);
        }
        let Some(environment) = db::environment_for_stream(tx, stream_id)? else {
            return Ok(false);
        };
        let mut except = None;
        while let Some(session) =
            crate::sessions::store::active_session_in_environment(tx, environment.id, except)?
        {
            if !attached::is_planning_session(tx, stream_id, session.id)? {
                return Ok(true);
            }
            // At most one Plan session per run; look past it once.
            if except.is_some() {
                break;
            }
            except = Some(session.id);
        }
        Ok(false)
    }

    /// Commits on the stream's branch since its worktree was made, counted
    /// from the clone so a retired worktree still counts. Zero without one.
    fn commits_ahead_of_base(&self, stream_id: StreamId) -> Result<u32, CoreError> {
        let (environment, repository) = {
            let conn = self.lock()?;
            let Some(environment) = db::environment_for_stream(&conn, stream_id)? else {
                return Ok(0);
            };
            let repository = environment
                .repository_id
                .map(|repository_id| db::load_repository(&conn, repository_id))
                .transpose()?
                .flatten();
            (environment, repository)
        };
        let Some(repository) =
            repository.filter(|_| environment.kind != crate::domain::EnvironmentKind::Standalone)
        else {
            return Ok(0);
        };
        let git = self.git()?;
        let clone = Path::new(&repository.clone_path);
        if !clone.exists() || !git.branch_exists(clone, &environment.branch)? {
            return Ok(0);
        }
        let base_commit = crate::tools::git::check_ref_arg(&environment.base_commit, "commit")?;
        let branch_name = crate::tools::git::check_branch_arg(&environment.branch)?;
        let range = format!("{base_commit}..refs/heads/{branch_name}");
        Ok(git.count_commits(clone, &["--end-of-options", &range, "--"])?)
    }

    fn set_attention(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        change: AttentionChange,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let (attention, snoozed_until, scope, reason) = match change {
            AttentionChange::Active => (Attention::Active, None, None, None),
            AttentionChange::Done => (Attention::Done, None, None, Some(ClosureReason::Resolved)),
            AttentionChange::Cancelled => {
                (Attention::Done, None, None, Some(ClosureReason::Cancelled))
            }
            AttentionChange::Snoozed { until, scope } => {
                if until.is_some_and(|until| until <= now) {
                    return Err(CoreError::invalid("A snooze must end in the future."));
                }
                (Attention::Snoozed, until, scope, None)
            }
        };
        // Hold the same per-stream claim as preview start/stop until closing
        // commits, so another start cannot slip in after cleanup.
        let _preview_claim = (attention == Attention::Done)
            .then(|| self.claim_preview_operation(stream_id, None))
            .transpose()?;
        let mut interrupted = Vec::new();
        if attention == Attention::Done {
            {
                let mut conn = self.lock()?;
                let tx = conn.transaction()?;
                if db::require_stream(&tx, stream_id)?.attention != Attention::Done {
                    Self::check_for_closing(&tx, actor, stream_id)?;
                }
            }
            let keep = self.closing_exemptions(actor, stream_id)?;
            interrupted = self.stop_stream_processes(id, stream_id, &keep)?;
        }
        let outcome = self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            let from = stream.attention;
            if attention == Attention::Done && from != Attention::Done {
                Self::check_for_closing(tx, actor, stream_id)?;
            }
            // Closing a done stream again only records a different reason;
            // an unknown historical reason is left alone by a plain Done.
            let recorded = stream.closure.as_ref().and_then(|c| c.reason);
            let closure_changed = from == Attention::Done
                && attention == Attention::Done
                && recorded != reason
                && !(recorded.is_none() && reason == Some(ClosureReason::Resolved));
            if attention == Attention::Active {
                self.wake_explicitly(tx, id, &mut stream, now)?;
            } else if from != attention || attention == Attention::Snoozed || closure_changed {
                // A snooze always starts over: new activity is measured from now.
                let scope = match (attention, scope) {
                    (Attention::Snoozed, Some(scope)) => Some(scope),
                    (Attention::Snoozed, None) => Some(default_snooze_scope(tx, stream_id)?),
                    _ => None,
                };
                stream.attention = attention;
                stream.snoozed_until = snoozed_until;
                stream.snoozed_at = (attention == Attention::Snoozed).then_some(now);
                stream.snooze_scope = scope;
                // A snooze is newer than a wake in the same millisecond.
                if attention == Attention::Snoozed {
                    stream.woken_at = stream.woken_at.map(|woken| woken.min(now.plus_millis(-1)));
                }
                // A reason-only change keeps when the stream closed: what
                // closing settled, and what came after it, stay as they were.
                let closed_at = stream
                    .closure
                    .as_ref()
                    .filter(|_| closure_changed)
                    .map_or(now, |closure| closure.closed_at);
                stream.closure = (attention == Attention::Done).then(|| StreamClosure {
                    reason,
                    closed_at,
                    closed_by: Some(actor.kind()),
                });
                stream.updated_at = now;
                db::update_stream(tx, &stream)?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream.id),
                        stream.repository_id,
                        EventPayload::AttentionChanged {
                            from,
                            to: attention,
                            snoozed_until,
                            scope,
                        },
                    ),
                )?;
            }
            if from != Attention::Done && attention == Attention::Done {
                crate::workflows::attached::end_for_closed_stream(tx, Some(id), stream.id, now)?;
                crate::sessions::watches::cancel_for_closed_stream(tx, stream.id, id, now)?;
            }
            if from == Attention::Done && attention != Attention::Done {
                self.reopen_work_ancestors(tx, id, &stream)?;
                crate::workflows::attached::resume_after_reopen(tx, Some(id), &stream, now)?;
            }
            Ok(ActionOutcome::AttentionSet { stream })
        })?;
        if attention == Attention::Done {
            self.evict_git_observation(stream_id);
            // The close stands; a session that fails to end now is retried
            // by the runner.
            if let Err(error) = self.end_after_close(id, &interrupted) {
                tracing::warn!(%stream_id, %error, "could not end a closed stream's session");
            }
        }
        Ok(outcome)
    }
}

/// Without a chosen scope, a stream with a PR snoozes alone, so its stack
/// stays in view; any other stream snoozes its branch.
fn default_snooze_scope(
    tx: &Transaction<'_>,
    stream_id: StreamId,
) -> Result<SnoozeScope, CoreError> {
    Ok(if db::stream_has_pull_request(tx, stream_id)? {
        SnoozeScope::Stream
    } else {
        SnoozeScope::Branch
    })
}

impl Core {
    /// Waking ends this stream's own snooze and any snooze it inherits; an
    /// ancestor's snooze still defers the rest of its branch. Waking a stream
    /// that is active changes nothing.
    fn wake_explicitly(
        &self,
        tx: &Transaction<'_>,
        id: ActionId,
        stream: &mut Stream,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let from = stream.attention;
        let snoozes = crate::snooze::load_tree(tx, now, stream.id)?;
        let shown = crate::snooze::effective_attention(stream, snoozes.get(&stream.id));
        if from == Attention::Active && shown == Attention::Active {
            return Ok(());
        }
        stream.attention = Attention::Active;
        stream.snoozed_until = None;
        stream.snoozed_at = None;
        stream.snooze_scope = None;
        stream.closure = None;
        stream.woken_at = Some(now);
        stream.updated_at = now;
        db::update_stream(tx, stream)?;
        db::insert_event(
            tx,
            &self.event(
                id,
                Some(stream.id),
                stream.repository_id,
                EventPayload::AttentionChanged {
                    from: if from == Attention::Active {
                        shown
                    } else {
                        from
                    },
                    to: Attention::Active,
                    snoozed_until: None,
                    scope: None,
                },
            ),
        )?;
        Ok(())
    }
}

impl Core {
    /// Refuses closing while required sub-streams are open. Closing stops the
    /// stream's sessions, whoever closes it, so they don't hold it open. The
    /// one exception is an agent closing its own stream while it is itself
    /// waiting for an answer.
    fn check_for_closing(
        tx: &Transaction<'_>,
        actor: Actor,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        let caller = match actor {
            Actor::Agent { session_id } => Some(session_id),
            Actor::Human
            | Actor::Hook
            | Actor::Sync
            | Actor::Automation
            | Actor::External { .. }
            | Actor::Source { .. } => None,
        };
        // `completion_blockers` already drops the caller's own working
        // blocker, so a caller's session left here is waiting for an answer.
        let blocker = crate::lifecycle::completion_blockers(tx, stream_id, caller)?
            .into_iter()
            .find(|blocker| match blocker.session_id() {
                None => true,
                Some(session) => Some(session) == caller,
            });
        if let Some(blocker) = blocker {
            return Err(CoreError::invalid(blocker.message()));
        }
        Ok(())
    }

    fn link_source(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        input: SourceInput,
    ) -> Result<ActionOutcome, CoreError> {
        let source = self.fetch_source(input)?;
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            if db::stream_links_source(tx, stream_id, &source)? {
                return Err(CoreError::Conflict {
                    message: format!("This stream already links {}.", source.reference()),
                    stream_id: Some(stream_id),
                    repository_id: stream.repository_id,
                });
            }
            stream.updated_at = self.now();
            db::update_stream(tx, &stream)?;
            // Agents and automations choose a repository with their own move.
            if actor == Actor::Human {
                self.follow_first_issue(tx, id, &mut stream, &source)?;
            }
            // A linked issue is already written; the stream delivers it.
            self.make_delivery(tx, id, &mut stream)?;
            let link = self.insert_link(tx, id, &stream, source, LinkRole::Related)?;
            Ok(ActionOutcome::SourceLinked {
                stream,
                link: Box::new(link),
            })
        })
    }

    fn unlink_source(
        &self,
        id: ActionId,
        stream_id: StreamId,
        link_id: LinkId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut stream = db::require_stream(tx, stream_id)?;
            let link = db::load_link(tx, link_id)?
                .filter(|link| link.stream_id == stream_id)
                .ok_or_else(|| CoreError::not_found("Link", &link_id))?;
            db::delete_link(tx, link_id)?;
            stream.updated_at = self.now();
            db::update_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::SourceUnlinked {
                        external_id: link.source.external_id(),
                        url: link.source.url().to_owned(),
                    },
                ),
            )?;
            Ok(ActionOutcome::SourceUnlinked {
                stream,
                link: Box::new(link),
            })
        })
    }

    fn refresh_source_with(
        &self,
        id: ActionId,
        stream_id: StreamId,
        link_id: LinkId,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        let link = db::load_link(&*self.lock()?, link_id)?
            .filter(|link| link.stream_id == stream_id)
            .ok_or_else(|| CoreError::not_found("Link", &link_id))?;
        let source = match (&link.source, observation) {
            (LinkedSource::GithubIssue { issue, .. }, Some(CoreObservation::Issue(snapshot))) => {
                LinkedSource::GithubIssue {
                    issue: issue.clone(),
                    snapshot: *snapshot,
                }
            }
            (LinkedSource::GithubIssue { issue, .. }, _) => {
                self.fetch_source(SourceInput::GithubIssue {
                    issue: issue.clone(),
                })?
            }
            (LinkedSource::LinearIssue { issue, .. }, _) => {
                self.fetch_source(SourceInput::LinearIssue {
                    id: issue.id.clone(),
                })?
            }
        };
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let link = StreamLink { source, ..link };
            db::update_link_source(tx, &link)?;
            Ok(ActionOutcome::SourceRefreshed {
                stream,
                link: Box::new(link),
            })
        })
    }

    fn set_comment_state(
        &self,
        id: ActionId,
        stream_id: StreamId,
        link_id: LinkId,
        comment_id: &str,
        change: crate::actions::CommentChange,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let link = db::load_link(tx, link_id)?
                .filter(|link| link.stream_id == stream_id)
                .ok_or_else(|| CoreError::not_found("Link", &link_id))?;
            let LinkedSource::GithubIssue { snapshot, .. } = &link.source else {
                return Err(CoreError::invalid(
                    "Only GitHub issue comments can be marked.",
                ));
            };
            if !snapshot
                .comments
                .iter()
                .any(|comment| comment.id.as_deref() == Some(comment_id))
            {
                return Err(CoreError::not_found("Comment", &comment_id));
            }
            let mut state = db::load_comment_state(tx, link_id, comment_id)?.unwrap_or(
                crate::domain::CommentState {
                    link_id,
                    comment_id: comment_id.to_owned(),
                    viewed_at: None,
                    snoozed: false,
                    snoozed_until: None,
                    snoozed_at: None,
                    done_at: None,
                },
            );
            match change {
                crate::actions::CommentChange::Viewed => {
                    state.viewed_at = state.viewed_at.or(Some(now));
                }
                crate::actions::CommentChange::Snoozed { until } => {
                    state.snoozed = true;
                    state.snoozed_until = until;
                    state.snoozed_at = Some(now);
                }
                crate::actions::CommentChange::Active => {
                    state.snoozed = false;
                    state.snoozed_until = None;
                    state.snoozed_at = None;
                    state.done_at = None;
                }
                crate::actions::CommentChange::Done => {
                    state.snoozed = false;
                    state.snoozed_until = None;
                    state.snoozed_at = None;
                    state.done_at = Some(now);
                }
            }
            db::save_comment_state(tx, &state, now)?;
            Ok(ActionOutcome::CommentStateSet { stream, state })
        })
    }

    /// Dismisses a comment on the stream's pull request that waits for an
    /// answer, or brings it back. Only comments GitHub reported can be marked.
    fn set_pull_request_comment_state(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: u32,
        comment_id: &str,
        dismissed: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let pull = pull_store::for_streams(tx, &[stream_id])?
                .into_iter()
                .find(|pull| pull.snapshot.number == number)
                .ok_or_else(|| CoreError::not_found("Pull request", &number))?;
            let snapshot = &pull.snapshot;
            let known = snapshot
                .timeline
                .iter()
                .any(|item| item.id.as_deref() == Some(comment_id))
                || snapshot
                    .review_threads
                    .iter()
                    .flat_map(|thread| &thread.thread_comments)
                    .any(|comment| comment.id == comment_id);
            if !known {
                return Err(CoreError::not_found("Comment", &comment_id));
            }
            let _rows = tx.execute(
                "INSERT INTO pull_request_comment_states (stream_id, number, comment_id, dismissed_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (stream_id, number, comment_id)
                 DO UPDATE SET dismissed_at = excluded.dismissed_at, updated_at = excluded.updated_at",
                rusqlite::params![stream_id, number, comment_id, dismissed.then_some(now), now],
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::PullRequestCommentStateChanged {
                        number,
                        comment_id: comment_id.to_owned(),
                        dismissed,
                    },
                ),
            )?;
            Ok(ActionOutcome::PullRequestCommentStateSet {
                stream,
                number,
                comment_id: comment_id.to_owned(),
                dismissed,
            })
        })
    }

    /// Fetches the facts for a source. The core always fetches them itself so
    /// no actor can attach invented details.
    fn fetch_source(&self, input: SourceInput) -> Result<LinkedSource, CoreError> {
        match input {
            SourceInput::GithubIssue { issue } => {
                let snapshot = self.deps.github.fetch_issue(&issue, self.now())?;
                Ok(LinkedSource::GithubIssue { issue, snapshot })
            }
            SourceInput::LinearIssue { .. } => {
                Err(crate::tools::github::SourceError::LinearHandoffOnly.into())
            }
        }
    }

    fn insert_link(
        &self,
        tx: &Transaction<'_>,
        id: ActionId,
        stream: &Stream,
        source: LinkedSource,
        role: LinkRole,
    ) -> Result<StreamLink, CoreError> {
        let payload = EventPayload::SourceLinked {
            external_id: source.external_id(),
            url: source.url().to_owned(),
        };
        let link = StreamLink {
            id: LinkId::generate(),
            stream_id: stream.id,
            role,
            source,
            created_at: self.now(),
        };
        db::insert_link(tx, &link)?;
        db::insert_event(
            tx,
            &self.event(id, Some(stream.id), stream.repository_id, payload),
        )?;
        Ok(link)
    }
}

pub(crate) fn validate_title(title: &str) -> Result<String, CoreError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(CoreError::invalid("A stream needs a title."));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(CoreError::invalid(format!(
            "Titles are limited to {MAX_TITLE_CHARS} characters."
        )));
    }
    Ok(title.to_owned())
}

/// Persists terminal exits and running terminals' scrollback in the background.
struct Persister {
    conn: SharedConnection,
    terminals: Arc<TerminalManager>,
    clock: Arc<dyn Clock>,
    on_change: Option<ChangeNotifier>,
}

impl Persister {
    fn run(&self, exits: &Receiver<TerminalMessage>) {
        loop {
            match exits.recv_timeout(SCROLLBACK_FLUSH_INTERVAL) {
                Ok(TerminalMessage::Exited(exit)) => {
                    if let Err(error) = self.record_exit(&exit) {
                        tracing::error!(id = %exit.id, %error, "could not record a terminal exit");
                    }
                }
                Ok(TerminalMessage::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Err(error) = self.flush_scrollback() {
                tracing::error!(%error, "could not save terminal scrollback");
            }
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, CoreError> {
        self.conn
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)
    }

    fn record_exit(&self, exit: &TerminalExit) -> Result<(), CoreError> {
        // A setup terminal has no record to end, but the interface still needs to hear it ended.
        if let Some(stream_id) = exit.stream_id {
            self.end_terminal(exit, stream_id)?;
        }
        if let Some(notify) = &self.on_change {
            (notify.0)();
        }
        Ok(())
    }

    fn end_terminal(&self, exit: &TerminalExit, stream_id: StreamId) -> Result<(), CoreError> {
        let now = self.clock.now();
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let recorded = db::end_terminal(
                &tx,
                exit.id,
                &db::TerminalEnd {
                    at: now,
                    code: exit.code,
                    reason: exit.reason,
                    scrollback: &exit.scrollback,
                },
            )?;
            let _discovered = crate::previews::observe_target(&tx, exit.id, &exit.scrollback, now)?;
            // A close through the action interface already recorded its own event.
            if recorded && exit.reason == TerminalEndReason::Exited {
                let repository_id =
                    db::load_stream(&tx, stream_id)?.and_then(|stream| stream.repository_id);
                db::insert_event(
                    &tx,
                    &Event {
                        id: EventId::generate(),
                        stream_id: Some(stream_id),
                        repository_id,
                        action_id: None,
                        payload: EventPayload::TerminalExited {
                            terminal_id: exit.id,
                            exit_code: exit.code,
                        },
                        occurred_at: now,
                    },
                )?;
            }
            tx.commit()?;
        }
        Ok(())
    }

    fn flush_scrollback(&self) -> Result<(), CoreError> {
        let dirty = self.terminals.take_dirty_scrollback()?;
        if dirty.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut discovered = false;
        for (id, scrollback) in dirty {
            db::save_terminal_scrollback(&tx, id, &scrollback)?;
            discovered |= crate::previews::observe_target(&tx, id, &scrollback, self.clock.now())?;
        }
        tx.commit()?;
        drop(conn);
        if discovered && let Some(notify) = &self.on_change {
            (notify.0)();
        }
        Ok(())
    }
}

fn repository_removal_blocker_message(
    open_streams: usize,
    routines: &[String],
    workflows: &[String],
) -> String {
    let mut parts = Vec::new();
    if open_streams > 0 {
        parts.push(if open_streams == 1 {
            "1 open stream".to_owned()
        } else {
            format!("{open_streams} open streams")
        });
    }
    match routines {
        [] => {}
        [only] => parts.push(format!("1 routine ({only})")),
        many => parts.push(format!("{} routines ({})", many.len(), many.join(", "))),
    }
    match workflows {
        [] => {}
        [only] => parts.push(format!("1 workflow ({only})")),
        many => parts.push(format!("{} workflows ({})", many.len(), many.join(", "))),
    }
    let summary = match parts.as_slice() {
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second}, and {third}"),
        _ => String::new(),
    };
    let mut actions = Vec::new();
    if open_streams > 0 {
        actions.push("archive or move open streams");
    }
    if !routines.is_empty() {
        actions.push("archive or edit routines");
    }
    if !workflows.is_empty() {
        actions.push("archive or edit workflows");
    }
    let guidance = match actions.as_slice() {
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} and {second}"),
        [first, second, third] => format!("{first}, {second}, and {third}"),
        _ => String::new(),
    };
    let mut guidance_chars = guidance.chars();
    let guidance_cap = guidance_chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), guidance_chars.as_str())
    });
    format!("This repository still has {summary}. {guidance_cap} before removing the repository.")
}
