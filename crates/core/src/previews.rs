//! Optional environment commands and URL discovery for Build and Preview.
//!
//! A person starts the repository's preview command in a stream terminal.
//! Resource ownership and the discovered URL survive launcher exit and app restart
//! until teardown succeeds. Browser navigation is independent of these resources.
//!
//! When no command is configured, a setup session can discover and save one
//! through `save_preview_command`, without starting it.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor};
use crate::domain::{Attention, Repository, TerminalEndReason, TerminalSession};
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, EventId, RepositoryId, SessionId, StreamId, TerminalId};
use crate::sessions::{Session, SessionLaunch, SessionProvider};
use crate::time::Timestamp;
use crate::tools::process::Invocation;

/// How long marking a stream done waits for its preview to stop.
const STOP_WAIT: Duration = Duration::from_secs(3);
/// What preview setup found for a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PreviewSetup {
    /// A shell command, run from the worktree root, that serves it.
    Command {
        command: String,
        #[serde(default)]
        teardown_command: String,
    },
    /// Why it can't be served as a web page.
    Unavailable { reason: String },
}

/// A stream's preview, as the Build and Preview tab shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum StreamPreview {
    /// The stream has no repository, or its repository has no preview command.
    NotConfigured,
    /// An agent is working out how to serve the repository.
    SettingUp {
        session_id: SessionId,
        stream_id: StreamId,
    },
    /// Preview setup found no way to serve the repository as a web page.
    Unavailable { reason: String },
    /// Nothing is serving the preview. `terminal_id` is the last one that did.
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
        url: String,
    },
}

#[derive(Debug)]
struct Served {
    terminal_id: TerminalId,
    url: Option<String>,
}

#[derive(Debug)]
struct OwnedPreview {
    terminal_id: TerminalId,
    cwd: String,
    branch: String,
    teardown_command: String,
    cleanup_error: String,
    url: String,
}

#[derive(Debug, Default)]
struct Registry {
    served: HashMap<StreamId, Served>,
    /// Streams whose preview is being started right now.
    claimed: HashSet<StreamId>,
    /// The latest setup session for each repository, this run.
    setups: HashMap<RepositoryId, SessionId>,
}

/// Which terminal serves each stream's preview.
#[derive(Debug, Default)]
pub(crate) struct Previews(Mutex<Registry>);

impl Previews {
    fn lock(&self) -> Result<MutexGuard<'_, Registry>, CoreError> {
        self.0.lock().map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

/// Releases a start claim, recording the terminal if one started.
pub(crate) struct PreviewClaim<'a> {
    previews: &'a Previews,
    stream_id: StreamId,
}

impl PreviewClaim<'_> {
    pub(crate) fn started(self, terminal_id: TerminalId) -> Result<(), CoreError> {
        let _previous = self.previews.lock()?.served.insert(
            self.stream_id,
            Served {
                terminal_id,
                url: None,
            },
        );
        Ok(())
    }
}

impl Drop for PreviewClaim<'_> {
    fn drop(&mut self) {
        if let Ok(mut registry) = self.previews.lock() {
            let _released = registry.claimed.remove(&self.stream_id);
        }
    }
}

impl Core {
    /// The stream's preview and, once its server printed one, its address.
    pub fn stream_preview(&self, stream_id: StreamId) -> Result<StreamPreview, CoreError> {
        let repository = {
            let conn = self.lock()?;
            crate::db::require_stream(&conn, stream_id)?
                .repository_id
                .map(|id| crate::db::require_repository(&conn, id))
                .transpose()?
        };
        if let Some(owned) = self.owned_preview(stream_id)? {
            if !owned.cleanup_error.is_empty() {
                return self.cleanup_required(&owned);
            }
            let running = self.terminals.is_running(owned.terminal_id)?;
            let (url, claimed) = {
                let mut registry = self.previews.lock()?;
                let served = registry.served.entry(stream_id).or_insert(Served {
                    terminal_id: owned.terminal_id,
                    url: None,
                });
                if !owned.url.is_empty() {
                    served.url = Some(owned.url.clone());
                } else if served.url.is_none()
                    && let Some(output) = self.terminals.scrollback(owned.terminal_id)?
                {
                    served.url = local_url(&output);
                }
                let url = served.url.clone();
                (url, registry.claimed.contains(&stream_id))
            };
            if let Some(url) = url {
                return Ok(StreamPreview::Running {
                    terminal_id: owned.terminal_id,
                    url,
                });
            }
            if running || claimed {
                return Ok(StreamPreview::Starting {
                    terminal_id: owned.terminal_id,
                });
            }
            return self.cleanup_required(&owned);
        }
        let last = self
            .previews
            .lock()?
            .served
            .get(&stream_id)
            .map(|served| served.terminal_id);
        let Some(repository) = repository else {
            return Ok(StreamPreview::NotConfigured);
        };
        if !repository.preview_command.is_empty() {
            return Ok(StreamPreview::Stopped { terminal_id: last });
        }
        // What setup saved counts, even while its session is still finishing.
        if !repository.preview_unavailable.is_empty() {
            return Ok(StreamPreview::Unavailable {
                reason: repository.preview_unavailable,
            });
        }
        if let Some(session) = self.active_setup(repository.id)? {
            return Ok(StreamPreview::SettingUp {
                session_id: session.id,
                stream_id: session.stream_id,
            });
        }
        Ok(StreamPreview::NotConfigured)
    }

    /// The repository's setup session, while it works.
    fn active_setup(&self, repository_id: RepositoryId) -> Result<Option<Session>, CoreError> {
        let Some(session_id) = self.previews.lock()?.setups.get(&repository_id).copied() else {
            return Ok(None);
        };
        let session = crate::sessions::store::require_session(&*self.lock()?, session_id)?;
        Ok((session.ended_at.is_none() && session.state.is_active()).then_some(session))
    }

    /// Whether `session_id` is a preview setup session MergeTray started.
    pub(crate) fn is_preview_setup(&self, session_id: SessionId) -> Result<bool, CoreError> {
        Ok(self
            .previews
            .lock()?
            .setups
            .values()
            .any(|id| *id == session_id))
    }

    pub(crate) fn register_preview_setup(
        &self,
        repository_id: RepositoryId,
        session_id: SessionId,
    ) -> Result<(), CoreError> {
        let _previous = self
            .previews
            .lock()?
            .setups
            .insert(repository_id, session_id);
        Ok(())
    }

    pub(crate) fn clear_preview_setup(&self, repository_id: RepositoryId, session_id: SessionId) {
        if let Ok(mut previews) = self.previews.lock()
            && previews.setups.get(&repository_id) == Some(&session_id)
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
        if self.active_setup(repository.id)?.is_some() {
            return Err(CoreError::Conflict {
                message: "An agent is already setting up this repository's preview.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: Some(repository.id),
            });
        }
        let default_approval = crate::settings::default_approval_level(&*self.lock()?, provider)?;
        let approval_level = Some(match default_approval {
            Some(level) if !level.is_full_access() => level,
            _ => crate::sessions::ApprovalLevel::default_for(provider),
        });
        let prompt = setup_prompt(&repository);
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
            },
        )
    }

    /// Stops the stream's preview and saves what setup found on its repository.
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
        let _claim = self.claim_preview_operation(stream_id)?;
        self.tear_down_preview(id, stream_id)?;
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
        match setup {
            PreviewSetup::Command {
                command,
                teardown_command,
            } => {
                command.trim().clone_into(&mut repository.preview_command);
                teardown_command
                    .trim()
                    .clone_into(&mut repository.preview_teardown_command);
                repository.preview_unavailable.clear();
            }
            PreviewSetup::Unavailable { reason } => {
                reason
                    .trim()
                    .clone_into(&mut repository.preview_unavailable);
                repository.preview_command.clear();
                repository.preview_teardown_command.clear();
            }
        }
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
        Ok(ActionOutcome::RepositoryCommandsSaved { repository })
    }

    /// Proposes the setup session's finding for explicit human approval without starting the preview.
    pub(crate) fn save_preview_command_tool(
        &self,
        session_id: SessionId,
        stream_id: StreamId,
        command: Option<String>,
        unavailable_reason: Option<String>,
        teardown_command: Option<String>,
    ) -> Result<Value, CoreError> {
        let non_empty = |value: Option<String>| {
            value
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        let setup = match (non_empty(command), non_empty(unavailable_reason)) {
            (Some(command), None) => PreviewSetup::Command {
                command,
                teardown_command: non_empty(teardown_command).unwrap_or_default(),
            },
            (None, Some(reason)) => PreviewSetup::Unavailable { reason },
            _ => {
                return Err(CoreError::invalid(
                    "Give either command or unavailableReason.",
                ));
            }
        };
        let actor = Actor::Agent { session_id };
        let action = Action::SavePreviewSetup { stream_id, setup };
        match self.dispatch(actor, action.clone()) {
            Err(CoreError::WorkflowApprovalRequired(_)) => {
                let approval_id = self.request_workflow_change(session_id, &action)?;
                Ok(json!({
                    "status": "approval_required",
                    "approvalId": approval_id,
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

    /// Claims the right to start the stream's preview, refusing while one
    /// runs or is starting.
    pub(crate) fn claim_preview(&self, stream_id: StreamId) -> Result<PreviewClaim<'_>, CoreError> {
        let claim = self.claim_preview_operation(stream_id)?;
        let stream = crate::db::require_stream(&*self.lock()?, stream_id)?;
        if stream.attention == Attention::Done {
            return Err(CoreError::invalid(
                "Reopen this stream before starting a preview.",
            ));
        }
        if self.owned_preview(stream_id)?.is_some() {
            return Err(CoreError::invalid(
                "Stop this stream's preview before starting another.",
            ));
        }
        Ok(claim)
    }

    pub(crate) fn claim_preview_operation(
        &self,
        stream_id: StreamId,
    ) -> Result<PreviewClaim<'_>, CoreError> {
        if !self.previews.lock()?.claimed.insert(stream_id) {
            return Err(CoreError::Conflict {
                message: "A preview operation is already in progress.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: None,
            });
        }
        Ok(PreviewClaim {
            previews: &self.previews,
            stream_id,
        })
    }

    pub(crate) fn preview_in_use(&self, stream_id: StreamId) -> Result<bool, CoreError> {
        let claimed = self.previews.lock()?.claimed.contains(&stream_id);
        Ok(claimed || self.owned_preview(stream_id)?.is_some())
    }

    fn owned_preview(&self, stream_id: StreamId) -> Result<Option<OwnedPreview>, CoreError> {
        Ok(self.lock()?.query_row(
            "SELECT terminal_id, cwd, branch, teardown_command, cleanup_error, url FROM stream_previews WHERE stream_id = ?1",
            [stream_id], |row| Ok(OwnedPreview {
                terminal_id: row.get(0)?, cwd: row.get(1)?, branch: row.get(2)?,
                teardown_command: row.get(3)?, cleanup_error: row.get(4)?, url: row.get(5)?,
            }),
        ).optional()?)
    }

    fn cleanup_required(&self, owned: &OwnedPreview) -> Result<StreamPreview, CoreError> {
        Ok(StreamPreview::CleanupRequired {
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
        teardown: &str,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let stream = crate::db::require_stream(&tx, terminal.stream_id)?;
        let _rows = tx.execute(
            "INSERT INTO stream_previews (stream_id, terminal_id, cwd, branch, teardown_command) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![terminal.stream_id, terminal.id, terminal.cwd, branch, teardown],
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

    pub(crate) fn stop_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
        teardown_command: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let _claim = self.claim_preview_operation(stream_id)?;
        if let Some(command) = teardown_command {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let stream = crate::db::require_stream(&tx, stream_id)?;
            if tx.execute(
                "UPDATE stream_previews SET teardown_command = ?2 WHERE stream_id = ?1",
                params![stream_id, command.trim()],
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
        self.tear_down_preview(id, stream_id)?;
        self.commit(id, |tx| {
            Ok(ActionOutcome::PreviewStopped {
                stream: crate::db::require_stream(tx, stream_id)?,
            })
        })
    }

    /// Used by Teardown and archival while holding the stream's claim.
    pub(crate) fn tear_down_preview(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        let Some(owned) = self.owned_preview(stream_id)? else {
            return Ok(());
        };
        let result = self.run_preview_teardown(stream_id, &owned);
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let stream = crate::db::require_stream(&tx, stream_id)?;
        let payload = match &result {
            Ok(()) => {
                let _rows = tx.execute(
                    "DELETE FROM stream_previews WHERE stream_id = ?1",
                    [stream_id],
                )?;
                EventPayload::PreviewStopped
            }
            Err(error) => {
                let detail = error.to_string();
                let _rows = tx.execute(
                    "UPDATE stream_previews SET cleanup_error = ?2 WHERE stream_id = ?1",
                    params![stream_id, detail],
                )?;
                EventPayload::PreviewCleanupFailed { detail }
            }
        };
        crate::db::insert_event(
            &tx,
            &self.event(id, Some(stream_id), stream.repository_id, payload),
        )?;
        tx.commit()?;
        result
    }

    fn run_preview_teardown(
        &self,
        stream_id: StreamId,
        owned: &OwnedPreview,
    ) -> Result<(), CoreError> {
        if !owned.teardown_command.is_empty() {
            let path = &self.deps.tools.path_env;
            let mut invocation = Invocation::new(&self.deps.shell, path)
                .args(["-lc", &owned.teardown_command])
                .cwd(std::path::Path::new(&owned.cwd))
                .timeout(Duration::from_secs(60));
            for (key, value) in crate::tools::env::child_env(path, stream_id, &owned.branch) {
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

fn validate_preview_setup(setup: &PreviewSetup) -> Result<(), CoreError> {
    match setup {
        PreviewSetup::Command { command, .. } if command.trim().is_empty() => {
            Err(CoreError::invalid("The preview command is empty."))
        }
        PreviewSetup::Unavailable { reason } if reason.trim().is_empty() => {
            Err(CoreError::invalid("Say why there's no preview."))
        }
        PreviewSetup::Command { .. } | PreviewSetup::Unavailable { .. } => Ok(()),
    }
}

/// What the setup agent is asked to do.
fn setup_prompt(repository: &Repository) -> String {
    format!(
        "Set up the Build and Preview tab preview for {repository}\n\n\
Work out how to serve this repository as a local web preview from a fresh worktree. Don't edit tracked files, commit, push, or run the server.\n\n\
Choose one shell command (run from the worktree root) that installs missing dependencies, prefers a web-only mode over desktop/native, avoids fixed-port collisions across worktrees, and prints a localhost URL (or `MERGETRAY_PREVIEW_URL=<url>`). If it starts containers or background resources, also provide an idempotent `teardownCommand` scoped with `MERGETRAY_STREAM_ID` (both receive `MERGETRAY_STREAM_ID` and `MERGETRAY_BRANCH`).\n\n\
Call `save_preview_command` to submit your result for the person's approval (or `unavailableReason` if this repo isn't a web app), then summarize your choice in one line."
    )
}

/// Prefer an explicit `MERGETRAY_PREVIEW_URL` marker, then the first local
/// web address. Remove terminal escapes before parsing colored server output.
pub(crate) fn local_url(output: &[u8]) -> Option<String> {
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

/// Persist URL observations alongside terminal output, never from a query.
/// Explicit markers can supersede an earlier best-effort localhost guess.
pub(crate) fn observe_url(
    conn: &rusqlite::Connection,
    terminal_id: TerminalId,
    output: &[u8],
    at: Timestamp,
) -> Result<bool, CoreError> {
    let Some(stream_id) = conn
        .query_row(
            "SELECT stream_id FROM stream_previews WHERE terminal_id = ?1",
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
    use super::local_url;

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
}
