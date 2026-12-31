//! Session actions. Every requested change goes through the action interface.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::antigravity::Antigravity;
use super::headless_provider::{ApprovalResponder, HeadlessProvider};
use super::runtime::SessionSink;
use super::store;
use super::{
    ApprovalDecision, ApprovalKind, ApprovalStatus, ModelOption, Session, SessionProvider,
    SessionState, TurnOptions, TurnPurpose,
};
use crate::actions::ActionOutcome;
use crate::claude::process::ClaudeProcess;
use crate::codex::rpc::{RpcConnection, RpcError};
use crate::codex::{self, REQUEST_TIMEOUT};
use crate::db;
use crate::domain::{Environment, EnvironmentState, Stream};
use crate::environments::{self, EnvironmentHealth};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, ApprovalId, EnvironmentId, SessionId, StreamId};
use crate::pi::process::PiProcess;
use crate::prompts::AgentTask;
use crate::service::{Core, MAX_TITLE_CHARS};

pub(super) fn usable_environment_on(
    conn: &rusqlite::Connection,
    session: &Session,
) -> Result<Environment, CoreError> {
    let environment = db::environment_for_stream(conn, session.stream_id)?
        .filter(|environment| environment.id == session.environment_id)
        .ok_or_else(|| CoreError::invalid("This session's worktree no longer exists."))?;
    let repository = environment
        .repository_id
        .map(|id| db::load_repository(conn, id))
        .transpose()?
        .flatten();
    match environments::quick_health(&environment, repository.as_ref()) {
        EnvironmentHealth::Ready => Ok(environment),
        EnvironmentHealth::Retired => Err(CoreError::invalid(
            "This session's worktree is retired. Recreate it to continue the session.",
        )),
        EnvironmentHealth::Missing
        | EnvironmentHealth::CloneMissing
        | EnvironmentHealth::Unrecognized { .. } => Err(CoreError::invalid(
            "This session's working folder is missing or unusable. Restore it before continuing.",
        )),
    }
}

/// Why a queued message is held when its send failed after it may have arrived.
fn maybe_delivered(error: &CoreError) -> String {
    format!(
        "The agent may already have this message. Check the transcript before sending it again. ({error})"
    )
}

pub(super) fn prompt_with_files(
    prompt: &str,
    files: &[String],
) -> Result<(String, Vec<String>), CoreError> {
    if prompt.trim().is_empty() && files.is_empty() {
        return Err(CoreError::invalid("Write what you want Codex to do."));
    }
    let paths: Vec<String> = files
        .iter()
        .map(|file| {
            let path = Path::new(file);
            if !path.is_absolute() || !path.is_file() {
                return Err(CoreError::invalid(format!(
                    "File is missing or not a file: {file}"
                )));
            }
            Ok(file.clone())
        })
        .collect::<Result<_, _>>()?;
    let mut message = prompt.trim().to_owned();
    if !paths.is_empty() {
        if message.is_empty() {
            message.push_str("Please inspect the attached files.");
        }
        message.push_str("\n\nFiles to inspect:");
        for path in &paths {
            message.push_str("\n- ");
            message.push_str(path);
        }
    }
    Ok((message, paths))
}

/// Codex turn input: the prompt text, then each image among `files`.
fn input_with_images(text: &str, files: &[String]) -> Value {
    let mut input = codex::text_input(text);
    if let Value::Array(parts) = &mut input {
        parts.extend(
            files
                .iter()
                .filter(|path| is_image(path))
                .map(|path| json!({ "type": "localImage", "path": path })),
        );
    }
    input
}

fn is_image(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg", "gif", "webp"]
                .iter()
                .any(|image| extension.eq_ignore_ascii_case(image))
        })
}

/// A workflow step's session is named for its step, such as "Build"; a
/// session a person starts, for the first line they typed.
pub(super) fn session_title(prompt: &str, task: Option<&AgentTask>) -> String {
    let step = task
        .and_then(AgentTask::snapshot)
        .map(|snapshot| snapshot.definition.name.trim())
        .filter(|name| !name.is_empty());
    let prompt = crate::voice::note::strip(prompt);
    let typed = prompt
        .lines()
        .find(|line| !line.trim().is_empty())
        .map_or_else(String::new, stream_links_as_names);
    let line = step.unwrap_or_else(|| typed.trim());
    if line.chars().count() <= MAX_TITLE_CHARS {
        return line.to_owned();
    }
    let mut title: String = line.chars().take(MAX_TITLE_CHARS - 1).collect();
    title.push('…');
    title
}

const STREAM_LINK: &str = "](mergetray://stream/";

/// `line` with each stream picked in the composer, `[name](mergetray://stream/<id>)`,
/// as its name.
fn stream_links_as_names(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let (before, from_bracket) = rest.split_at(open);
        out.push_str(before);
        if let Some((name, length)) = stream_link(from_bracket) {
            out.push_str(&name);
            rest = from_bracket.get(length..).unwrap_or_default();
        } else {
            out.push('[');
            rest = from_bracket.get(1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    out
}

/// The name in a stream link at the start of `text`, which starts with `[`, and the
/// link's length.
fn stream_link(text: &str) -> Option<(String, usize)> {
    let mut name = String::new();
    let mut chars = text.char_indices().skip(1);
    while let Some((index, character)) = chars.next() {
        match character {
            '\\' => name.push(chars.next()?.1),
            '\n' | '[' => return None,
            ']' => {
                let after = text.get(index..)?;
                let id = after.strip_prefix(STREAM_LINK)?;
                let close = id.find(')')?;
                let id = id.get(..close)?;
                if id.is_empty() || id.contains(char::is_whitespace) {
                    return None;
                }
                return Some((name, index + STREAM_LINK.len() + close + 1));
            }
            other => name.push(other),
        }
    }
    None
}

impl Core {
    pub(crate) fn steer_session(
        &self,
        id: ActionId,
        session_id: SessionId,
        text: &str,
        files: &[String],
        spoken: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let (text, files) = prompt_with_files(text, files)?;
        let session = store::require_session(&*self.lock()?, session_id)?;
        let turn_id = session
            .current_turn_id
            .as_deref()
            .filter(|_| session.state.is_active())
            .ok_or_else(|| CoreError::invalid("This session has no active turn to steer."))?;
        // A spoken steer makes the rest of the running turn spoken; a typed
        // one leaves it as it was. Marked once the turn is known to take a
        // steer, so a refused one doesn't touch it.
        let marked = (spoken && supports_steer(session.provider))
            .then(|| self.sessions.set_spoken(session_id, true));
        if marked.is_some() {
            // Taken: whatever he's still saying stops, so his answer to this
            // isn't kept waiting behind it.
            self.voices.cancel(session_id);
        }
        let outcome = self.steer_turn(id, &session, turn_id, &text, &files);
        if let Some(was) = marked
            && outcome.is_err()
        {
            self.unmark_spoken_steer(session_id, turn_id, was);
        }
        outcome
    }

    /// A spoken steer failed to send: its turn goes back to how it was, or to
    /// typed if the turn ended meanwhile (never spoken again once cleared).
    fn unmark_spoken_steer(&self, session_id: SessionId, turn_id: &str, was: bool) {
        let running = self
            .lock()
            .ok()
            .and_then(|conn| store::require_session(&conn, session_id).ok())
            .is_some_and(|session| session.current_turn_id.as_deref() == Some(turn_id));
        if !was || !running {
            let _typed = self.sessions.set_spoken(session_id, false);
        }
    }

    fn steer_turn(
        &self,
        id: ActionId,
        session: &Session,
        turn_id: &str,
        text: &str,
        files: &[String],
    ) -> Result<ActionOutcome, CoreError> {
        let session_id = session.id;
        match session.provider {
            SessionProvider::ClaudeCode => {
                return self.steer_headless::<ClaudeProcess>(id, session, turn_id, text);
            }
            SessionProvider::Pi => {
                return self.steer_headless::<PiProcess>(id, session, turn_id, text);
            }
            SessionProvider::Antigravity => {
                return self.steer_headless::<Antigravity>(id, session, turn_id, text);
            }
            SessionProvider::Codex => {}
        }
        let input = input_with_images(text, files);
        let rpc = self
            .codex
            .running()
            .ok_or_else(|| CoreError::invalid("Codex is not running."))?;
        let _result = rpc.request(
            "turn/steer",
            &json!({
                "threadId": session.provider_thread_id,
                "expectedTurnId": turn_id,
                "input": input,
            }),
            REQUEST_TIMEOUT,
        )?;
        self.commit(id, |tx| {
            let current = store::require_session(tx, session_id)?;
            self.sessions.wake_for_turn(tx, &current, Some(id))?;
            let stream = db::require_stream(tx, current.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(current),
            })
        })
    }

    pub(crate) fn queue_session_message(
        &self,
        id: ActionId,
        session_id: SessionId,
        text: &str,
        files: &[String],
        spoken: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let (_formatted, files) = prompt_with_files(text, files)?;
        let trimmed = text.trim();
        let message_id = uuid::Uuid::now_v7().to_string();
        let now = self.now();
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            if !session.state.is_active() {
                return Err(CoreError::invalid(
                    "This session has no active turn; send a follow-up instead.",
                ));
            }
            store::enqueue_message(tx, session_id, &message_id, trimmed, &files, spoken, now)?;
            let stream = db::require_stream(tx, session.stream_id)?;
            Ok(ActionOutcome::SessionMessageQueued {
                stream,
                session: Box::new(session),
                message_id: message_id.clone(),
            })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    pub(crate) fn cancel_queued_message(
        &self,
        id: ActionId,
        session_id: SessionId,
        message_id: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let outcome = self.commit(id, |tx| {
            let session = store::require_session(tx, session_id)?;
            if !store::cancel_queued_message(tx, session_id, message_id)? {
                return Err(CoreError::invalid(
                    "That queued message is being sent, or was already sent or removed.",
                ));
            }
            let stream = db::require_stream(tx, session.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(session),
            })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    pub(crate) fn send_queued_session_messages(&self) -> Result<(), CoreError> {
        let ready = {
            let conn = self.lock()?;
            let now = self.now();
            let mut ready = Vec::new();
            for session_id in store::sessions_with_queued_messages(&conn)? {
                if !super::watches::holds_next_message(&conn, session_id, now)? {
                    ready.push(session_id);
                }
            }
            ready
        };
        for session_id in ready {
            if let Err(error) = self.dispatch(
                crate::actions::Actor::Automation,
                crate::actions::Action::SendQueuedMessage {
                    session_id,
                    message_id: None,
                },
            ) {
                tracing::warn!(%session_id, %error, "couldn't send queued session message");
            }
        }
        Ok(())
    }

    pub(crate) fn send_queued_message(
        &self,
        id: ActionId,
        session_id: SessionId,
        message_id: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let admission = self.sessions.follow_up_admission(session_id)?;
        let _admission = admission.lock()?;
        let (queued, turns_before, said) = {
            let conn = self.lock()?;
            let session = store::require_session(&conn, session_id)?;
            let queued = if let Some(message_id) = message_id {
                let named = store::queued_messages(&conn, session_id)?
                    .into_iter()
                    .find(|message| message.id == message_id)
                    .ok_or_else(|| {
                        CoreError::invalid("That queued message was already sent or removed.")
                    })?;
                if named.send_error.is_none() {
                    return Err(CoreError::invalid(
                        "That queued message isn't held. It is sent when its turn comes.",
                    ));
                }
                named
            } else {
                let next = store::next_queued_message(&conn, session_id)?
                    .ok_or_else(|| CoreError::invalid("No queued message is waiting."))?;
                // A snooze can start after the runner chose this session.
                if super::watches::holds_next_message(&conn, session_id, self.now())? {
                    return Err(CoreError::invalid(
                        "This wakeup waits until the snooze ends.",
                    ));
                }
                // It can have been held since the runner chose this session.
                if next.send_error.is_some() {
                    return Err(CoreError::invalid(
                        "This queued message is held until a person sends it again.",
                    ));
                }
                next
            };
            // The failed send can have left the session failed too, so sending a
            // held message again only needs a session that isn't busy.
            let ready = session.state == SessionState::Idle
                || (queued.send_error.is_some() && !session.state.is_active());
            if !ready || session.ended_at.is_some() {
                return Err(CoreError::invalid(
                    "This session is not ready for a queued message.",
                ));
            }
            let turns_before = store::turn_count(&conn, session_id)?;
            let said = store::queued_message_is_spoken(&conn, &queued.id)?;
            store::claim_queued_message(&conn, &queued.id)?;
            (queued, turns_before, said)
        };
        // Said aloud while he couldn't take it: answered aloud too, if someone
        // is still listening to him. Otherwise it goes as typed.
        let spoken = said && self.voices.is_listening(session_id);
        let text = if spoken {
            crate::voice::note::wrap(&queued.text)
        } else {
            queued.text.clone()
        };
        // Sent once his turn has ended, so it never cuts off the end of what
        // he's saying.
        let sent = self.send_follow_up_admitted(
            id,
            session_id,
            &text,
            &queued.files,
            TurnOptions {
                approval_level: None,
                model: None,
                effort: None,
                purpose: TurnPurpose::Message,
                spoken,
            },
            false,
        );
        {
            let conn = self.lock()?;
            match &sent {
                // The send stands even if the message can't be taken off the queue.
                Ok(_) => {
                    if let Err(error) = store::remove_sent_message(&conn, &queued.id) {
                        store::hold_queued_message(&conn, &queued.id, &maybe_delivered(&error))?;
                    }
                }
                Err(error) => {
                    let unanswered = matches!(
                        error,
                        CoreError::Codex(RpcError::Timeout { method, .. }) if method == "turn/start"
                    ) || matches!(
                        error,
                        CoreError::Codex(RpcError::Closed(_) | RpcError::Protocol(_))
                    );
                    // If the records can't be read, assume it may have arrived.
                    let delivered = unanswered
                        || store::require_session(&conn, session_id)
                            .map_or(true, |session| session.state.is_active())
                        || store::turn_count(&conn, session_id)
                            .map_or(true, |turns| turns > turns_before);
                    let reason = if delivered {
                        maybe_delivered(error)
                    } else {
                        error.to_string()
                    };
                    store::hold_queued_message(&conn, &queued.id, &reason)?;
                }
            }
        }
        self.sessions.changed(session_id);
        sent
    }

    fn codex_git_writable_roots(
        &self,
        environment: &Environment,
    ) -> Result<Vec<String>, CoreError> {
        let git = self.git()?;
        git.worktree_commit_writable_roots(Path::new(&environment.path))
            .map_err(CoreError::from)
    }

    pub(super) fn session_settings(
        &self,
        rpc: &RpcConnection,
        policy: &super::ExecutionPolicy,
        environment: &Environment,
        session_id: SessionId,
        brief: &str,
        scope: crate::external_actions::SessionToolScope,
    ) -> Result<Value, CoreError> {
        let writable_roots = if policy.is_ordinary() && environment.repository_id.is_some() {
            self.codex_git_writable_roots(environment)?
        } else {
            Vec::new()
        };
        let repository_clone_path = environment
            .repository_id
            .map(|id| self.repository(id).map(|repo| repo.clone_path))
            .transpose()?;
        let codex_trusted = policy.is_ordinary()
            && self.trusts_codex_config(environment.repository_id, Path::new(&environment.path))?;
        let mut settings = codex::thread_settings(&environment.path, &writable_roots, brief);
        if !policy.is_ordinary() {
            super::policy::configure(rpc, &mut settings, policy)?;
        }
        if let Some(Value::Object(config)) = settings.get_mut("config") {
            codex::apply_project_trust(
                config,
                &environment.path,
                repository_clone_path.as_deref(),
                codex_trusted,
            );
        }
        if let Some(server) = self.control_server(
            session_id,
            policy,
            SessionProvider::Codex,
            rpc.generation,
            scope,
        )? && let Some(Value::Object(config)) = settings.get_mut("config")
        {
            super::policy::install_mergetray_server(
                config,
                server,
                matches!(policy, super::ExecutionPolicy::WorktreeOnly),
            );
        }
        Ok(settings)
    }

    pub(super) fn resume_settings(
        &self,
        rpc: &RpcConnection,
        session: &Session,
        environment: &Environment,
        exclude_turns: bool,
    ) -> Result<Value, CoreError> {
        let scope = self.session_tool_scope(session)?;
        let mut settings = self.session_settings(
            rpc,
            &session.execution_policy,
            environment,
            session.id,
            &session.brief,
            scope,
        )?;
        if let Some(level) = session.approval_level {
            super::approval_level::apply_codex_thread(level, &mut settings);
        }
        if let Value::Object(map) = &mut settings {
            let _id = map.insert("threadId".to_owned(), json!(session.provider_thread_id));
            let _service = map.remove("serviceName");
            let _exclude = map.insert("excludeTurns".to_owned(), json!(exclude_turns));
        }
        Ok(settings)
    }

    pub(super) fn brief_for(
        &self,
        stream: &Stream,
        environment: &Environment,
        kind: super::brief::BriefKind,
    ) -> Result<String, CoreError> {
        if stream.origin == crate::domain::StreamOrigin::Oracle {
            return Ok(self
                .oracle_prompt(&stream.intent, Some(&environment.path))?
                .text());
        }
        let conn = self.lock()?;
        let mut ancestors = Vec::new();
        let mut cursor = stream.parent_id;
        while let Some(parent_id) = cursor {
            let Some(parent) = db::load_stream(&conn, parent_id)? else {
                break;
            };
            if ancestors
                .iter()
                .any(|ancestor: &Stream| ancestor.id == parent.id)
            {
                break;
            }
            cursor = parent.parent_id;
            ancestors.push(parent);
        }
        ancestors.reverse();
        let children = db::stream_descendants(&conn, stream.id)?
            .into_iter()
            .filter(|child| child.parent_id == Some(stream.id))
            .collect::<Vec<_>>();
        let links = db::links_for_stream(&conn, stream.id)?;
        Ok(super::brief::build(
            stream,
            &ancestors,
            &children,
            &links,
            environment,
            kind,
        ))
    }

    /// The environment a session runs in, which must be usable right now.
    pub(super) fn usable_environment(&self, session: &Session) -> Result<Environment, CoreError> {
        let conn = self.lock()?;
        usable_environment_on(&conn, session)
    }

    pub(super) fn trusts_agent_config(
        &self,
        repository_id: Option<crate::ids::RepositoryId>,
    ) -> Result<bool, CoreError> {
        repository_id.map_or(Ok(false), |id| {
            Ok(self.repository(id)?.agent_config_trusted == Some(true))
        })
    }

    /// Whether Codex should trust project configuration for `cwd` in `repository_id`.
    /// An explicit choice in MergeTray (`Some(true)` / `Some(false)`) always wins;
    /// when unset (`None`), falls back to whether Codex's own user config already marks
    /// the repository or worktree path as trusted.
    pub(super) fn trusts_codex_config(
        &self,
        repository_id: Option<crate::ids::RepositoryId>,
        cwd: &Path,
    ) -> Result<bool, CoreError> {
        let Some(id) = repository_id else {
            return Ok(codex::user_config_trusts_paths(
                self.deps.codex_home.as_deref(),
                &[cwd],
            ));
        };
        let repo = self.repository(id)?;
        match repo.agent_config_trusted {
            Some(trusted) => Ok(trusted),
            None => Ok(codex::user_config_trusts_paths(
                self.deps.codex_home.as_deref(),
                &[Path::new(&repo.clone_path), cwd],
            )),
        }
    }

    pub(crate) fn start_session(
        &self,
        id: ActionId,
        launch: &SessionLaunch<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        self.launch_session(id, launch, |tx, session, _turn_id, environment_created| {
            Ok(ActionOutcome::SessionStarted {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
                environment_created,
            })
        })
    }

    /// Starts a session in the stream's worktree (created if needed).
    /// With `run`, the automation run is linked to the session in the
    /// transaction that records the session. `outcome` completes the action
    /// in the transaction that records the first turn.
    pub(crate) fn launch_session<F>(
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
        let mut resolved = launch.clone();
        if resolved.approval_level.is_none() {
            let (default, allow_automatic_full_access) = {
                let conn = self.lock()?;
                (
                    crate::settings::default_approval_level(&conn, resolved.provider)?,
                    crate::settings::allow_automatic_full_access(&conn)?,
                )
            };
            resolved.approval_level = super::ApprovalLevel::resolve_for_launch(
                None,
                default,
                resolved.provider,
                &resolved.execution_policy,
                allow_automatic_full_access,
            );
        }
        let launch = &resolved;
        super::approval_level::validate(
            launch.approval_level,
            launch.provider,
            &launch.execution_policy,
        )?;
        match launch.provider {
            SessionProvider::ClaudeCode => {
                self.launch_headless_session::<ClaudeProcess, _>(id, launch, outcome)
            }
            SessionProvider::Pi => {
                self.launch_headless_session::<PiProcess, _>(id, launch, outcome)
            }
            SessionProvider::Antigravity => {
                self.launch_headless_session::<Antigravity, _>(id, launch, outcome)
            }
            SessionProvider::Codex => self.launch_codex_session(id, launch, outcome),
        }
    }

    fn start_codex_thread(
        &self,
        rpc: &RpcConnection,
        launch: &SessionLaunch<'_>,
        environment: &Environment,
        session_id: SessionId,
        brief: &str,
    ) -> Result<(String, Value), CoreError> {
        let permissions =
            crate::policy::agent_mcp_permissions_on(&*self.lock()?, launch.stream_id)?;
        let mut settings = self.session_settings(
            rpc,
            &launch.execution_policy,
            environment,
            session_id,
            brief,
            launch.tool_scope(permissions),
        )?;
        if let Some(level) = launch.approval_level {
            super::approval_level::apply_codex_thread(level, &mut settings);
        }
        if let (Value::Object(map), Some(model)) = (&mut settings, launch.model) {
            let _previous = map.insert("model".to_owned(), Value::String(model.to_owned()));
        }
        let started = rpc
            .request("thread/start", &settings, REQUEST_TIMEOUT)
            .inspect_err(|_| {
                self.revoke_control_session(session_id);
            })?;
        let thread_id = codex::required_str(&started, "/thread/id")?;
        rpc.mark_loaded(&thread_id);
        super::policy::verify_settings(&started, &launch.execution_policy)?;
        Ok((thread_id, started))
    }

    fn launch_codex_session<F>(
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
            effort,
            ref task,
            preview_setup,
            ..
        } = *launch;
        let (prompt, files) = prompt_with_files(prompt, files)?;
        let (environment, environment_created) = self.ensure_environment(id, stream_id)?;
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        let brief = self.brief_for(&stream, &environment, launch.brief_kind())?;
        let rpc = self.codex.connection()?;
        let session_id = SessionId::generate();
        let _was = self.sessions.set_spoken(session_id, launch.spoken);
        let (thread_id, started) =
            self.start_codex_thread(&rpc, launch, &environment, session_id, &brief)?;
        let now = self.now();
        let session = Session {
            execution_policy: execution_policy.clone(),
            approval_level,
            id: session_id,
            stream_id,
            environment_id: environment.id,
            provider: SessionProvider::Codex,
            provider_thread_id: thread_id.clone(),
            title: session_title(&prompt, task.as_ref()),
            brief,
            state: SessionState::Starting,
            state_detail: None,
            current_turn_id: None,
            reviewed_turn_id: None,
            ended_at: None,
            task: task.clone(),
            // What Codex actually picked (the user's config when not chosen here).
            model: started
                .get("model")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            reasoning_effort: effort.map(ToOwned::to_owned).or_else(|| {
                started
                    .get("reasoningEffort")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }),
            created_at: now,
            updated_at: now,
        };
        // Recorded before the first turn starts, so Codex's notifications for it
        // always find their session.
        self.record_new_session(id, &session, stream.repository_id, launch)
            .inspect_err(|_| {
                rpc.unload(&thread_id);
                self.revoke_control_session(session.id);
            })?;

        self.sessions
            .begin_turn_diff(&session, &environment, TurnPurpose::Task)?;
        let turn_id = match start_turn(
            &rpc,
            &session,
            &prompt,
            &files,
            TurnOptions {
                model: None,
                effort,
                approval_level: None,
                purpose: TurnPurpose::Task,
                spoken: launch.spoken,
            },
            None,
            true,
        ) {
            Ok(turn_id) => turn_id,
            Err(error) => {
                if preview_setup && let Some(repository_id) = stream.repository_id {
                    self.clear_preview_setup(repository_id, session.id);
                }
                rpc.unload(&thread_id);
                self.fail_session(id, session.id, &error.to_string())?;
                return Err(error);
            }
        };
        self.commit(id, |tx| {
            let mut current = store::require_session(tx, session.id)?;
            if current.state == SessionState::Starting {
                current.state = SessionState::Working;
                current.current_turn_id = Some(turn_id.clone());
                current.updated_at = self.now();
                store::settle_state(tx, &mut current)?;
                store::save_session_state(tx, &current)?;
            }
            outcome(tx, current, &turn_id, environment_created)
        })
    }

    /// Records a session that is starting, linked to its automation run if
    /// it does one's work. Refuses a build of an Issue stream. Plan's session
    /// is marked before its first turn, so an edit it makes never ends Planning.
    pub(super) fn record_new_session(
        &self,
        id: ActionId,
        session: &Session,
        repository_id: Option<crate::ids::RepositoryId>,
        launch: &SessionLaunch<'_>,
    ) -> Result<(), CoreError> {
        let preview_setup = launch.preview_setup;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        if launch.brief_kind() == super::brief::BriefKind::Build {
            // The Type may have changed while the worktree or agent was set up.
            crate::stream_workflow::refuse_building_an_issue(
                &db::require_stream(&tx, session.stream_id)?,
                crate::stream_workflow::StreamWorkflowStage::Implement,
            )?;
        }
        store::insert_session(&tx, session)?;
        if launch.purpose == LaunchPurpose::Planning {
            store::mark_planning_session(&tx, session.id)?;
        }
        crate::workflows::runs::link_session(&tx, id, session)?;
        crate::workflows::attached::link_session(&tx, id, session)?;
        db::insert_event(
            &tx,
            &self.event(
                id,
                Some(session.stream_id),
                repository_id,
                EventPayload::SessionStarted {
                    session_id: session.id,
                    provider: session.provider,
                    title: session.title.clone(),
                },
            ),
        )?;
        tx.commit()?;
        drop(conn);
        if preview_setup && let Some(repository_id) = repository_id {
            self.register_preview_setup(repository_id, session.id)?;
        }
        Ok(())
    }

    /// Marks a session failed with a reason, recording why.
    pub(super) fn fail_session(
        &self,
        id: ActionId,
        session_id: SessionId,
        message: &str,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut session = store::require_session(&tx, session_id)?;
        session.state = SessionState::Failed;
        session.state_detail = Some(message.to_owned());
        session.current_turn_id = None;
        session.updated_at = self.now();
        store::save_session_state(&tx, &session)?;
        db::insert_event(
            &tx,
            &self.event(
                id,
                Some(session.stream_id),
                None,
                EventPayload::SessionFailed {
                    session_id,
                    message: message.to_owned(),
                },
            ),
        )?;
        tx.commit()?;
        drop(conn);
        self.sessions.changed(session_id);
        Ok(())
    }

    /// Marks the session as starting before asking Codex. A fast turn can start
    /// and finish before `turn/start` even returns; its notifications then
    /// move the session on, and nothing after may move it back.
    fn mark_starting(&self, session_id: SessionId) -> Result<(), CoreError> {
        let conn = self.lock()?;
        let mut starting = store::require_session(&conn, session_id)?;
        let _environment = usable_environment_on(&conn, &starting)?;
        starting.state = SessionState::Starting;
        starting.state_detail = None;
        starting.current_turn_id = None;
        starting.updated_at = self.now();
        store::save_session_state(&conn, &starting)?;
        crate::workflows::attached::clear_stopped_detail(
            &conn,
            starting.stream_id,
            starting.updated_at,
        )
    }

    pub(crate) fn send_follow_up(
        &self,
        id: ActionId,
        session_id: SessionId,
        text: &str,
        files: &[String],
        options: TurnOptions<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        self.send_follow_up_with_task(id, session_id, text, files, options, None)
    }

    pub(crate) fn send_follow_up_with_task(
        &self,
        id: ActionId,
        session_id: SessionId,
        text: &str,
        files: &[String],
        options: TurnOptions<'_>,
        updated_task: Option<&AgentTask>,
    ) -> Result<ActionOutcome, CoreError> {
        let admission = self.sessions.follow_up_admission(session_id)?;
        let _admission = admission.lock()?;
        let previous_task = if let Some(task) = updated_task {
            let conn = self.lock()?;
            let session = store::require_session(&conn, session_id)?;
            validate_follow_up(&session)?;
            let _updated = conn.execute(
                "UPDATE sessions SET task = ?2 WHERE id = ?1",
                rusqlite::params![session_id, serde_json::to_string(&Some(task))?],
            )?;
            Some(session.task)
        } else {
            None
        };
        // Answering the latest result handles it. Read it before sending, so a
        // quick reply to the follow-up isn't taken as handled too.
        let answered = store::latest_finished_turn(&*self.lock()?, session_id)?;
        let outcome =
            self.send_follow_up_admitted(id, session_id, text, files, options, options.spoken);
        if outcome.is_ok()
            && let Some(turn_id) = answered
            // The follow-up was sent; failing to record the review mustn't
            // report it as failed. The answer then stays in Needs you.
            && let Err(error) = self.review_answered_turn(id, session_id, turn_id)
        {
            tracing::warn!(%session_id, %error, "couldn't record review of the answered turn");
        }
        if outcome.is_err()
            && let Some(previous) = previous_task
            && let Ok(conn) = self.lock()
            && let Ok(previous_json) = serde_json::to_string(&previous)
        {
            let _restored = conn.execute(
                "UPDATE sessions SET task = ?2 WHERE id = ?1",
                rusqlite::params![session_id, previous_json],
            );
        }
        outcome
    }

    fn review_answered_turn(
        &self,
        id: ActionId,
        session_id: SessionId,
        turn_id: String,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut session = store::require_session(&tx, session_id)?;
        self.record_review(&tx, id, &mut session, turn_id)?;
        tx.commit()?;
        Ok(())
    }

    /// `cut_in`: a turn just spoken to him, so once it's taken whatever he's
    /// still saying stops.
    fn send_follow_up_admitted(
        &self,
        id: ActionId,
        session_id: SessionId,
        text: &str,
        files: &[String],
        options: TurnOptions<'_>,
        cut_in: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let (text, files) = prompt_with_files(text, files)?;
        let session = store::require_session(&*self.lock()?, session_id)?;
        validate_follow_up(&session)?;
        super::approval_level::validate(
            options.approval_level,
            session.provider,
            &session.execution_policy,
        )?;
        // Admitted (the caller holds the admission lock) and idle, so no turn
        // is running whose spoken mark this could change. A turn that fails to
        // start leaves the session typed again.
        let _was = self.sessions.set_spoken(session_id, options.spoken);
        if cut_in {
            // Taken: whatever he's still saying stops, so his answer to this
            // isn't kept waiting behind it.
            self.voices.cancel(session_id);
        }
        let outcome = self.start_follow_up(id, &session, &text, &files, options);
        if outcome.is_err() {
            let _typed = self.sessions.set_spoken(session_id, false);
        }
        outcome
    }

    /// Starts an admitted follow-up turn.
    fn start_follow_up(
        &self,
        id: ActionId,
        session: &Session,
        text: &str,
        files: &[String],
        options: TurnOptions<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        let TurnOptions {
            model,
            effort,
            purpose,
            approval_level,
            spoken: _,
        } = options;
        let session_id = session.id;
        self.reopen_if_ended(id, session)?;
        let environment = self.usable_environment(session)?;
        match session.provider {
            SessionProvider::ClaudeCode => {
                return self.headless_follow_up::<ClaudeProcess>(
                    id,
                    session,
                    &environment,
                    text,
                    options,
                );
            }
            SessionProvider::Pi => {
                return self.headless_follow_up::<PiProcess>(
                    id,
                    session,
                    &environment,
                    text,
                    options,
                );
            }
            SessionProvider::Antigravity => {
                return self.headless_follow_up::<Antigravity>(
                    id,
                    session,
                    &environment,
                    text,
                    options,
                );
            }
            SessionProvider::Codex => {}
        }

        let rpc = self.codex.connection()?;
        self.resume_codex_session(id, &rpc, session, &environment)?;
        let approval = approval_level
            .or(session.approval_level)
            .map(|level| -> Result<_, CoreError> {
                let roots = if super::approval_level::codex_workspace(level)
                    && environment.repository_id.is_some()
                {
                    self.codex_git_writable_roots(&environment)?
                } else {
                    Vec::new()
                };
                Ok(super::approval_level::codex_turn(level, &roots))
            })
            .transpose()?;
        self.mark_starting(session_id)?;
        self.sessions
            .begin_turn_diff(session, &environment, purpose)?;
        let turn_id = match start_turn(&rpc, session, text, files, options, approval, false) {
            Ok(turn_id) => turn_id,
            Err(error) => {
                let conn = self.lock()?;
                let mut restored = session.clone();
                restored.state_detail = Some(error.to_string());
                restored.updated_at = self.now();
                store::save_session_state(&conn, &restored)?;
                return Err(error);
            }
        };
        store::save_session_model(&*self.lock()?, session_id, model, effort)?;
        self.commit(id, |tx| {
            store::save_approval_level(tx, session_id, approval_level)?;
            let mut current = store::require_session(tx, session_id)?;
            if current.state == SessionState::Starting {
                current.state = SessionState::Working;
                current.current_turn_id = Some(turn_id.clone());
                current.updated_at = self.now();
                store::settle_state(tx, &mut current)?;
                store::save_session_state(tx, &current)?;
            }
            self.sessions.wake_for_turn(tx, &current, Some(id))?;
            let stream = db::require_stream(tx, current.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(current),
            })
        })
    }

    fn resume_codex_session(
        &self,
        id: ActionId,
        rpc: &RpcConnection,
        session: &Session,
        environment: &Environment,
    ) -> Result<(), CoreError> {
        let session_id = session.id;
        let execution_policy = &session.execution_policy;
        if !rpc.is_loaded(&session.provider_thread_id) {
            rpc.settle_unload(&session.provider_thread_id, REQUEST_TIMEOUT);
            // Provider history lives outside MergeTray (in Codex's home). A moved
            // worktree or a cleared history breaks resume; say so instead of
            // pretending.
            let settings = self.resume_settings(rpc, session, environment, false)?;
            let resumed = rpc.request("thread/resume", &settings, REQUEST_TIMEOUT);
            if let Ok(resumed) = &resumed {
                super::policy::verify_settings(resumed, execution_policy)?;
                self.sessions.import_codex_history(session, resumed)?;
                store::save_session_model(
                    &*self.lock()?,
                    session_id,
                    resumed.get("model").and_then(Value::as_str),
                    resumed.get("reasoningEffort").and_then(Value::as_str),
                )?;
            }
            if let Err(error) = resumed {
                self.revoke_control_session(session_id);
                let message = if error.to_string().contains("already has an active writer") {
                    format!(
                        "Codex has this session open in another app. Close the conversation there (or quit that app), then send your message again here. ({error})"
                    )
                } else {
                    format!(
                        "Codex couldn't resume this session ({error}). Start a new session to continue; this one's transcript stays here."
                    )
                };
                self.fail_session(id, session_id, &message)?;
                return Err(CoreError::invalid(message));
            }
            rpc.mark_loaded(&session.provider_thread_id);
        }
        Ok(())
    }

    pub(crate) fn interrupt_session(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        self.stop_turn(session_id)?;
        self.commit(id, |tx| {
            let current = store::require_session(tx, session_id)?;
            let stream = db::require_stream(tx, current.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(current),
            })
        })
    }

    /// Asks the agent to stop the session's current turn: Codex is asked to
    /// interrupt it; headless Claude Code's or Pi's process is stopped. The session
    /// becomes interrupted when that's reported (or at once, if nothing is
    /// running it anymore).
    pub(crate) fn stop_turn(&self, session_id: SessionId) -> Result<(), CoreError> {
        let session = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut session = store::require_session(&tx, session_id)?;
            if !session.state.is_active() {
                return Err(CoreError::invalid(
                    "This session isn't working on anything.",
                ));
            }
            let now = self.now();
            // Now, not when it stops: the turn can finish first.
            let _cancelled =
                super::watches::cancel(&tx, &session, "The session was interrupted.", None, now)?;
            for approval_id in store::expire_pending_approvals(&tx, session_id, now, false)? {
                db::insert_event(
                    &tx,
                    &crate::events::Event {
                        id: crate::ids::EventId::generate(),
                        stream_id: Some(session.stream_id),
                        repository_id: None,
                        action_id: None,
                        payload: EventPayload::ApprovalResolved {
                            session_id,
                            approval_id,
                            status: ApprovalStatus::Expired,
                            kind: None,
                        },
                        occurred_at: now,
                    },
                )?;
            }
            if session.current_turn_id.is_none() {
                session.state = SessionState::Interrupted;
                session.updated_at = now;
                store::save_session_state(&tx, &session)?;
            }
            tx.commit()?;
            session
        };
        self.sessions.changed(session_id);
        let Some(turn_id) = session.current_turn_id.clone() else {
            return Ok(());
        };
        super::results::unsuccessful(&*self.lock()?, session_id, "The task turn was cancelled.")?;
        let stopped = match session.provider {
            SessionProvider::ClaudeCode => ClaudeProcess::interrupt(&self.sessions, session_id),
            SessionProvider::Pi => PiProcess::interrupt(&self.sessions, session_id),
            SessionProvider::Antigravity => Antigravity::interrupt(&self.sessions, session_id),
            SessionProvider::Codex => false,
        };
        if stopped {
            // The provider records the interruption.
        } else if let Some(rpc) = self
            .codex
            .running()
            .filter(|_| session.provider == SessionProvider::Codex)
        {
            let _result = rpc.request(
                "turn/interrupt",
                &json!({ "threadId": session.provider_thread_id, "turnId": turn_id }),
                Duration::from_secs(30),
            )?;
        } else {
            // Nothing is running it anymore; record that it stopped.
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let _recorded = store::record_turn_finished(
                &tx,
                session_id,
                &turn_id,
                super::TurnStatus::Interrupted,
                None,
                self.now(),
            )?;
            let mut current = store::require_session(&tx, session_id)?;
            current.state = SessionState::Interrupted;
            current.current_turn_id = None;
            current.updated_at = self.now();
            store::save_session_state(&tx, &current)?;
            tx.commit()?;
            drop(conn);
            self.sessions.changed(session_id);
        }
        Ok(())
    }

    pub(crate) fn resolve_approval(
        &self,
        id: ActionId,
        approval_id: ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<ActionOutcome, CoreError> {
        let stored = store::load_approval(&*self.lock()?, approval_id)?
            .ok_or_else(|| CoreError::not_found("Approval", &approval_id))?;
        if stored.approval.kind == ApprovalKind::WorkflowChange {
            return self.resolve_workflow_change(id, &stored, decision);
        }
        if stored.approval.kind == ApprovalKind::ContextImage {
            return self.resolve_context_image_approval(id, &stored, decision);
        }
        self.resolve_session_request(id, &stored, Some(decision), None)
    }

    pub(crate) fn answer_session_question(
        &self,
        id: ActionId,
        approval_id: ApprovalId,
        answers: std::collections::BTreeMap<String, Vec<String>>,
    ) -> Result<ActionOutcome, CoreError> {
        let stored = store::load_approval(&*self.lock()?, approval_id)?
            .ok_or_else(|| CoreError::not_found("Approval", &approval_id))?;
        if stored.request.get("async").and_then(Value::as_bool) == Some(true) {
            return self.answer_async_question(id, &stored, &answers);
        }
        self.resolve_session_request(id, &stored, None, Some(answers))
    }

    fn answer_async_question(
        &self,
        id: ActionId,
        stored: &store::StoredApproval,
        answers: &std::collections::BTreeMap<String, Vec<String>>,
    ) -> Result<ActionOutcome, CoreError> {
        validate_answer(stored, Some(answers))?;
        let session = store::require_session(&*self.lock()?, stored.approval.session_id)?;
        let approval_id = stored.approval.id;
        let text = stored
            .approval
            .request
            .questions
            .iter()
            .map(|question| {
                format!(
                    "{}\n{}",
                    question.question,
                    answers.get(&question.id).map_or_default(|a| a.join("\n"))
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        if session.current_turn_id.is_some() {
            let _steered = self.steer_session(id, session.id, &text, &[], false)?;
        } else {
            let _started = self.send_follow_up(
                id,
                session.id,
                &text,
                &[],
                TurnOptions {
                    model: None,
                    effort: None,
                    purpose: TurnPurpose::Task,
                    approval_level: None,
                    spoken: false,
                },
            )?;
        }
        let outcome = self.commit(id, |tx| {
            let _resolved = store::resolve_approval(
                tx,
                approval_id,
                ApprovalStatus::Accepted,
                None,
                self.now(),
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(session.stream_id),
                    None,
                    EventPayload::ApprovalResolved {
                        session_id: session.id,
                        approval_id,
                        status: ApprovalStatus::Accepted,
                        kind: Some(ApprovalKind::Question),
                    },
                ),
            )?;
            let mut current = store::require_session(tx, session.id)?;
            store::settle_state(tx, &mut current)?;
            store::save_session_state(tx, &current)?;
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(current),
            })
        })?;
        self.sessions.changed(session.id);
        Ok(outcome)
    }

    fn approval_connection(
        &self,
        session: &Session,
        generation: u64,
    ) -> Option<Arc<dyn ApprovalResponder>> {
        match session.provider {
            SessionProvider::Codex => self
                .codex
                .running()
                .filter(|rpc| rpc.generation == generation)
                .map(|rpc| -> Arc<dyn ApprovalResponder> { rpc }),
            SessionProvider::ClaudeCode => {
                self.headless_approval_responder::<ClaudeProcess>(session.id, generation)
            }
            SessionProvider::Pi => {
                self.headless_approval_responder::<PiProcess>(session.id, generation)
            }
            SessionProvider::Antigravity => {
                self.headless_approval_responder::<Antigravity>(session.id, generation)
            }
        }
    }

    fn resolve_session_request(
        &self,
        id: ActionId,
        stored: &store::StoredApproval,
        decision: Option<ApprovalDecision>,
        answers: Option<std::collections::BTreeMap<String, Vec<String>>>,
    ) -> Result<ActionOutcome, CoreError> {
        let approval_id = stored.approval.id;
        validate_answer(stored, answers.as_ref())?;
        let session = store::require_session(&*self.lock()?, stored.approval.session_id)?;
        let generation = stored.connection_generation;
        let Some(connection) = self.approval_connection(&session, generation) else {
            let _expired = store::resolve_approval(
                &*self.lock()?,
                approval_id,
                ApprovalStatus::Expired,
                None,
                self.now(),
            )?;
            self.sessions.changed(session.id);
            return Err(CoreError::invalid(
                "This request expired: the agent restarted since it asked. Send a follow-up to continue.",
            ));
        };
        let policy = session.execution_policy;
        if !policy.is_ordinary()
            && matches!(
                decision,
                Some(ApprovalDecision::Accept | ApprovalDecision::AcceptForSession)
            )
        {
            return Err(CoreError::invalid(
                "A session with limited permissions cannot grant additional permissions.",
            ));
        }
        let response = provider_response(session.provider, stored, decision, answers)?;

        let status = if decision == Some(ApprovalDecision::Decline) {
            ApprovalStatus::Declined
        } else {
            ApprovalStatus::Accepted
        };
        let session_id = stored.approval.session_id;
        let outcome = self.commit(id, |tx| {
            if !store::resolve_approval(tx, approval_id, status, decision, self.now())? {
                return Err(CoreError::invalid(
                    "This request was already answered or has expired.",
                ));
            }
            // Keep an immediate provider result from expiring the request before its decision commits.
            connection.respond_approval(&stored.rpc_request_id, &response)?;
            let mut session = store::require_session(tx, session_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(session.stream_id),
                    None,
                    EventPayload::ApprovalResolved {
                        session_id,
                        approval_id,
                        status,
                        kind: Some(stored.approval.kind),
                    },
                ),
            )?;
            session.updated_at = self.now();
            store::settle_state(tx, &mut session)?;
            store::save_session_state(tx, &session)?;
            let stream = db::require_stream(tx, session.stream_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream,
                session: Box::new(session),
            })
        })?;
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    /// A follow-up reopens an ended session.
    pub(super) fn reopen_if_ended(&self, id: ActionId, session: &Session) -> Result<(), CoreError> {
        if session.ended_at.is_none() {
            return Ok(());
        }
        let conn = self.lock()?;
        let mut reopened = session.clone();
        reopened.ended_at = None;
        reopened.updated_at = self.now();
        store::save_session_marks(&conn, &reopened)?;
        db::insert_event(
            &conn,
            &self.event(
                id,
                Some(session.stream_id),
                None,
                EventPayload::SessionReopened {
                    session_id: session.id,
                },
            ),
        )?;
        Ok(())
    }

    /// Marks the session's latest finished turn as reviewed by a person.
    pub(crate) fn mark_session_reviewed(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut session = store::require_session(tx, session_id)?;
            if session.state.is_active() {
                return Err(CoreError::invalid(
                    "Codex is still working; review it once the turn finishes.",
                ));
            }
            let turn_id = store::latest_finished_turn(tx, session_id)?
                .ok_or_else(|| CoreError::invalid("This session hasn't finished a turn yet."))?;
            self.record_review(tx, id, &mut session, turn_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
            })
        })
    }

    /// Records that the stream's finished answers were handled, when creating
    /// or updating its pull request acts on them. An agent's review of a pull
    /// request still waits to be read. Runs inside the action's own commit.
    pub(crate) fn review_stream_answers(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        for mut session in store::sessions_for_stream(tx, stream_id, u32::MAX)? {
            if session.state.is_active()
                || session.ended_at.is_some()
                || crate::readiness::reviewed_pull_request(session.task.as_ref()).is_some()
            {
                continue;
            }
            if let Some(turn_id) = store::latest_finished_turn(tx, session.id)? {
                self.record_review(tx, id, &mut session, turn_id)?;
            }
        }
        Ok(())
    }

    /// Records that a person reviewed a session's turn, once.
    pub(crate) fn record_review(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        session: &mut Session,
        turn_id: String,
    ) -> Result<(), CoreError> {
        // Keep the legacy cursor's covered history read, using recording order.
        let _marks = tx.execute(
            "INSERT OR IGNORE INTO read_marks (stream_id, source)
             SELECT ?1, json_object('type', 'session_output', 'sessionId', session_id, 'turnId', turn_id)
             FROM session_turns WHERE session_id = ?2 AND status != 'in_progress'
             AND rowid <= (SELECT rowid FROM session_turns WHERE session_id = ?2 AND turn_id = ?3)",
            rusqlite::params![session.stream_id, session.id, turn_id],
        )?;
        if session.reviewed_turn_id.as_deref() == Some(turn_id.as_str()) {
            return Ok(());
        }
        session.reviewed_turn_id = Some(turn_id.clone());
        session.updated_at = self.now();
        store::save_session_marks(tx, session)?;
        db::insert_event(
            tx,
            &self.event(
                id,
                Some(session.stream_id),
                None,
                EventPayload::SessionReviewed {
                    session_id: session.id,
                    turn_id,
                },
            ),
        )?;
        Ok(())
    }

    /// Ends a session: nothing more to do in it. The stream stays open, the
    /// transcript stays, and a follow-up reopens it.
    pub(crate) fn end_session(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let admission = self.sessions.follow_up_admission(session_id)?;
        let _admission = admission.lock()?;
        let session = store::require_session(&*self.lock()?, session_id)?;
        if session.state.is_active() {
            return Err(CoreError::invalid(
                "The session is still working. Interrupt it first, then end it.",
            ));
        }
        // A headless agent's process isn't needed until a follow-up resumes it.
        self.sessions.remove_headless(session_id);
        let outcome = self.commit(id, |tx| {
            let session = self.write_session_end(tx, id, session_id)?;
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
            })
        })?;
        self.revoke_control_session(session_id);
        self.sessions.changed(session_id);
        Ok(outcome)
    }

    /// Ends an inactive session as one step of action `id` (closing its
    /// stream), leaving that action's log to the action. One that started
    /// working again in the meantime is left alone.
    pub(crate) fn end_inactive_session(
        &self,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<(), CoreError> {
        let admission = self.sessions.follow_up_admission(session_id)?;
        let _admission = admission.lock()?;
        if store::require_session(&*self.lock()?, session_id)?
            .state
            .is_active()
        {
            return Ok(());
        }
        self.sessions.remove_headless(session_id);
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let _session = self.write_session_end(&tx, id, session_id)?;
            tx.commit()?;
        }
        self.revoke_control_session(session_id);
        self.sessions.changed(session_id);
        Ok(())
    }

    /// Marks an inactive session ended, once, with its event.
    fn write_session_end(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        session_id: SessionId,
    ) -> Result<Session, CoreError> {
        let mut session = store::require_session(tx, session_id)?;
        if session.state.is_active() {
            return Err(CoreError::invalid(
                "The session is still working. Interrupt it first, then end it.",
            ));
        }
        if session.ended_at.is_none() {
            session.ended_at = Some(self.now());
            session.updated_at = self.now();
            store::save_session_marks(tx, &session)?;
            let _cancelled = super::watches::cancel(
                tx,
                &session,
                "The session was ended.",
                Some(id),
                self.now(),
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(session.stream_id),
                    None,
                    EventPayload::SessionEnded { session_id },
                ),
            )?;
        }
        Ok(session)
    }

    /// Streams a session's live updates to `sink`: first what's being written
    /// now, then deltas, items, and change notices. Returns a detach token.
    pub fn attach_session(
        &self,
        session_id: SessionId,
        sink: SessionSink,
    ) -> Result<u64, CoreError> {
        let session = store::require_session(&*self.lock()?, session_id)?;
        if session.provider == SessionProvider::Codex && !session.state.is_active() {
            let history = self.codex.connection()?.request(
                "thread/read",
                &json!({ "threadId": session.provider_thread_id, "includeTurns": true }),
                REQUEST_TIMEOUT,
            )?;
            self.sessions.import_codex_history(&session, &history)?;
        }
        let token = self.sessions.attach(session_id, sink)?;
        self.sessions.changed(session_id);
        Ok(token)
    }

    pub fn detach_session(&self, session_id: SessionId, token: u64) -> Result<(), CoreError> {
        self.sessions.detach(session_id, token)
    }

    /// Models an agent offers. Codex lists its own (starting it if needed);
    /// Claude Code has no list, so its model aliases are offered; Pi lists
    /// the models it is configured with.
    pub fn list_models(&self, provider: SessionProvider) -> Result<Vec<ModelOption>, CoreError> {
        match provider {
            SessionProvider::ClaudeCode => return ClaudeProcess::models(self),
            SessionProvider::Pi => return PiProcess::models(self),
            SessionProvider::Antigravity => return Antigravity::models(self),
            SessionProvider::Codex => {}
        }
        let rpc = self.codex.connection()?;
        let mut models = Vec::new();
        let mut cursor: Option<String> = None;
        // A handful of pages at most; guards against a server that never ends.
        for _page in 0..10 {
            let listed =
                rpc.request("model/list", &json!({ "cursor": cursor }), REQUEST_TIMEOUT)?;
            models.extend(
                listed
                    .get("data")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(model_option),
            );
            cursor = listed
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            if cursor.is_none() {
                break;
            }
        }
        Ok(models)
    }

    /// Reserves a worktree while it is being recreated.
    pub(crate) fn claim_environment(
        &self,
        environment: &Environment,
        except: Option<SessionId>,
    ) -> Result<EnvironmentClaim<'_>, CoreError> {
        let mut starting = self
            .starting
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        if starting.contains(&environment.id) {
            return Err(CoreError::Conflict {
                message: "Another session is starting in this worktree. Wait for it to begin, then try again."
                    .to_owned(),
                stream_id: Some(environment.stream_id),
                repository_id: environment.repository_id,
            });
        }
        if let Some(other) = self.active_session_for_environment(environment, except)? {
            return Err(CoreError::Conflict {
                message: format!(
                    "The session \u{201c}{}\u{201d} is still working here. Wait for it or interrupt it first.",
                    other.title
                ),
                stream_id: Some(other.stream_id),
                repository_id: environment.repository_id,
            });
        }
        let _inserted = starting.insert(environment.id);
        Ok(EnvironmentClaim {
            starting: &self.starting,
            environment_id: environment.id,
        })
    }

    /// Whether any session may be changing this stream's worktree right now.
    pub(crate) fn active_session_for_environment(
        &self,
        environment: &Environment,
        except: Option<SessionId>,
    ) -> Result<Option<Session>, CoreError> {
        if environment.state != EnvironmentState::Active {
            return Ok(None);
        }
        store::active_session_in_environment(&*self.lock()?, environment.id, except)
    }
}

/// What `launch_session` starts.
#[derive(Debug, Clone)]
pub(crate) struct SessionLaunch<'a> {
    pub execution_policy: super::ExecutionPolicy,
    /// The agent: Codex, or Claude Code or Pi inside MergeTray.
    pub provider: SessionProvider,
    pub stream_id: StreamId,
    pub prompt: &'a str,
    pub files: &'a [String],
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub approval_level: Option<super::ApprovalLevel>,
    /// The automation run this session does the work of.
    /// The agent task the session does, when one started it.
    pub task: Option<AgentTask>,
    /// Whether this session was launched to discover a repository's preview command.
    pub preview_setup: bool,
    /// Whether this session belongs to a workflow run with memory enabled.
    pub workflow_memory: bool,
    /// What the session is for, when it has no task: a person's message,
    /// Plan, or Build it.
    pub purpose: LaunchPurpose,
    /// Its first message was said aloud to Dingus.
    pub spoken: bool,
}

/// Why a session without an agent task was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaunchPurpose {
    /// A person's own message.
    Chat,
    Planning,
    Build,
}

impl SessionLaunch<'_> {
    /// Tasks and limited sessions have their own instructions; only a
    /// person's ordinary session decides between planning and building.
    pub(super) fn brief_kind(&self) -> super::brief::BriefKind {
        use super::brief::BriefKind;
        let build_step = matches!(
            self.task,
            Some(AgentTask::AutomationTask {
                person_started_build: true,
                ..
            })
        );
        if self.preview_setup {
            BriefKind::Task
        } else if build_step || self.purpose == LaunchPurpose::Build {
            BriefKind::Build
        } else if self.task.is_some() || !self.execution_policy.is_ordinary() {
            BriefKind::Task
        } else if self.purpose == LaunchPurpose::Planning {
            BriefKind::Planning
        } else {
            BriefKind::Chat
        }
    }

    pub(super) const fn tool_scope(
        &self,
        permissions: crate::settings::McpPermissions,
    ) -> crate::external_actions::SessionToolScope {
        let ordinary = self.execution_policy.is_ordinary();
        crate::external_actions::SessionToolScope {
            ordinary,
            preview_setup: self.preview_setup,
            active_review: matches!(self.task, Some(AgentTask::LocalReview { .. })),
            workflow_memory: self.workflow_memory,
            cross_stream_reads: ordinary && permissions.cross_stream_reads,
            cross_stream_orchestration: ordinary && permissions.cross_stream_orchestration,
            workflow_runs: ordinary && permissions.workflow_runs,
            workflow_configuration: ordinary && permissions.workflow_configuration,
            window_navigation: ordinary && permissions.window_navigation,
        }
    }
}

/// A worktree reserved for a starting session; released when dropped.
#[derive(Debug)]
pub(crate) struct EnvironmentClaim<'a> {
    starting: &'a Mutex<HashSet<EnvironmentId>>,
    environment_id: EnvironmentId,
}

impl Drop for EnvironmentClaim<'_> {
    fn drop(&mut self) {
        if let Ok(mut starting) = self.starting.lock() {
            let _removed = starting.remove(&self.environment_id);
        }
    }
}

/// Starts a turn. `model` and `effort` apply from this turn on; `None` keeps them.
fn start_turn(
    rpc: &RpcConnection,
    session: &Session,
    text: &str,
    files: &[String],
    options: TurnOptions<'_>,
    approval: Option<Value>,
    task_turn: bool,
) -> Result<String, CoreError> {
    if !session.execution_policy.is_ordinary() {
        super::policy::verify_inventory(
            rpc,
            &session.provider_thread_id,
            &session.execution_policy,
        )?;
    }
    let input = input_with_images(text, files);
    let mut params = approval.unwrap_or_else(|| json!({}));
    let TurnOptions { model, effort, .. } = options;
    if let Value::Object(map) = &mut params {
        let _thread = map.insert("threadId".to_owned(), json!(session.provider_thread_id));
        let _input = map.insert("input".to_owned(), json!(input));
        if task_turn && let Some(schema) = session.task.as_ref().and_then(AgentTask::result_schema)
        {
            let _previous = map.insert("outputSchema".to_owned(), schema.clone());
        }
        if let Some(model) = model {
            let _previous = map.insert("model".to_owned(), Value::String(model.to_owned()));
        }
        if let Some(effort) = effort {
            let _previous = map.insert("effort".to_owned(), Value::String(effort.to_owned()));
        }
    }
    let turn = rpc.request("turn/start", &params, REQUEST_TIMEOUT)?;
    Ok(codex::required_str(&turn, "/turn/id")?)
}

fn model_option(model: &Value) -> Option<ModelOption> {
    if model.get("hidden").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = model.get("id").and_then(Value::as_str)?.to_owned();
    Some(ModelOption {
        resolved_id: None,
        display_name: model
            .get("displayName")
            .and_then(Value::as_str)
            .map_or_else(|| id.clone(), ToOwned::to_owned),
        is_default: model
            .get("isDefault")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        efforts: model
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .map_or_default(|efforts| {
                efforts
                    .iter()
                    .filter_map(|effort| effort.get("reasoningEffort").and_then(Value::as_str))
                    .map(ToOwned::to_owned)
                    .collect()
            }),
        default_effort: model
            .get("defaultReasoningEffort")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        id,
    })
}

fn supports_steer(provider: SessionProvider) -> bool {
    match provider {
        SessionProvider::ClaudeCode => ClaudeProcess::SUPPORTS_STEER,
        SessionProvider::Pi => PiProcess::SUPPORTS_STEER,
        SessionProvider::Antigravity => Antigravity::SUPPORTS_STEER,
        SessionProvider::Codex => true,
    }
}

impl ApprovalResponder for RpcConnection {
    fn respond_approval(&self, request_id: &Value, response: &Value) -> Result<(), CoreError> {
        Ok(self.respond(request_id, response)?)
    }
}

/// What the agent is told about a person's answer, in its own protocol.
fn provider_response(
    provider: SessionProvider,
    stored: &store::StoredApproval,
    decision: Option<ApprovalDecision>,
    answers: Option<std::collections::BTreeMap<String, Vec<String>>>,
) -> Result<Value, CoreError> {
    match provider {
        SessionProvider::ClaudeCode => ClaudeProcess::approval_response(stored, decision, answers),
        SessionProvider::Pi => PiProcess::approval_response(stored, decision, answers),
        SessionProvider::Antigravity => Antigravity::approval_response(stored, decision, answers),
        SessionProvider::Codex => {
            if let Some(answers) = answers {
                Ok(
                    json!({ "answers": answers.into_iter().map(|(id, answers)| (id, json!({ "answers": answers }))).collect::<serde_json::Map<_, _>>() }),
                )
            } else if let Some(decision) = decision {
                Ok(approval_response(
                    stored.approval.kind,
                    decision,
                    &stored.request,
                ))
            } else {
                Err(CoreError::invalid("No answer was provided."))
            }
        }
    }
}

fn validate_follow_up(session: &Session) -> Result<(), CoreError> {
    if session.state.is_active()
        && (session.state != SessionState::WaitingForInput || session.current_turn_id.is_some())
    {
        return Err(CoreError::Conflict {
            message: format!(
                "{} is still working on this session. Wait for it to finish or interrupt it.",
                session.provider.name()
            ),
            stream_id: Some(session.stream_id),
            repository_id: None,
        });
    }
    Ok(())
}

fn validate_answer(
    stored: &store::StoredApproval,
    answers: Option<&std::collections::BTreeMap<String, Vec<String>>>,
) -> Result<(), CoreError> {
    if (stored.approval.kind == ApprovalKind::Question) != answers.is_some() {
        return Err(CoreError::invalid(
            "Use the question form to answer the agent's questions.",
        ));
    }
    if stored.approval.status != ApprovalStatus::Pending {
        return Err(CoreError::invalid(
            "This request was already answered or has expired.",
        ));
    }
    if let Some(answers) = answers {
        let questions = &stored.approval.request.questions;
        if questions.is_empty()
            || questions.len() != answers.len()
            || questions.iter().any(|question| {
                answers.get(&question.id).is_none_or(|answer| {
                    answer.is_empty() || answer.iter().any(|text| text.trim().is_empty())
                })
            })
        {
            return Err(CoreError::invalid(
                "Answer every question before continuing.",
            ));
        }
    }
    Ok(())
}

/// The provider's response for a decision, by request kind.
fn approval_response(kind: ApprovalKind, decision: ApprovalDecision, request: &Value) -> Value {
    match kind {
        ApprovalKind::Command | ApprovalKind::FileChange => json!({
            "decision": match decision {
                ApprovalDecision::Accept => "accept",
                ApprovalDecision::AcceptForSession => "acceptForSession",
                ApprovalDecision::Decline => "decline",
            }
        }),
        ApprovalKind::Permissions => {
            let requested = request
                .get("permissions")
                .cloned()
                .unwrap_or_else(|| json!({}));
            // Grant exactly what was asked, dropping nulls; decline grants nothing.
            let granted = match (decision, requested) {
                (ApprovalDecision::Decline, _) | (_, Value::Null) => json!({}),
                (_, Value::Object(map)) => Value::Object(
                    map.into_iter()
                        .filter(|(_, value)| !value.is_null())
                        .collect(),
                ),
                (_, other) => other,
            };
            json!({
                "permissions": granted,
                "scope": if decision == ApprovalDecision::AcceptForSession { "session" } else { "turn" },
            })
        }
        ApprovalKind::Question | ApprovalKind::WorkflowChange | ApprovalKind::ContextImage => {
            json!({})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ExecutionPolicy;
    use super::super::brief::BriefKind;
    use super::*;
    use crate::tasks::{TaskDefinition, TaskSnapshot};

    fn snapshot() -> Box<TaskSnapshot> {
        Box::new(TaskSnapshot {
            definition: TaskDefinition {
                execution_policy: ExecutionPolicy::Ordinary,
                id: crate::ids::TaskDefinitionId::generate(),
                revision: 1,
                name: "Step".to_owned(),
                template: "Do the step.".to_owned(),
                plain_text: true,
                parameters: Vec::new(),
                result_schema: None,
            },
            prompt: "Do the step.".to_owned(),
        })
    }

    fn launch(
        task: Option<AgentTask>,
        execution_policy: ExecutionPolicy,
        purpose: LaunchPurpose,
    ) -> SessionLaunch<'static> {
        SessionLaunch {
            execution_policy,
            provider: SessionProvider::Codex,
            stream_id: StreamId::generate(),
            prompt: "",
            files: &[],
            model: None,
            effort: None,
            approval_level: None,
            task,
            preview_setup: false,
            workflow_memory: false,
            purpose,
            spoken: false,
        }
    }

    #[test]
    fn a_title_names_a_picked_stream_rather_than_linking_it() {
        let id = "0f8e6f8c-3c1e-4a49-9d4b-1c2f3e4d5a6b";
        assert_eq!(
            session_title(
                &format!("[Fix login](mergetray://stream/{id}) what's left?\nMore"),
                None
            ),
            "Fix login what's left?"
        );
        assert_eq!(
            session_title(
                &format!(
                    "[Fix \\[auth\\]](mergetray://stream/{id}) [Docs](mergetray://stream/{id}) why?"
                ),
                None
            ),
            "Fix [auth] Docs why?"
        );
        // Other links, and text that only looks like one, stay as typed.
        assert_eq!(
            session_title(
                "see [docs](https://example.com) and [x](mergetray://stream/",
                None
            ),
            "see [docs](https://example.com) and [x](mergetray://stream/"
        );
    }

    #[test]
    fn brief_kind_follows_what_the_session_is_for() {
        let ordinary = ExecutionPolicy::Ordinary;
        let chat = launch(None, ordinary.clone(), LaunchPurpose::Chat);
        assert_eq!(chat.brief_kind(), BriefKind::Chat);
        let plan = launch(None, ordinary.clone(), LaunchPurpose::Planning);
        assert_eq!(plan.brief_kind(), BriefKind::Planning);
        let build = launch(None, ordinary.clone(), LaunchPurpose::Build);
        assert_eq!(build.brief_kind(), BriefKind::Build);

        // A build step a person started keeps the context doc current, even
        // when the step runs as a limited session.
        let person_build = launch(
            Some(AgentTask::AutomationTask {
                snapshot: snapshot(),
                person_started_build: true,
            }),
            ExecutionPolicy::WorktreeOnly,
            LaunchPurpose::Chat,
        );
        assert_eq!(person_build.brief_kind(), BriefKind::Build);

        // Any other workflow step, review, or limited session has its own instructions.
        let automatic_step = launch(
            Some(AgentTask::AutomationTask {
                snapshot: snapshot(),
                person_started_build: false,
            }),
            ordinary.clone(),
            LaunchPurpose::Chat,
        );
        assert_eq!(automatic_step.brief_kind(), BriefKind::Task);
        let review = launch(
            Some(AgentTask::LocalReview {
                snapshot: snapshot(),
                previous_review_id: None,
            }),
            ordinary.clone(),
            LaunchPurpose::Chat,
        );
        assert_eq!(review.brief_kind(), BriefKind::Task);
        let limited = launch(None, ExecutionPolicy::WorktreeOnly, LaunchPurpose::Chat);
        assert_eq!(limited.brief_kind(), BriefKind::Task);
        let mut preview = launch(None, ordinary, LaunchPurpose::Build);
        preview.preview_setup = true;
        assert_eq!(preview.brief_kind(), BriefKind::Task);
    }
}
