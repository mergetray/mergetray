//! A repository's servers, and running them in a stream for Design.
//!
//! A repository has a list of named servers: shell commands that serve a web
//! page from a worktree, or run an app in an iOS Simulator and say which one
//! (`MERGETRAY_PREVIEW_SIMULATOR=<udid>`; see `crate::simulator`). A person starts any of them in a stream terminal, and
//! several can run in one stream at once. Resource ownership and the
//! discovered URL survive launcher exit and app restart until teardown
//! succeeds. Browser navigation is independent of these resources.
//!
//! When none is configured, a setup session can discover them and save them
//! through `save_preview_command`, without starting any.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor};
use crate::design_progress::DesignWorkKind;
use crate::domain::{Attention, Repository, TerminalEndReason, TerminalSession};
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, EventId, RepositoryId, ServerId, SessionId, StreamId, TerminalId};
use crate::sessions::{Session, SessionLaunch, SessionProvider};
use crate::time::Timestamp;
use crate::tools::process::Invocation;

/// How long marking a stream done waits for its preview to stop.
const STOP_WAIT: Duration = Duration::from_secs(3);
/// What a single saved command is called when nothing names it.
const DEFAULT_SERVER_NAME: &str = "Preview";

/// One of a repository's servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryServer {
    pub id: ServerId,
    pub name: String,
    /// Run from the worktree root; serves the page.
    pub command: String,
    /// Cleans up resources the command started, in the worktree.
    pub teardown_command: String,
    /// Default browser address; empty to infer it from the command's output.
    pub url: String,
}

/// A server as a person or setup agent describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerSpec {
    /// The saved server this edits. Without one, a server with the same name is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub id: Option<ServerId>,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub teardown_command: String,
    #[serde(default)]
    pub url: String,
}

/// What preview setup found for a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PreviewSetup {
    /// One shell command, run from the worktree root, that serves it. Saved
    /// as the repository's only server.
    Command {
        command: String,
        #[serde(default)]
        teardown_command: String,
    },
    /// Every independently runnable web page, each with its own command.
    Servers { servers: Vec<ServerSpec> },
    /// Why it can't be served as a web page.
    Unavailable { reason: String },
}

/// Where working out a repository's servers stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PreviewSetupState {
    /// The stream has no repository, or its repository has no servers.
    NotConfigured,
    /// An agent is working out how to serve a repository that has no servers yet.
    SettingUp {
        session_id: SessionId,
        stream_id: StreamId,
    },
    /// Setup found no way to serve the repository as a web page.
    Unavailable { reason: String },
    /// The repository has servers, which can start even while an agent works
    /// them out again.
    Ready {
        #[serde(default)]
        rediscovering: Option<SetupSession>,
    },
}

/// A setup session working out a repository's servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SetupSession {
    pub session_id: SessionId,
    pub stream_id: StreamId,
}

/// One server in a stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ServerState {
    /// Nothing is serving it. `terminal_id` is the last one that did.
    Stopped { terminal_id: Option<TerminalId> },
    /// The launcher ended or cleanup failed; ownership remains until stopped.
    CleanupRequired {
        terminal_id: Option<TerminalId>,
        detail: String,
        teardown_command: String,
    },
    /// The command is running but hasn't printed a local address yet.
    Starting { terminal_id: TerminalId },
    Running {
        terminal_id: TerminalId,
        target: PreviewTarget,
    },
}

/// What a running server shows in Design.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PreviewTarget {
    /// A web page, at the address the command printed.
    Url { url: String },
    /// An app in the iOS Simulator with this device id.
    Simulator { udid: String },
}

/// A server and its state in one stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerPreview {
    pub server: RepositoryServer,
    /// Removed from the repository; listed only until this stream stops it.
    pub archived: bool,
    pub state: ServerState,
}

/// A stream's servers, as the Design tab shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamPreviews {
    pub setup: PreviewSetupState,
    pub servers: Vec<ServerPreview>,
}

#[derive(Debug)]
struct Served {
    terminal_id: TerminalId,
    target: Option<PreviewTarget>,
}

#[derive(Debug)]
struct OwnedPreview {
    server_id: ServerId,
    terminal_id: TerminalId,
    cwd: String,
    branch: String,
    teardown_command: String,
    cleanup_error: String,
    url: String,
    simulator: String,
}

#[derive(Debug, Clone, Copy)]
struct Setup {
    session_id: SessionId,
    /// It saved what it found; the session may still be finishing.
    saved: bool,
}

#[derive(Debug, Default)]
struct Registry {
    served: HashMap<(StreamId, ServerId), Served>,
    /// Operations in progress: on one server, or on every server of a stream.
    claimed: HashSet<(StreamId, Option<ServerId>)>,
    /// The latest setup session for each repository, this run.
    setups: HashMap<RepositoryId, Setup>,
    /// Sessions writing a stream's design system, this run: when one stops
    /// working, the stream's servers restart to serve what it wrote.
    designing: HashMap<SessionId, StreamId>,
    /// The latest design-system session for each stream, this run, and
    /// what it does: the canvas shows its progress.
    design_latest: HashMap<StreamId, (SessionId, DesignWorkKind)>,
}

/// A stream's latest design-system session, as the canvas follows it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DesignWork {
    pub session_id: SessionId,
    pub kind: DesignWorkKind,
    /// The stream's servers are yet to restart for it.
    pub restart_pending: bool,
}

/// Which terminal serves each stream's servers.
#[derive(Debug, Default)]
pub(crate) struct Previews(Mutex<Registry>);

impl Previews {
    fn lock(&self) -> Result<MutexGuard<'_, Registry>, CoreError> {
        self.0.lock().map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

/// Releases a claim, recording the terminal if a server started.
pub(crate) struct PreviewClaim<'a> {
    previews: &'a Previews,
    key: (StreamId, Option<ServerId>),
}

impl PreviewClaim<'_> {
    pub(crate) fn started(self, terminal_id: TerminalId) -> Result<(), CoreError> {
        if let (stream_id, Some(server_id)) = self.key {
            let _previous = self.previews.lock()?.served.insert(
                (stream_id, server_id),
                Served {
                    terminal_id,
                    target: None,
                },
            );
        }
        Ok(())
    }
}

impl Drop for PreviewClaim<'_> {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.previews.lock() {
            let _released = registry.claimed.remove(&self.key);
        }
    }
}

impl Core {
    /// The stream's servers and, once each printed one, its address.
    pub fn stream_previews(&self, stream_id: StreamId) -> Result<StreamPreviews, CoreError> {
        let (repository, mut listed) = {
            let conn = self.lock()?;
            let repository = crate::db::require_stream(&conn, stream_id)?
                .repository_id
                .map(|id| crate::db::require_repository(&conn, id))
                .transpose()?;
            let servers = match &repository {
                Some(repository) => repository_servers(&conn, repository.id)?,
                None => Vec::new(),
            };
            (repository, servers)
        };
        let owned = self.owned_previews(stream_id, None)?;
        let mut archived = Vec::new();
        for preview in &owned {
            if !listed.iter().any(|server| server.id == preview.server_id) {
                archived.push(
                    load_server(&*self.lock()?, preview.server_id)?.unwrap_or_else(|| {
                        RepositoryServer {
                            id: preview.server_id,
                            name: "Removed server".to_owned(),
                            command: String::new(),
                            teardown_command: preview.teardown_command.clone(),
                            url: String::new(),
                        }
                    }),
                );
            }
        }
        let active = listed.len();
        listed.extend(archived);
        let mut servers = Vec::with_capacity(listed.len());
        for (index, server) in listed.into_iter().enumerate() {
            let state = self.server_state(
                stream_id,
                server.id,
                owned.iter().find(|preview| preview.server_id == server.id),
            )?;
            servers.push(ServerPreview {
                server,
                archived: index >= active,
                state,
            });
        }
        let setup = match repository {
            None => PreviewSetupState::NotConfigured,
            Some(repository) => {
                // What setup saved counts, even while its session is still
                // finishing. Saved servers stay startable while setup runs again.
                let working = self
                    .active_setup(repository.id)?
                    .map(|session| SetupSession {
                        session_id: session.id,
                        stream_id: session.stream_id,
                    });
                if active > 0 {
                    PreviewSetupState::Ready {
                        rediscovering: working,
                    }
                } else if let Some(session) = working {
                    PreviewSetupState::SettingUp {
                        session_id: session.session_id,
                        stream_id: session.stream_id,
                    }
                } else if !repository.preview_unavailable.is_empty() {
                    PreviewSetupState::Unavailable {
                        reason: repository.preview_unavailable,
                    }
                } else {
                    PreviewSetupState::NotConfigured
                }
            }
        };
        Ok(StreamPreviews { setup, servers })
    }

    fn server_state(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
        owned: Option<&OwnedPreview>,
    ) -> Result<ServerState, CoreError> {
        let key = (stream_id, server_id);
        let Some(owned) = owned else {
            let last = self
                .previews
                .lock()?
                .served
                .get(&key)
                .map(|served| served.terminal_id);
            return Ok(ServerState::Stopped { terminal_id: last });
        };
        if !owned.cleanup_error.is_empty() {
            return self.cleanup_required(owned);
        }
        let running = self.terminals.is_running(owned.terminal_id)?;
        let (target, claimed) = {
            let mut registry = self.previews.lock()?;
            let served = registry.served.entry(key).or_insert(Served {
                terminal_id: owned.terminal_id,
                target: None,
            });
            if !owned.simulator.is_empty() {
                served.target = Some(PreviewTarget::Simulator {
                    udid: owned.simulator.clone(),
                });
            } else if !owned.url.is_empty() {
                served.target = Some(PreviewTarget::Url {
                    url: owned.url.clone(),
                });
            } else if served.target.is_none()
                && let Some(output) = self.terminals.scrollback(owned.terminal_id)?
            {
                served.target = printed_target(&output).map(|(target, _explicit)| target);
            }
            let target = served.target.clone();
            (
                target,
                registry.claimed.contains(&(stream_id, Some(server_id))),
            )
        };
        if let Some(target) = target {
            return Ok(ServerState::Running {
                terminal_id: owned.terminal_id,
                target,
            });
        }
        if running || claimed {
            return Ok(ServerState::Starting {
                terminal_id: owned.terminal_id,
            });
        }
        self.cleanup_required(owned)
    }

    /// The repository's setup session, while it works and hasn't saved.
    fn active_setup(&self, repository_id: RepositoryId) -> Result<Option<Session>, CoreError> {
        let Some(setup) = self.previews.lock()?.setups.get(&repository_id).copied() else {
            return Ok(None);
        };
        if setup.saved {
            return Ok(None);
        }
        let session = crate::sessions::store::require_session(&*self.lock()?, setup.session_id)?;
        Ok((session.ended_at.is_none() && session.state.is_active()).then_some(session))
    }

    /// Whether `session_id` is a preview setup session MergeTray started.
    pub(crate) fn is_preview_setup(&self, session_id: SessionId) -> Result<bool, CoreError> {
        Ok(self
            .previews
            .lock()?
            .setups
            .values()
            .any(|setup| setup.session_id == session_id))
    }

    pub(crate) fn register_preview_setup(
        &self,
        repository_id: RepositoryId,
        session_id: SessionId,
    ) -> Result<(), CoreError> {
        let _previous = self.previews.lock()?.setups.insert(
            repository_id,
            Setup {
                session_id,
                saved: false,
            },
        );
        Ok(())
    }

    pub(crate) fn clear_preview_setup(&self, repository_id: RepositoryId, session_id: SessionId) {
        if let Ok(mut previews) = self.previews.lock()
            && previews
                .setups
                .get(&repository_id)
                .is_some_and(|setup| setup.session_id == session_id)
        {
            let _removed = previews.setups.remove(&repository_id);
        }
    }

    /// Starts an agent session that works out how to serve the stream's
    /// repository and saves it with `save_preview_command`.
    pub(crate) fn set_up_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
    ) -> Result<ActionOutcome, CoreError> {
        let provider = match provider {
            Some(provider) => provider,
            None => crate::settings::default_agent(&*self.lock()?)?,
        };
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "Setting up a preview needs a repository.")?;
        self.refuse_second_setup(repository.id, Some(stream_id))?;
        let default_approval = crate::settings::default_approval_level(&*self.lock()?, provider)?;
        let approval_level = Some(match default_approval {
            Some(level) if !level.is_full_access() => level,
            _ => crate::sessions::ApprovalLevel::default_for(provider),
        });
        let servers = repository_servers(&*self.lock()?, repository.id)?;
        let prompt = setup_prompt(&repository, &servers);
        self.start_session(
            id,
            &SessionLaunch {
                approval_level,
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model: None,
                effort: None,
                task: None,
                execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                preview_setup: true,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Chat,
                spoken: false,
            },
        )
    }

    fn refuse_second_setup(
        &self,
        repository_id: RepositoryId,
        stream_id: Option<StreamId>,
    ) -> Result<(), CoreError> {
        if self.active_setup(repository_id)?.is_some() {
            return Err(CoreError::Conflict {
                message: "An agent is already working out this repository's servers.".to_owned(),
                stream_id,
                repository_id: Some(repository_id),
            });
        }
        Ok(())
    }

    /// Works out a repository's servers again, in a new stream of its own.
    pub(crate) fn rediscover_preview_servers(
        &self,
        id: ActionId,
        actor: Actor,
        repository_id: RepositoryId,
        provider: Option<SessionProvider>,
    ) -> Result<ActionOutcome, CoreError> {
        let repository = crate::db::require_repository(&*self.lock()?, repository_id)?;
        self.refuse_second_setup(repository_id, None)?;
        let provider = match provider {
            Some(provider) => provider,
            None => crate::settings::default_agent(&*self.lock()?)?,
        };
        let created = self.create_stream_for(
            id,
            actor,
            &format!("Discover servers for {repository}"),
            repository_id,
        )?;
        let ActionOutcome::StreamCreated { stream } = created else {
            return Err(CoreError::invalid(
                "Creating the stream returned no stream.",
            ));
        };
        self.set_up_preview(id, stream.id, Some(provider))
            .inspect_err(|_failed| {
                // Setup never started, so the stream made for it would sit
                // empty where no one looks. One it got further in is kept.
                if let Err(error) = self.discard_stream(id, stream.id) {
                    let stream_id = stream.id;
                    tracing::warn!(%error, %stream_id, "couldn't discard the stream made for rediscovery");
                }
            })
    }

    /// Stops the stream's servers and saves what setup found on its repository.
    pub(crate) fn save_preview_setup(
        &self,
        id: ActionId,
        stream_id: StreamId,
        setup: &PreviewSetup,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        validate_preview_setup(setup)?;
        crate::workflows::person::require(&*self.lock()?, id, "save the preview setup")?;
        let _claim = self.claim_preview_operation(stream_id, None)?;
        self.tear_down_preview(id, stream_id, None)?;
        self.commit(id, |tx| {
            self.write_preview_setup(tx, id, stream_id, repository.id, setup)
        })
    }

    /// Persists an already-approved preview setup inside the approval's transaction.
    /// The caller holds the preview claim and has already torn down any active preview.
    pub(crate) fn save_preview_setup_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        stream_id: StreamId,
        setup: &PreviewSetup,
    ) -> Result<ActionOutcome, CoreError> {
        validate_preview_setup(setup)?;
        let stream = crate::db::require_stream(tx, stream_id)?;
        let repository_id = stream
            .repository_id
            .ok_or_else(|| CoreError::invalid("This stream has no repository."))?;
        self.write_preview_setup(tx, id, stream_id, repository_id, setup)
    }

    fn write_preview_setup(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        stream_id: StreamId,
        repository_id: RepositoryId,
        setup: &PreviewSetup,
    ) -> Result<ActionOutcome, CoreError> {
        let mut repository = crate::db::require_repository(tx, repository_id)?;
        let specs = setup_servers(tx, repository_id, setup)?;
        match setup {
            PreviewSetup::Command { .. } | PreviewSetup::Servers { .. } => {
                repository.preview_unavailable.clear();
            }
            PreviewSetup::Unavailable { reason } => {
                reason
                    .trim()
                    .clone_into(&mut repository.preview_unavailable);
            }
        }
        self.write_servers(tx, repository_id, &specs, true)?;
        crate::db::update_repository_commands(tx, &repository)?;
        crate::db::insert_event(
            tx,
            &self.event(
                id,
                Some(stream_id),
                Some(repository.id),
                EventPayload::RepositoryCommandsUpdated,
            ),
        )?;
        if let Some(setup) = self.previews.lock()?.setups.get_mut(&repository_id) {
            setup.saved = true;
        }
        Ok(ActionOutcome::RepositoryCommandsSaved { repository })
    }

    /// Replaces the repository's servers, as a person edited them.
    pub(crate) fn set_repository_servers(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        servers: &[ServerSpec],
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut repository = crate::db::require_repository(tx, repository_id)?;
            self.write_servers(tx, repository_id, servers, false)?;
            if !servers.is_empty() {
                repository.preview_unavailable.clear();
                crate::db::update_repository_commands(tx, &repository)?;
            }
            crate::db::insert_event(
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

    /// Saves `specs` as the repository's servers, in order. A spec edits the
    /// saved server with its id, or else its name, so ids stay stable. A
    /// server left out is removed, or archived while a stream still owns it.
    /// `keep_urls` keeps a matched server's URL when the spec gives none.
    fn write_servers(
        &self,
        tx: &rusqlite::Transaction<'_>,
        repository_id: RepositoryId,
        specs: &[ServerSpec],
        keep_urls: bool,
    ) -> Result<(), CoreError> {
        validate_servers(specs)?;
        let now = self.now();
        let mut existing: Vec<(ServerId, String, String, bool)> = Vec::new();
        {
            let mut statement = tx.prepare(
                "SELECT id, name, url, archived_at IS NULL FROM repository_servers WHERE repository_id = ?1 ORDER BY archived_at IS NOT NULL, position",
            )?;
            for row in statement.query_map([repository_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })? {
                existing.push(row?);
            }
        }
        // Everything is archived first, so names can move between servers
        // without colliding; what the specs keep comes back below.
        let _archived = tx.execute(
            "UPDATE repository_servers SET archived_at = ?2 WHERE repository_id = ?1 AND archived_at IS NULL",
            params![repository_id, now],
        )?;
        let mut used = HashSet::new();
        for (position, spec) in (0_i64..).zip(specs) {
            let name = spec.name.trim();
            let matched = existing
                .iter()
                .find(|(id, ..)| spec.id == Some(*id) && !used.contains(id))
                .or_else(|| {
                    existing
                        .iter()
                        .find(|(id, saved, ..)| saved == name && !used.contains(id))
                });
            let url = match (spec.url.trim(), matched) {
                ("", Some((_, _, saved_url, _))) if keep_urls => saved_url.clone(),
                (url, _) => url.to_owned(),
            };
            let server_id = matched.map_or_else(ServerId::generate, |(id, ..)| *id);
            let _inserted = used.insert(server_id);
            let _rows = tx.execute(
                "INSERT INTO repository_servers (id, repository_id, name, command, teardown_command, url, position, archived_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
                 ON CONFLICT (id) DO UPDATE SET name = excluded.name, command = excluded.command,
                     teardown_command = excluded.teardown_command, url = excluded.url,
                     position = excluded.position, archived_at = NULL",
                params![
                    server_id,
                    repository_id,
                    name,
                    spec.command.trim(),
                    spec.teardown_command.trim(),
                    url,
                    position
                ],
            )?;
        }
        // Removed servers no stream owns are gone for good.
        let _deleted = tx.execute(
            "DELETE FROM repository_servers WHERE repository_id = ?1 AND archived_at IS NOT NULL
             AND id NOT IN (SELECT server_id FROM stream_previews)",
            [repository_id],
        )?;
        Ok(())
    }

    /// Proposes the setup session's finding for explicit human approval without starting anything.
    pub(crate) fn save_preview_command_tool(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        command: Option<String>,
        servers: Option<Vec<ServerSpec>>,
        unavailable_reason: Option<String>,
        teardown_command: Option<String>,
    ) -> Result<Value, CoreError> {
        let non_empty = |value: Option<String>| {
            value
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        let servers = servers.filter(|servers| !servers.is_empty());
        let command = non_empty(command);
        let teardown_command = non_empty(teardown_command);
        // Dropping it would save a server whose resources outlive Stop.
        if command.is_none() && teardown_command.is_some() {
            return Err(CoreError::invalid(
                "teardownCommand goes with command. With servers, give each server its own teardownCommand.",
            ));
        }
        let setup = match (command, servers, non_empty(unavailable_reason)) {
            (Some(command), None, None) => PreviewSetup::Command {
                command,
                teardown_command: teardown_command.unwrap_or_default(),
            },
            (None, Some(servers), None) => PreviewSetup::Servers {
                servers: servers
                    .into_iter()
                    .map(|server| ServerSpec {
                        id: None,
                        url: String::new(),
                        ..server
                    })
                    .collect(),
            },
            (None, None, Some(reason)) => PreviewSetup::Unavailable { reason },
            _ => {
                return Err(CoreError::invalid(
                    "Give exactly one of servers, command, or unavailableReason.",
                ));
            }
        };
        validate_preview_setup(&setup)?;
        let actor = Actor::Agent { session_id };
        let action = Action::SavePreviewSetup { stream_id, setup };
        match self.dispatch(actor, action.clone()) {
            Err(CoreError::WorkflowApprovalRequired(_)) => {
                let proposal = self.request_workflow_change(session_id, &action)?;
                Ok(json!({
                    "status": "approval_required",
                    "approvalId": proposal.approval_id,
                    "saved": false,
                    "running": false,
                }))
            }
            result => {
                let _saved = result?;
                Ok(json!({ "saved": true, "running": false }))
            }
        }
    }

    /// Starts one of the repository's servers in the stream.
    pub(crate) fn start_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server_id: ServerId,
        (rows, cols): (u16, u16),
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        let server = repository_servers(&*self.lock()?, repository.id)?
            .into_iter()
            .find(|server| server.id == server_id)
            .ok_or_else(|| {
                CoreError::invalid("This server isn't one of the repository's servers anymore.")
            })?;
        self.run_server(id, stream_id, &server, (rows, cols))
    }

    /// Starts the repository's first server, for actions logged before servers.
    pub(crate) fn start_first_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        repository_id: RepositoryId,
        (rows, cols): (u16, u16),
    ) -> Result<ActionOutcome, CoreError> {
        let server = repository_servers(&*self.lock()?, repository_id)?
            .into_iter()
            .next()
            .ok_or_else(|| {
                CoreError::invalid("Configure this command in repository settings first.")
            })?;
        self.run_server(id, stream_id, &server, (rows, cols))
    }

    fn run_server(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server: &RepositoryServer,
        (rows, cols): (u16, u16),
    ) -> Result<ActionOutcome, CoreError> {
        let claim = self.claim_preview(stream_id, server.id)?;
        let outcome = self.open_server_terminal(id, stream_id, rows, cols, server)?;
        if let ActionOutcome::TerminalOpened { terminal, .. } = &outcome {
            claim.started(terminal.id)?;
        }
        Ok(outcome)
    }

    /// Claims the right to start a server in the stream, refusing while it
    /// runs or is starting.
    fn claim_preview(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
    ) -> Result<PreviewClaim<'_>, CoreError> {
        let claim = self.claim_preview_operation(stream_id, Some(server_id))?;
        let stream = crate::db::require_stream(&*self.lock()?, stream_id)?;
        if stream.attention == Attention::Done {
            return Err(CoreError::invalid(
                "Reopen this stream before starting a server.",
            ));
        }
        if !self.owned_previews(stream_id, Some(server_id))?.is_empty() {
            return Err(CoreError::invalid(
                "This server is already running in this stream. Stop it before starting it again.",
            ));
        }
        Ok(claim)
    }

    /// Claims one server of the stream, or with `None` all of them.
    pub(crate) fn claim_preview_operation(
        &self,
        stream_id: StreamId,
        server_id: Option<ServerId>,
    ) -> Result<PreviewClaim<'_>, CoreError> {
        let mut registry = self.previews.lock()?;
        let busy = match server_id {
            None => registry
                .claimed
                .iter()
                .any(|(stream, _)| *stream == stream_id),
            Some(server) => {
                registry.claimed.contains(&(stream_id, None))
                    || registry.claimed.contains(&(stream_id, Some(server)))
            }
        };
        if busy {
            return Err(CoreError::Conflict {
                message: "A preview operation is already in progress.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: None,
            });
        }
        let _inserted = registry.claimed.insert((stream_id, server_id));
        Ok(PreviewClaim {
            previews: &self.previews,
            key: (stream_id, server_id),
        })
    }

    pub(crate) fn preview_in_use(&self, stream_id: StreamId) -> Result<bool, CoreError> {
        let claimed = self
            .previews
            .lock()?
            .claimed
            .iter()
            .any(|(stream, _)| *stream == stream_id);
        Ok(claimed || !self.owned_previews(stream_id, None)?.is_empty())
    }

    /// Streams with an in-flight preview start or stop claim.
    pub(crate) fn claimed_preview_streams(&self) -> Result<HashSet<StreamId>, CoreError> {
        Ok(self
            .previews
            .lock()?
            .claimed
            .iter()
            .map(|(stream, _)| *stream)
            .collect())
    }

    /// The simulator one of the stream's servers runs in, once it said so.
    pub(crate) fn preview_simulator(
        &self,
        stream_id: StreamId,
        server_id: ServerId,
    ) -> Result<String, CoreError> {
        let owned = self.owned_previews(stream_id, Some(server_id))?;
        for preview in &owned {
            if let Some(udid) = self.owned_simulator(preview)? {
                return Ok(udid);
            }
        }
        Err(CoreError::invalid(
            "This server isn't running in a simulator.",
        ))
    }

    /// The simulator a preview runs in: as saved, or as its output says
    /// before the output is saved.
    fn owned_simulator(&self, owned: &OwnedPreview) -> Result<Option<String>, CoreError> {
        if !owned.cleanup_error.is_empty() {
            return Ok(None);
        }
        if !owned.simulator.is_empty() {
            return Ok(Some(owned.simulator.clone()));
        }
        Ok(self
            .terminals
            .scrollback(owned.terminal_id)?
            .and_then(|output| printed_simulator(&output)))
    }

    /// The first of the stream's servers that runs in a simulator, and its device.
    pub(crate) fn stream_simulator(
        &self,
        stream_id: StreamId,
    ) -> Result<(ServerId, String), CoreError> {
        for owned in self.owned_previews(stream_id, None)? {
            if let Some(udid) = self.owned_simulator(&owned)? {
                return Ok((owned.server_id, udid));
            }
        }
        Err(CoreError::invalid(
            "No server is running in a simulator in this stream. Start the app's server in Design first.",
        ))
    }

    /// What the stream owns: one server's preview, or with `None` all of them.
    fn owned_previews(
        &self,
        stream_id: StreamId,
        server_id: Option<ServerId>,
    ) -> Result<Vec<OwnedPreview>, CoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare_cached(
            "SELECT p.server_id, p.terminal_id, p.cwd, p.branch, p.teardown_command, p.cleanup_error, p.url, p.simulator
             FROM stream_previews p
             LEFT JOIN repository_servers s ON s.id = p.server_id
             WHERE p.stream_id = ?1 AND (?2 IS NULL OR p.server_id = ?2)
             ORDER BY s.position, p.server_id",
        )?;
        let rows = statement.query_map(params![stream_id, server_id], |row| {
            Ok(OwnedPreview {
                server_id: row.get(0)?,
                terminal_id: row.get(1)?,
                cwd: row.get(2)?,
                branch: row.get(3)?,
                teardown_command: row.get(4)?,
                cleanup_error: row.get(5)?,
                url: row.get(6)?,
                simulator: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn cleanup_required(&self, owned: &OwnedPreview) -> Result<ServerState, CoreError> {
        Ok(ServerState::CleanupRequired {
            teardown_command: owned.teardown_command.clone(),
            terminal_id: crate::db::load_terminal(&*self.lock()?, owned.terminal_id)?.map(|t| t.id),
            detail: if owned.cleanup_error.is_empty() {
                "The start command ended. Its resources remain tracked until teardown.".to_owned()
            } else {
                owned.cleanup_error.clone()
            },
        })
    }

    /// Commit ownership before any process can create external resources.
    pub(crate) fn record_preview_start(
        &self,
        id: ActionId,
        terminal: &TerminalSession,
        branch: &str,
        server: &RepositoryServer,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let stream = crate::db::require_stream(&tx, terminal.stream_id)?;
        let _rows = tx.execute(
            "INSERT INTO stream_previews (stream_id, server_id, terminal_id, cwd, branch, teardown_command) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![terminal.stream_id, server.id, terminal.id, terminal.cwd, branch, server.teardown_command],
        )?;
        crate::db::insert_event(
            &tx,
            &self.event(
                id,
                Some(stream.id),
                stream.repository_id,
                EventPayload::PreviewStarted {
                    terminal_id: terminal.id,
                },
            ),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Stops the servers the stream runs, or one of them, and starts each
    /// again. Refused when none is running, or when the one named was removed
    /// from the repository; with every server, a removed one keeps running,
    /// since it couldn't start again. Each server restarts on its own: one
    /// that fails to stop keeps needing cleanup while the rest start again,
    /// and the first failure is returned.
    pub(crate) fn restart_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server_id: Option<ServerId>,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        let mut first_error = None;
        let stopped = {
            let _claim = self.claim_preview_operation(stream_id, server_id)?;
            // What runs now, with the claim held, so it's what teardown stops.
            let running: Vec<ServerId> = self
                .owned_previews(stream_id, server_id)?
                .into_iter()
                .map(|owned| owned.server_id)
                .collect();
            if running.is_empty() {
                return Err(CoreError::invalid(
                    "No server is running in this stream to restart.",
                ));
            }
            let current = repository_servers(&*self.lock()?, repository.id)?;
            let (startable, removed): (Vec<ServerId>, Vec<ServerId>) = running
                .into_iter()
                .partition(|running| current.iter().any(|server| server.id == *running));
            if startable.is_empty() {
                return Err(CoreError::invalid(if removed.len() == 1 {
                    "This server was removed from the repository, so it can't start again. Stop it instead."
                } else {
                    "These servers were removed from the repository, so they can't start again. Stop them instead."
                }));
            }
            let mut stopped = Vec::with_capacity(startable.len());
            for server in startable {
                match self.tear_down_preview(id, stream_id, Some(server)) {
                    Ok(()) => stopped.push(server),
                    Err(error) => {
                        let _first = first_error.get_or_insert(error);
                    }
                }
            }
            stopped
        };
        let mut outcome = None;
        for server in stopped {
            match self.start_preview(id, stream_id, server, (24, 100)) {
                Ok(started) => outcome = Some(started),
                Err(error) => {
                    let _first = first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        outcome.ok_or_else(|| CoreError::invalid("No server is running in this stream to restart."))
    }

    /// Remembers a session that writes the stream's design system. Tokens
    /// are CSS the dev server picks up itself, so their session doesn't
    /// restart it.
    pub(crate) fn register_design_work(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        kind: DesignWorkKind,
    ) -> Result<(), CoreError> {
        let mut registry = self.previews.lock()?;
        if kind != DesignWorkKind::Tokens {
            let _previous = registry.designing.insert(session_id, stream_id);
        }
        let _previous = registry.design_latest.insert(stream_id, (session_id, kind));
        Ok(())
    }

    /// The stream's latest design-system session this run, if any.
    pub(crate) fn design_work(&self, stream_id: StreamId) -> Result<Option<DesignWork>, CoreError> {
        let registry = self.previews.lock()?;
        Ok(registry
            .design_latest
            .get(&stream_id)
            .map(|&(session_id, kind)| DesignWork {
                session_id,
                kind,
                restart_pending: registry.designing.contains_key(&session_id),
            }))
    }

    /// Restarts the servers of streams whose design-system session has
    /// stopped working, once each: a running dev server can miss the files
    /// it wrote, and the Design canvas reads them from that server.
    pub(crate) fn restart_after_design_work(&self) -> Result<(), CoreError> {
        let watched: Vec<(SessionId, StreamId)> = self
            .previews
            .lock()?
            .designing
            .iter()
            .map(|(session, stream)| (*session, *stream))
            .collect();
        for (session_id, stream_id) in watched {
            let session = crate::sessions::store::load_session(&*self.lock()?, session_id)?;
            if session
                .is_some_and(|session| session.ended_at.is_none() && session.state.is_active())
            {
                continue;
            }
            // Taken, so only one pass refreshes it.
            if self
                .previews
                .lock()?
                .designing
                .remove(&session_id)
                .is_none()
            {
                continue;
            }
            // Nothing running is nothing to refresh, and no refused action to log.
            if self.owned_previews(stream_id, None)?.is_empty() {
                continue;
            }
            match self.dispatch(
                Actor::Automation,
                Action::RestartPreview {
                    stream_id,
                    server_id: None,
                },
            ) {
                Ok(_) => {}
                // Another preview operation holds the servers: still to
                // refresh, on a later pass.
                Err(CoreError::Conflict { .. }) => {
                    let _previous = self
                        .previews
                        .lock()?
                        .designing
                        .insert(session_id, stream_id);
                }
                // Logged as the action's failure.
                Err(error) => {
                    tracing::warn!(%stream_id, %error, "couldn't restart the preview after design work");
                }
            }
        }
        Ok(())
    }

    /// Stops one server in the stream, or with `None` every one it runs.
    pub(crate) fn stop_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server_id: Option<ServerId>,
        teardown_command: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let _claim = self.claim_preview_operation(stream_id, server_id)?;
        if let Some(command) = teardown_command {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let stream = crate::db::require_stream(&tx, stream_id)?;
            if tx.execute(
                "UPDATE stream_previews SET teardown_command = ?3 WHERE stream_id = ?1 AND (?2 IS NULL OR server_id = ?2)",
                params![stream_id, server_id, command.trim()],
            )? > 0
            {
                crate::db::insert_event(
                    &tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::PreviewTeardownUpdated,
                    ),
                )?;
            }
            tx.commit()?;
        }
        self.tear_down_preview(id, stream_id, server_id)?;
        self.commit(id, |tx| {
            Ok(ActionOutcome::PreviewStopped {
                stream: crate::db::require_stream(tx, stream_id)?,
            })
        })
    }

    /// Tears down one server, or with `None` all of the stream's, while
    /// holding the matching claim. Every server is tried; the first failure
    /// is returned and only failed servers keep needing cleanup.
    pub(crate) fn tear_down_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        server_id: Option<ServerId>,
    ) -> Result<(), CoreError> {
        let mut first_error = None;
        for owned in self.owned_previews(stream_id, server_id)? {
            let server = load_server(&*self.lock()?, owned.server_id)?;
            let name = server.as_ref().map_or("", |server| server.name.as_str());
            let result = self.run_preview_teardown(stream_id, name, &owned);
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let stream = crate::db::require_stream(&tx, stream_id)?;
            let payload = match &result {
                Ok(()) => {
                    let _rows = tx.execute(
                        "DELETE FROM stream_previews WHERE stream_id = ?1 AND server_id = ?2",
                        params![stream_id, owned.server_id],
                    )?;
                    EventPayload::PreviewStopped
                }
                Err(error) => {
                    let detail = error.to_string();
                    let _rows = tx.execute(
                        "UPDATE stream_previews SET cleanup_error = ?3 WHERE stream_id = ?1 AND server_id = ?2",
                        params![stream_id, owned.server_id, detail],
                    )?;
                    EventPayload::PreviewCleanupFailed { detail }
                }
            };
            crate::db::insert_event(
                &tx,
                &self.event(id, Some(stream_id), stream.repository_id, payload),
            )?;
            tx.commit()?;
            if let Err(error) = result {
                let _first = first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn run_preview_teardown(
        &self,
        stream_id: StreamId,
        server_name: &str,
        owned: &OwnedPreview,
    ) -> Result<(), CoreError> {
        if !owned.teardown_command.is_empty() {
            let path = &self.deps.tools.path_env;
            let mut invocation = Invocation::new(&self.deps.shell, path)
                .args(["-lc", &owned.teardown_command])
                .cwd(std::path::Path::new(&owned.cwd))
                .timeout(Duration::from_secs(60));
            for (key, value) in server_env(path, stream_id, &owned.branch, Some(server_name)) {
                invocation = invocation.env(key, value);
            }
            let _output = invocation.run()?;
        }
        // Teardown may itself end the launcher. Its observed exit is success,
        // including a process that exits while the stop signal is sent.
        let stopped = self
            .terminals
            .end(owned.terminal_id, TerminalEndReason::Closed);
        let deadline = Instant::now() + STOP_WAIT;
        while self.terminals.is_running(owned.terminal_id)? {
            if Instant::now() >= deadline {
                stopped?;
                return Err(CoreError::invalid(
                    "The preview process is still stopping. Try Teardown again.",
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }
}

/// The environment a stream's terminal runs with, naming the server it runs.
pub(crate) fn server_env(
    path: &str,
    stream_id: StreamId,
    branch: &str,
    server_name: Option<&str>,
) -> Vec<(&'static str, String)> {
    let mut env = crate::tools::env::child_env(path, stream_id, branch);
    if let Some(name) = server_name {
        env.push(("MERGETRAY_SERVER", name.to_owned()));
    }
    env
}

/// The repository's servers, in order.
pub(crate) fn repository_servers(
    conn: &rusqlite::Connection,
    repository_id: RepositoryId,
) -> Result<Vec<RepositoryServer>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, name, command, teardown_command, url FROM repository_servers
         WHERE repository_id = ?1 AND archived_at IS NULL ORDER BY position",
    )?;
    let rows = statement.query_map([repository_id], server_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Every repository's servers, in order.
pub(crate) fn all_repository_servers(
    conn: &rusqlite::Connection,
) -> Result<HashMap<RepositoryId, Vec<RepositoryServer>>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, name, command, teardown_command, url, repository_id FROM repository_servers
         WHERE archived_at IS NULL ORDER BY position",
    )?;
    let mut servers: HashMap<RepositoryId, Vec<RepositoryServer>> = HashMap::new();
    for row in statement.query_map([], |row| Ok((row.get(5)?, server_from_row(row)?)))? {
        let (repository_id, server) = row?;
        servers.entry(repository_id).or_default().push(server);
    }
    Ok(servers)
}

/// One server, removed or not.
fn load_server(
    conn: &rusqlite::Connection,
    server_id: ServerId,
) -> Result<Option<RepositoryServer>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id, name, command, teardown_command, url FROM repository_servers WHERE id = ?1",
            [server_id],
            server_from_row,
        )
        .optional()?)
}

fn server_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RepositoryServer> {
    Ok(RepositoryServer {
        id: row.get(0)?,
        name: row.get(1)?,
        command: row.get(2)?,
        teardown_command: row.get(3)?,
        url: row.get(4)?,
    })
}

/// The servers a setup result saves. A single command keeps the name of the
/// repository's only server, so its id stays the same.
fn setup_servers(
    conn: &rusqlite::Connection,
    repository_id: RepositoryId,
    setup: &PreviewSetup,
) -> Result<Vec<ServerSpec>, CoreError> {
    Ok(match setup {
        PreviewSetup::Command {
            command,
            teardown_command,
        } => {
            let current = repository_servers(conn, repository_id)?;
            let name = match current.as_slice() {
                [only] => only.name.clone(),
                _ => DEFAULT_SERVER_NAME.to_owned(),
            };
            vec![ServerSpec {
                id: None,
                name,
                command: command.clone(),
                teardown_command: teardown_command.clone(),
                url: String::new(),
            }]
        }
        PreviewSetup::Servers { servers } => servers.clone(),
        PreviewSetup::Unavailable { .. } => Vec::new(),
    })
}

fn validate_servers(servers: &[ServerSpec]) -> Result<(), CoreError> {
    let mut names = HashSet::new();
    for server in servers {
        let name = server.name.trim();
        if name.is_empty() {
            return Err(CoreError::invalid("Every server needs a name."));
        }
        if !names.insert(name.to_lowercase()) {
            return Err(CoreError::invalid(format!(
                "Two servers are named \"{name}\". Give each its own name."
            )));
        }
        if server.command.trim().is_empty() {
            return Err(CoreError::invalid(format!(
                "The \"{name}\" server has no command."
            )));
        }
        let url = server.url.trim();
        if !url.is_empty() && web_url(url).is_none() {
            return Err(CoreError::invalid(format!(
                "The \"{name}\" server's URL must be an http:// or https:// address."
            )));
        }
    }
    Ok(())
}

fn validate_preview_setup(setup: &PreviewSetup) -> Result<(), CoreError> {
    match setup {
        PreviewSetup::Command { command, .. } if command.trim().is_empty() => {
            Err(CoreError::invalid("The preview command is empty."))
        }
        PreviewSetup::Servers { servers } if servers.is_empty() => {
            Err(CoreError::invalid("List at least one server."))
        }
        PreviewSetup::Servers { servers } => validate_servers(servers),
        PreviewSetup::Unavailable { reason } if reason.trim().is_empty() => {
            Err(CoreError::invalid("Say why there's no preview."))
        }
        PreviewSetup::Command { .. } | PreviewSetup::Unavailable { .. } => Ok(()),
    }
}

/// What the setup agent is asked to do.
fn setup_prompt(repository: &Repository, servers: &[RepositoryServer]) -> String {
    let mut current = String::new();
    if !servers.is_empty() {
        current.push_str("\n\nThe servers saved now (keep a server's name to keep it, change what's wrong, drop what no longer runs):\n");
        for server in servers {
            let _written = write!(current, "- {}: `{}`", server.name, server.command);
            if !server.teardown_command.is_empty() {
                let _written = write!(current, " (teardown: `{}`)", server.teardown_command);
            }
            current.push('\n');
        }
    }
    format!(
        "Set up the Design tab servers for {repository}\n\n\
Work out how to serve this repository as local web previews from a fresh worktree. Don't edit tracked files, commit, push, or run the servers.\n\n\
List every independently runnable web page it has (for example a web app and a docs site), each as a server with a short name a person would recognize (\"Web app\", \"Docs\"). For each, choose one shell command (run from the worktree root) that installs missing dependencies, prefers a web-only mode over desktop/native, avoids fixed-port collisions across worktrees and with the other servers, and prints a localhost URL (or `MERGETRAY_PREVIEW_URL=<url>`). If it starts containers or background resources, also provide an idempotent `teardownCommand` scoped with `MERGETRAY_STREAM_ID`. Commands and teardowns receive `MERGETRAY_STREAM_ID`, `MERGETRAY_BRANCH`, and `MERGETRAY_SERVER` (the server's name).{current}\n\n\
{IOS_SERVERS}\n\n\
Call `save_preview_command` with `servers` to submit them for the person's approval (or `unavailableReason` if it has neither a web page nor an iOS app), then summarize your choice in one line."
    )
}

/// How the setup agent writes a server for an iOS app, which Design shows in
/// a simulator of the stream's own.
const IOS_SERVERS: &str = "If the repository is an iOS app (an Xcode project or workspace, or a Swift package with an iOS app target) and has no web mode, its server runs it in an iOS Simulator instead. Its command, in order:\n\
1. Picks a base device type (the newest available iPhone from `xcrun simctl list devicetypes`) and reuses the device named `MergeTray $MERGETRAY_STREAM_ID` (`xcrun simctl list devices -j`), or else makes it with `xcrun simctl create \"MergeTray $MERGETRAY_STREAM_ID\" <device type>`.\n\
2. Boots it (`xcrun simctl bootstatus <udid> -b`), without opening Simulator.app.\n\
3. Builds the scheme with `xcodebuild -scheme <scheme> -destination id=<udid> -derivedDataPath \"$HOME/Library/Developer/Xcode/DerivedData/MergeTray-$MERGETRAY_STREAM_ID\" CODE_SIGN_IDENTITY=- CODE_SIGNING_REQUIRED=NO build`, so streams don't share build products, nothing lands in the worktree, and no signing team is needed.\n\
4. Installs and launches the built `.app` (`xcrun simctl install <udid> <app>`, then `xcrun simctl launch <udid> <bundle id>`).\n\
5. Prints `MERGETRAY_PREVIEW_SIMULATOR=<udid>` on a line of its own, then stays running (for example `exec tail -f /dev/null`), so Stop ends it.\n\
Its `teardownCommand` shuts down and deletes that stream's device and removes that derived data folder (`xcrun simctl shutdown <udid>; xcrun simctl delete <udid>; rm -rf <folder>`), finding the device by the same name and succeeding when it's already gone. Design shows the screen in a device frame, and a person taps and types on it with AXe.";

/// Prefer an explicit `MERGETRAY_PREVIEW_URL` marker, then the first local
/// web address. Remove terminal escapes before parsing colored server output.
#[cfg(test)]
fn local_url(output: &[u8]) -> Option<String> {
    printed_address(output).map(|(url, _explicit)| url)
}

fn printed_address(output: &[u8]) -> Option<(String, bool)> {
    let text = strip_escapes(output);
    text.match_indices("MERGETRAY_PREVIEW_URL=")
        .filter_map(|(start, marker)| text.get(start + marker.len()..))
        .find_map(|address| printed_web_address(address, true).map(|url| (url, true)))
        .or_else(|| {
            text.match_indices("http")
                .filter_map(|(start, _)| text.get(start..))
                .find_map(|address| printed_web_address(address, false).map(|url| (url, false)))
        })
}

pub(crate) fn web_url(text: &str) -> Option<url::Url> {
    let url = url::Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

fn printed_web_address(text: &str, explicit: bool) -> Option<String> {
    let end = text
        .find(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>'))
        .unwrap_or(text.len());
    let address = text.get(..end)?.trim_end_matches(['.', ',', ';', ')']);
    let mut url = web_url(address)?;
    let local = match url.host()? {
        url::Host::Domain(host) => host == "localhost" || host.ends_with(".localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback() || ip.is_unspecified(),
        url::Host::Ipv6(ip) => ip.is_loopback() || ip.is_unspecified(),
    };
    if !explicit && !local {
        return None;
    }
    if matches!(url.host_str(), Some("0.0.0.0" | "[::]" | "[::1]")) {
        url.set_host(Some("localhost")).ok()?;
    }
    Some(url.into())
}

/// The simulator a server named with `MERGETRAY_PREVIEW_SIMULATOR=<udid>`,
/// as an upper-case device id. Anything that isn't a device id is ignored.
pub(crate) fn printed_simulator(output: &[u8]) -> Option<String> {
    let text = strip_escapes(output);
    text.match_indices(SIMULATOR_MARKER)
        .filter_map(|(start, marker)| text.get(start + marker.len()..))
        .find_map(|rest| {
            let id = rest.get(..36)?;
            let parsed = uuid::Uuid::try_parse(id).ok()?;
            // Only the hyphenated form simctl prints, ended by a line break or space.
            let ended = rest
                .get(36..)
                .and_then(|after| after.chars().next())
                .is_none_or(|next| next.is_whitespace() || next.is_control());
            (ended && parsed.hyphenated().to_string().eq_ignore_ascii_case(id))
                .then(|| id.to_ascii_uppercase())
        })
}

/// What the output says to show: a named simulator wins over any address.
fn printed_target(output: &[u8]) -> Option<(PreviewTarget, bool)> {
    printed_simulator(output)
        .map(|udid| (PreviewTarget::Simulator { udid }, true))
        .or_else(|| {
            printed_address(output).map(|(url, explicit)| (PreviewTarget::Url { url }, explicit))
        })
}

const SIMULATOR_MARKER: &str = "MERGETRAY_PREVIEW_SIMULATOR=";

/// Persist what a server's output says to show alongside terminal output,
/// never from a query: a simulator it names, or else its address. Explicit
/// markers can supersede an earlier best-effort localhost guess.
pub(crate) fn observe_target(
    conn: &rusqlite::Connection,
    terminal_id: TerminalId,
    output: &[u8],
    at: Timestamp,
) -> Result<bool, CoreError> {
    let simulator = match printed_simulator(output) {
        Some(udid) => observe_simulator(conn, terminal_id, &udid, at)?,
        None => false,
    };
    Ok(observe_url(conn, terminal_id, output, at)? || simulator)
}

fn observe_simulator(
    conn: &rusqlite::Connection,
    terminal_id: TerminalId,
    udid: &str,
    at: Timestamp,
) -> Result<bool, CoreError> {
    let Some(stream_id) = conn
        .query_row(
            "SELECT stream_id FROM stream_previews WHERE terminal_id = ?1 LIMIT 1",
            [terminal_id],
            |row| row.get::<_, StreamId>(0),
        )
        .optional()?
    else {
        return Ok(false);
    };
    let changed = conn.execute(
        "UPDATE stream_previews SET simulator = ?2 WHERE terminal_id = ?1 AND simulator <> ?2",
        params![terminal_id, udid],
    )? > 0;
    if changed {
        let stream = crate::db::require_stream(conn, stream_id)?;
        crate::db::insert_event(
            conn,
            &Event {
                id: EventId::generate(),
                stream_id: Some(stream_id),
                repository_id: stream.repository_id,
                action_id: None,
                payload: EventPayload::PreviewSimulatorDiscovered {
                    udid: udid.to_owned(),
                },
                occurred_at: at,
            },
        )?;
    }
    Ok(changed)
}

/// Persist URL observations alongside terminal output.
fn observe_url(
    conn: &rusqlite::Connection,
    terminal_id: TerminalId,
    output: &[u8],
    at: Timestamp,
) -> Result<bool, CoreError> {
    let Some(stream_id) = conn
        .query_row(
            "SELECT stream_id FROM stream_previews WHERE terminal_id = ?1 LIMIT 1",
            [terminal_id],
            |row| row.get::<_, StreamId>(0),
        )
        .optional()?
    else {
        return Ok(false);
    };
    let Some((url, explicit)) = printed_address(output) else {
        return Ok(false);
    };
    let changed = conn.execute("UPDATE stream_previews SET url = ?2 WHERE terminal_id = ?1 AND (url = '' OR (?3 AND url <> ?2))", params![terminal_id, url, explicit])? > 0;
    if changed {
        let stream = crate::db::require_stream(conn, stream_id)?;
        crate::db::insert_event(
            conn,
            &Event {
                id: EventId::generate(),
                stream_id: Some(stream_id),
                repository_id: stream.repository_id,
                action_id: None,
                payload: EventPayload::PreviewUrlDiscovered { url },
                occurred_at: at,
            },
        )?;
    }
    Ok(changed)
}

/// Text without ANSI escape sequences.
fn strip_escapes(bytes: &[u8]) -> String {
    let mut kept = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().copied().peekable();
    while let Some(byte) = rest.next() {
        if byte != 0x1b {
            kept.push(byte);
            continue;
        }
        match rest.next() {
            // Control sequence: parameters, then one final byte in @..~.
            Some(b'[') => {
                for next in rest.by_ref() {
                    if (0x40..=0x7e).contains(&next) {
                        break;
                    }
                }
            }
            // Operating system command: ends with BEL or ESC \.
            Some(b']') => {
                while let Some(next) = rest.next() {
                    if next == 0x07 {
                        break;
                    }
                    if next == 0x1b {
                        let _terminator = rest.next_if_eq(&b'\\');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    String::from_utf8_lossy(&kept).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{local_url, printed_simulator};

    fn url(output: &str) -> Option<String> {
        local_url(output.as_bytes())
    }

    #[test]
    fn an_explicit_preview_url_wins_and_supports_dynamic_hosts() {
        assert_eq!(
            url(
                "API http://localhost:4000/\nMERGETRAY_PREVIEW_URL=https://branch.dev.example.test/app\n"
            ),
            Some("https://branch.dev.example.test/app".to_owned())
        );
        assert_eq!(
            url("Local: http://branch-123.localhost:49173/app"),
            Some("http://branch-123.localhost:49173/app".to_owned())
        );
        assert_eq!(url("MERGETRAY_PREVIEW_URL=javascript:alert(1)"), None);
    }

    #[test]
    fn a_simulator_marker_names_a_device_id_and_nothing_else() {
        let simulator = |output: &str| printed_simulator(output.as_bytes());
        let udid = "E1039FEF-E91E-4C49-B9CE-F97853ADC18D";
        assert_eq!(
            simulator(&format!(
                "Booting…\n\x1b[1mMERGETRAY_PREVIEW_SIMULATOR={udid}\x1b[0m\n"
            )),
            Some(udid.to_owned())
        );
        assert_eq!(
            simulator(&format!(
                "MERGETRAY_PREVIEW_SIMULATOR={}",
                udid.to_lowercase()
            )),
            Some(udid.to_owned())
        );
        assert_eq!(simulator("MERGETRAY_PREVIEW_SIMULATOR=booted"), None);
        assert_eq!(
            simulator(&format!("MERGETRAY_PREVIEW_SIMULATOR={udid}; rm -rf /")),
            None
        );
        assert_eq!(
            simulator("MERGETRAY_PREVIEW_SIMULATOR=E1039FEFE91E4C49B9CEF97853ADC18D0000"),
            None
        );
    }
}
