//! Claude Code sessions that run inside MergeTray: starting, continuing, and
//! stopping their process (`crate::claude`), and recording what its
//! stream-json output says. The output is an observation, like Codex's
//! notifications: it becomes turns, states, items, and events through the
//! session runtime, never through `dispatch`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::headless_provider::{ApprovalResponder, HeadlessProvider};
use super::processes::Processes;
use super::runtime::{SessionRuntime, lock};
use super::sandbox::{self, Sandbox};
use super::store;
use super::usage::{self, TokenCounts, UsageTarget};
use super::{
    ApprovalKind, ApprovalStatus, Session, SessionEvent, SessionItemRecord, SessionProvider,
    SessionState, SessionSuggestion, TurnStatus,
};
use crate::claude::process::{ClaudeError, ClaudeProcess, Incoming, IncomingHandler, Spawn};
use crate::claude::stream::{Normalizer, Observation};
use crate::claude::{self, Launch};
use crate::db;
use crate::domain::Environment;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ApprovalId, SessionId};
use crate::service::Core;

fn claude_launch_options<'a>(
    session: &'a Session,
    sandboxed_commands: bool,
    disable_auto_memory: bool,
    extra_settings: Option<&'a Value>,
) -> claude::LaunchOptions<'a> {
    claude::LaunchOptions {
        provider_thread_id: &session.provider_thread_id,
        model: session.model.as_deref(),
        reasoning_effort: session.reasoning_effort.as_deref(),
        approval_level: session.approval_level,
        execution_policy: &session.execution_policy,
        result_schema: session
            .task
            .as_ref()
            .and_then(crate::prompts::AgentTask::result_schema),
        sandboxed_commands,
        disable_auto_memory,
        extra_settings,
    }
}

impl Core {
    /// The brief file a new conversation starts with. A resume keeps the
    /// brief Claude Code started with.
    fn claude_brief(
        &self,
        session: &Session,
        launch: Launch,
        sandboxed: bool,
    ) -> Result<Option<tempfile::TempPath>, CoreError> {
        if launch != Launch::Start {
            return Ok(None);
        }
        let brief =
            super::policy::brief_for_policy(&session.brief, &session.execution_policy, sandboxed);
        Ok(Some(self.launch_file(brief.as_bytes())?))
    }

    /// Starts the session's process in its worktree.
    fn spawn_claude(
        &self,
        session: &Session,
        environment: &Environment,
        launch: Launch,
    ) -> Result<Arc<ClaudeProcess>, CoreError> {
        let trusted = self.trusts_agent_config(environment.repository_id)?;
        let exe = self.deps.tools.claude()?;
        self.sessions.claude.remove(session.id);
        self.revoke_control_session(session.id);
        let sandbox = self.command_sandbox(session, environment)?.map(Arc::new);
        let brief = self.claude_brief(session, launch, sandbox.is_some())?;
        let generation = self.sessions.claude.next_generation();
        let scope = self.session_tool_scope(session)?;
        let mcp = self.control_server(
            session.id,
            &session.execution_policy,
            SessionProvider::ClaudeCode,
            generation,
            scope,
        )?;
        let mcp = mcp
            .map(|server| {
                let config = json!({ "mcpServers": { "mergetray": server } });
                self.launch_file(config.to_string().as_bytes())
            })
            .transpose()
            .inspect_err(|_| self.revoke_control_session(session.id))?;
        let oracle = db::is_oracle_stream(&*self.lock()?, session.stream_id)?;
        let extra_settings = (session.execution_policy != super::ExecutionPolicy::WorktreeOnly)
            .then(|| self.agent_path.claude_settings())
            .flatten();
        let launch_options =
            claude_launch_options(session, sandbox.is_some(), oracle, extra_settings.as_ref());
        let args = claude::arguments(
            &launch_options,
            launch,
            brief.as_deref(),
            mcp.as_deref(),
            trusted,
        );
        let normalizer = Mutex::new(Normalizer::new(&environment.path));
        let runtime = Arc::clone(&self.sessions);
        let (usage_ready, ready) = std::sync::mpsc::sync_channel(1);
        let handler: IncomingHandler = Arc::new(move |process, incoming| {
            // Claude can reread its launch config while this process is live.
            let _launch_files = (&brief, &mcp);
            if let Incoming::Message(message) = &incoming
                && message
                    .pointer("/response/request_id")
                    .and_then(Value::as_str)
                    == Some("mergetray-usage")
            {
                let result = message
                    .pointer("/response/response/session/model_usage")
                    .ok_or_else(|| ClaudeError::Closed(message.to_string()))
                    .and_then(|usage| {
                        normalizer
                            .lock()
                            .map_err(|error| ClaudeError::Closed(error.to_string()))?
                            .baseline(usage);
                        Ok(())
                    });
                let _sent = usage_ready.send(result);
                return;
            }
            if let Incoming::Closed { reason } = &incoming {
                let _sent = usage_ready.try_send(Err(ClaudeError::Closed(reason.clone())));
            }
            runtime.on_claude(process, incoming, &normalizer, sandbox.as_deref());
        });
        let mut env = self.agent_path.child_env(session, environment);
        env.push(("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1".to_owned()));
        if oracle {
            env.push(("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1".to_owned()));
        }
        let spawned = ClaudeProcess::spawn(
            &Spawn {
                exe: &exe,
                args,
                cwd: Some(Path::new(&environment.path)),
                env,
            },
            session.id,
            generation,
            handler,
        );
        match spawned {
            Ok(process) => {
                self.sessions.claude.insert(Arc::clone(&process));
                let initialized = process.request_usage().and_then(|()| {
                    ready
                        .recv_timeout(std::time::Duration::from_secs(30))
                        .map_err(|error| ClaudeError::Closed(error.to_string()))?
                });
                if let Err(error) = initialized {
                    self.sessions.claude.remove(session.id);
                    self.revoke_control_session(session.id);
                    return Err(error.into());
                }
                Ok(process)
            }
            Err(error) => {
                self.revoke_control_session(session.id);
                Err(error.into())
            }
        }
    }
}

impl HeadlessProvider for ClaudeProcess {
    const PROVIDER: SessionProvider = SessionProvider::ClaudeCode;

    fn processes(runtime: &SessionRuntime) -> &Processes<Self> {
        &runtime.claude
    }

    fn check_effort(effort: &str) -> Result<(), CoreError> {
        super::claude::check_effort(effort)
    }

    fn spawn(
        core: &Core,
        session: &Session,
        environment: &Environment,
        resume: bool,
    ) -> Result<Arc<Self>, CoreError> {
        core.spawn_claude(
            session,
            environment,
            if resume {
                Launch::Resume
            } else {
                Launch::Start
            },
        )
    }

    fn start_turn(&self, _core: &Core, text: &str) -> Result<bool, CoreError> {
        self.send_user_message(text)?;
        Ok(false)
    }

    fn steer(&self, text: &str) -> Result<(), CoreError> {
        Ok(self.send_user_message(text)?)
    }

    fn can_follow_up(&self) -> bool {
        !self.has_output_schema
    }

    fn has_background_tasks(&self) -> bool {
        Self::has_background_tasks(self)
    }

    fn approval_response(
        stored: &store::StoredApproval,
        decision: Option<super::ApprovalDecision>,
        answers: Option<std::collections::BTreeMap<String, Vec<String>>>,
    ) -> Result<Value, CoreError> {
        let decided =
            || decision.ok_or_else(|| CoreError::invalid("No approval decision was provided."));
        let request = stored
            .request
            .get("claude")
            .ok_or_else(|| CoreError::invalid("Claude Code permission request is missing."))?;
        match answers {
            Some(answers) => Ok(claude::question_response(request, &answers)?),
            None => Ok(claude::permission_response(request, decided()?)?),
        }
    }

    fn models(core: &Core) -> Result<Vec<super::ModelOption>, CoreError> {
        let tools = &core.deps.tools;
        Ok(super::claude::models(
            tools.claude().ok().as_deref(),
            &tools.path_env,
            &core.claude_models,
        ))
    }
}

impl ApprovalResponder for ClaudeProcess {
    fn respond_approval(&self, request_id: &Value, response: &Value) -> Result<(), CoreError> {
        Ok(self.respond(request_id, response)?)
    }
}

impl SessionRuntime {
    /// Handles one line from (or the end of) a session's Claude Code process.
    fn on_claude(
        &self,
        process: &ClaudeProcess,
        incoming: Incoming,
        normalizer: &Mutex<Normalizer>,
        sandbox: Option<&Sandbox>,
    ) {
        let session_id = process.session_id;
        if matches!(incoming, Incoming::Message(_)) && !self.claude.accepts_output(process) {
            return;
        }
        let result = match incoming {
            Incoming::Message(message)
                if message.get("type").and_then(Value::as_str) == Some("control_request") =>
            {
                self.claude_request(process, &message, sandbox)
            }
            Incoming::Message(message)
                if message.get("type").and_then(Value::as_str)
                    == Some("control_cancel_request") =>
            {
                message
                    .get("request_id")
                    .ok_or_else(|| CoreError::invalid("Claude Code omitted the request id."))
                    .and_then(|id| self.cancel_claude_request(process, id))
            }
            Incoming::Message(message) => normalizer
                .lock()
                .map_or_default(|mut normalizer| normalizer.observe(&message))
                .into_iter()
                .try_for_each(|observation| {
                    if let Observation::BackgroundTasks { count } = observation {
                        process.set_background_tasks(count);
                        return Ok(());
                    }
                    self.apply_observation(session_id, observation)
                }),
            Incoming::Closed { reason } => self.claude_closed(process, &reason, normalizer),
        };
        if let Err(error) = result {
            tracing::error!(%error, %session_id, "couldn't record a Claude Code update");
        }
    }

    fn automatic_claude_permission(
        &self,
        session: &Session,
        request: &Value,
        sandbox: Option<&Sandbox>,
    ) -> Result<Value, CoreError> {
        let allowed = match request.get("tool_name").and_then(Value::as_str) {
            Some("Bash") => {
                if let Some(allowed) =
                    sandbox.and_then(|sandbox| sandbox::claude_bash(sandbox, request))
                {
                    return Ok(allowed);
                }
                false
            }
            Some("Edit" | "Write" | "Read" | "Glob" | "Grep") => {
                // Commands can't make links (`sandbox::NO_LINKS`), so none
                // can change this path between the check and Claude Code's open.
                let conn = self
                    .writable()?
                    .ok_or_else(|| CoreError::invalid("Session storage is unavailable."))?;
                let environment = db::environment_for_stream(&conn, session.stream_id)?;
                environment
                    .filter(|environment| environment.id == session.environment_id)
                    .is_some_and(|environment| {
                        automatic_claude_tool_allowed(Path::new(&environment.path), request)
                    })
            }
            // MergeTray checks the session's policy on every request.
            Some(name) => name.starts_with("mcp__mergetray__"),
            None => false,
        };
        if allowed {
            Ok(claude::permission_response(
                request,
                super::ApprovalDecision::Accept,
            )?)
        } else {
            Ok(json!({"behavior":"deny","message":super::policy::AUTOMATIC_APPROVAL_DENIED}))
        }
    }

    fn claude_request(
        &self,
        process: &ClaudeProcess,
        message: &Value,
        sandbox: Option<&Sandbox>,
    ) -> Result<(), CoreError> {
        let request_id = message
            .get("request_id")
            .ok_or_else(|| CoreError::invalid("Claude Code omitted the request id."))?;
        let request = message
            .get("request")
            .ok_or_else(|| CoreError::invalid("Claude Code omitted the request."))?;
        if request.get("subtype").and_then(Value::as_str) != Some("can_use_tool") {
            process.respond_error(
                request_id,
                "MergeTray doesn't handle this Claude Code request.",
            )?;
            return Ok(());
        }
        let Some(turn_id) = self.active_or_autonomous_turn(process.session_id)? else {
            process.respond_error(
                request_id,
                "There is no active turn for this permission request.",
            )?;
            return Ok(());
        };
        let session = {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            store::require_session(&conn, process.session_id)?
        };
        let turn_id = turn_id.as_str();
        if session.execution_policy == super::ExecutionPolicy::WorktreeOnly {
            let response = self.automatic_claude_permission(&session, request, sandbox)?;
            process.respond(request_id, &response)?;
            return Ok(());
        }
        if request.get("tool_name").and_then(Value::as_str) == Some("AskUserQuestion") {
            // Refuse what the form can't show, so Claude Code isn't left waiting.
            let questions = match claude::questions(request) {
                Ok(questions) => questions,
                Err(error) => {
                    process.respond_error(request_id, &error.to_string())?;
                    return Ok(());
                }
            };
            if !self.record_approval(&store::NewApproval {
                id: ApprovalId::generate(),
                session_id: session.id,
                turn_id,
                kind: ApprovalKind::Question,
                rpc_request_id: request_id,
                connection_generation: process.generation,
                request: &json!({
                    "itemId": request["tool_use_id"],
                    "questions": questions,
                    "claude": request,
                }),
                created_at: self.clock.now(),
            })? {
                process.respond_error(request_id, "This turn is no longer current.")?;
            }
            return Ok(());
        }
        let bash = request.get("tool_name").and_then(Value::as_str) == Some("Bash");
        let params = json!({
            "itemId": request["tool_use_id"],
            "command": if bash { request.pointer("/input/command") } else { None },
            "reason": request["decision_reason"],
            "permissions": if bash { Value::Null } else { json!({ "tool": request["tool_name"], "input": request["input"] }) },
            "claude": request,
        });
        if !self.record_approval(&store::NewApproval {
            id: ApprovalId::generate(),
            session_id: session.id,
            turn_id,
            kind: if bash {
                ApprovalKind::Command
            } else {
                ApprovalKind::Permissions
            },
            rpc_request_id: request_id,
            connection_generation: process.generation,
            request: &params,
            created_at: self.clock.now(),
        })? {
            process.respond_error(request_id, "This turn is no longer current.")?;
        }
        Ok(())
    }

    fn cancel_claude_request(
        &self,
        process: &ClaudeProcess,
        request_id: &Value,
    ) -> Result<(), CoreError> {
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            let session = store::require_session(&tx, process.session_id)?;
            if let Some(id) =
                store::pending_approval_by_request(&tx, session.id, process.generation, request_id)?
            {
                let _expired = store::resolve_approval(
                    &tx,
                    id,
                    ApprovalStatus::Expired,
                    None,
                    self.clock.now(),
                )?;
                db::insert_event(
                    &tx,
                    &self.approval_event(&session, id, ApprovalStatus::Expired),
                )?;
                let mut session = session;
                session.updated_at = self.clock.now();
                store::settle_state(&tx, &mut session)?;
                store::save_session_state(&tx, &session)?;
            }
            tx.commit()?;
        }
        self.changed(process.session_id);
        Ok(())
    }

    /// Returns the session's active turn, opening an autonomous turn for a live
    /// Claude Code session (such as a `Monitor` or scheduled wakeup) that
    /// started work after an earlier turn finished.
    fn active_or_autonomous_turn(
        &self,
        session_id: SessionId,
    ) -> Result<Option<String>, CoreError> {
        {
            let Some(conn) = self.writable()? else {
                return Ok(None);
            };
            let session = store::require_session(&conn, session_id)?;
            if let Some(turn_id) = session.current_turn_id {
                return Ok(Some(turn_id));
            }
            if !can_open_autonomous_turn(&session) {
                return Ok(None);
            }
        }
        let admission = self.follow_up_admission(session_id)?;
        let admission_guard = admission.lock()?;
        let (session, environment) = {
            let Some(conn) = self.writable()? else {
                return Ok(None);
            };
            let session = store::require_session(&conn, session_id)?;
            if let Some(turn_id) = session.current_turn_id {
                return Ok(Some(turn_id));
            }
            if !can_open_autonomous_turn(&session) {
                return Ok(None);
            }
            let environment = db::environment_for_stream(&conn, session.stream_id)?
                .filter(|environment| environment.id == session.environment_id);
            (session, environment)
        };
        self.clear_suggestion(session_id);
        self.clear_streaming(session_id);
        if let Some(environment) = &environment {
            self.begin_turn_diff(&session, environment, super::TurnPurpose::Message)?;
        }
        let turn_id = format!("turn-{}", uuid::Uuid::now_v7().simple());
        let now = self.clock.now();
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(None);
            };
            let tx = conn.transaction()?;
            let mut session = store::require_session(&tx, session_id)?;
            if let Some(existing) = session.current_turn_id {
                return Ok(Some(existing));
            }
            if !can_open_autonomous_turn(&session) {
                return Ok(None);
            }
            if store::record_turn_started(&tx, session_id, &turn_id, now)? {
                self.wake_for_turn(&tx, &session, None)?;
                db::insert_event(
                    &tx,
                    &self.event(
                        &session,
                        EventPayload::SessionTurnStarted {
                            session_id,
                            turn_id: turn_id.clone(),
                        },
                    ),
                )?;
            }
            super::results::bind_turn(&tx, &session, &turn_id)?;
            if !session.state.is_active() {
                crate::workflows::attached::clear_stopped_detail(&tx, session.stream_id, now)?;
            }
            session.state = SessionState::Working;
            session.state_detail = None;
            session.current_turn_id = Some(turn_id.clone());
            session.updated_at = now;
            store::settle_state(&tx, &mut session)?;
            store::save_session_state(&tx, &session)?;
            tx.commit()?;
        }
        drop(admission_guard);
        self.changed(session_id);
        Ok(Some(turn_id))
    }

    pub(super) fn apply_observation(
        &self,
        session_id: SessionId,
        observation: Observation,
    ) -> Result<(), CoreError> {
        match observation {
            Observation::BackgroundTasks { .. } => {}
            Observation::QuotaRejected { reset } => {
                let Some(mut conn) = self.writable()? else {
                    return Ok(());
                };
                let tx = conn.transaction()?;
                let session = store::require_session(&tx, session_id)?;
                super::refill::schedule(&tx, &session, reset, self.clock.now())?;
                tx.commit()?;
                drop(conn);
                self.changed(session_id);
            }
            Observation::Started {
                conversation_id,
                model,
            } => {
                {
                    let Some(conn) = self.writable()? else {
                        return Ok(());
                    };
                    let mut session = store::require_session(&conn, session_id)?;
                    store::save_session_model(&conn, session_id, model.as_deref(), None)?;
                    if conversation_id != session.provider_thread_id {
                        session.provider_thread_id = conversation_id;
                        store::save_session_identity(&conn, &session)?;
                    }
                }
                let _turn = self.active_or_autonomous_turn(session_id)?;
                self.changed(session_id);
            }
            Observation::ItemStarted { item_id, item } => {
                if let Some(turn_id) = self.active_or_autonomous_turn(session_id)? {
                    let notify = self.note_doing(session_id, &turn_id, &item);
                    self.send(session_id, SessionEvent::ItemStarted { item_id, item });
                    if notify {
                        self.notify_change();
                    }
                }
            }
            Observation::Delta { item_id, delta } => {
                if self.has_streaming_item(session_id, &item_id)
                    || self.active_or_autonomous_turn(session_id)?.is_some()
                {
                    self.agent_delta(session_id, &json!({ "itemId": item_id, "delta": delta }));
                }
            }
            Observation::Item { item_id, item } => {
                let Some(turn_id) = self.active_or_autonomous_turn(session_id)? else {
                    return Ok(());
                };
                let Some(conn) = self.writable()? else {
                    return Ok(());
                };
                let mut record = SessionItemRecord {
                    item_id,
                    turn_id,
                    item,
                    completed_at: self.clock.now(),
                };
                self.voice_item(session_id, &mut record);
                let promoted = Self::persist_item(&conn, session_id, &record)?;
                drop(conn);
                self.item_done(session_id, record);
                if promoted {
                    self.changed(session_id);
                }
            }
            Observation::StructuredOutput { value } => {
                let Some(conn) = self.writable()? else {
                    return Ok(());
                };
                if let Some(turn_id) = store::require_session(&conn, session_id)?.current_turn_id {
                    super::results::capture(&conn, session_id, &turn_id, &value.to_string())?;
                }
            }
            Observation::TurnEnded {
                status,
                error,
                usage,
            } => {
                self.finish_headless_turn(session_id, status, error.as_deref(), Some(&usage))?;
            }
            Observation::PromptSuggestion { text } => {
                self.record_prompt_suggestion(session_id, text)?;
            }
        }
        Ok(())
    }

    fn record_prompt_suggestion(
        &self,
        session_id: SessionId,
        text: String,
    ) -> Result<(), CoreError> {
        let turn_id = {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            let session = store::require_session(&conn, session_id)?;
            if session.state != SessionState::Idle || session.ended_at.is_some() {
                return Ok(());
            }
            let turns = store::turns_for_session(&conn, session_id)?;
            let Some(last) = turns
                .last()
                .filter(|turn| turn.status == TurnStatus::Completed)
            else {
                return Ok(());
            };
            last.turn_id.clone()
        };
        self.record_suggestion(session_id, SessionSuggestion { turn_id, text });
        self.changed(session_id);
        Ok(())
    }

    /// Ends the session's current turn: the turn, the session's state, and
    /// what each model used during it.
    pub(super) fn finish_headless_turn(
        &self,
        session_id: SessionId,
        status: TurnStatus,
        error: Option<&str>,
        used: Option<&std::collections::HashMap<String, TokenCounts>>,
    ) -> Result<(), CoreError> {
        let session = store::require_session(&*lock(&self.conn)?, session_id)?;
        let Some(turn_id) = session.current_turn_id.as_deref() else {
            self.clear_streaming(session_id);
            return Ok(());
        };
        self.finish_turn_diff(&session, turn_id)?;
        let now = self.clock.now();
        {
            let Some(mut conn) = self.writable()? else {
                return Ok(());
            };
            let tx = conn.transaction()?;
            let mut session = store::require_session(&tx, session_id)?;
            if session.current_turn_id.as_deref() != Some(turn_id) {
                return Ok(());
            }
            let recorded =
                store::record_turn_finished(&tx, session_id, turn_id, status, error, now)?;
            super::results::finish(&tx, &session, turn_id, status, recorded)?;
            if let Some(used) = used {
                usage::record_model_counts(
                    &tx,
                    &UsageTarget {
                        session_id,
                        conversation_id: &session.provider_thread_id,
                        turn_id,
                        effort: session.reasoning_effort.as_deref(),
                    },
                    used,
                    now,
                )?;
            }
            if recorded {
                db::insert_event(
                    &tx,
                    &self.event(
                        &session,
                        EventPayload::SessionTurnFinished {
                            session_id,
                            turn_id: turn_id.to_owned(),
                            status,
                            error: error.map(ToOwned::to_owned),
                        },
                    ),
                )?;
            }
            let _settled = self.settle_current_turn(
                &tx,
                &mut session,
                turn_id,
                status,
                error.map(ToOwned::to_owned),
                now,
            )?;
            // Before the session reads as idle, so the next turn (and whether
            // it's spoken) starts clean.
            self.clear_streaming(session_id);
            tx.commit()?;
            if recorded && status == TurnStatus::Completed {
                self.workflow_observations
                    .completed(&conn, &session, turn_id);
                self.runner_signal.notify();
            }
        }
        self.changed(session_id);
        self.wake_pull_request_sync();
        Ok(())
    }

    fn claude_closed(
        &self,
        process: &ClaudeProcess,
        reason: &str,
        normalizer: &Mutex<Normalizer>,
    ) -> Result<(), CoreError> {
        self.headless_closed(
            process,
            || ClaudeError::Closed(reason.to_owned()).to_string(),
            || {
                let pending = normalizer
                    .lock()
                    .map_err(|_poisoned| CoreError::LockPoisoned)?
                    .finish_pending_tools();
                for observation in pending {
                    self.apply_observation(process.session_id, observation)?;
                }
                Ok(())
            },
        )
    }
}

fn can_open_autonomous_turn(session: &Session) -> bool {
    session.provider == SessionProvider::ClaudeCode
        && session.ended_at.is_none()
        && session.state != SessionState::Starting
}

const MAX_GLOB_BRACE_DEPTH: usize = 4;
const MAX_GLOB_BRACE_EXPANSIONS: usize = 64;

fn automatic_search_path_allowed(worktree: &Path, path: Option<&Value>) -> bool {
    match path {
        None | Some(Value::Null) => true,
        Some(Value::String(path)) => super::policy::worktree_read(worktree, Path::new(path), true),
        Some(_) => false,
    }
}

fn normalize_glob_spaces(pattern: &str) -> String {
    pattern
        .chars()
        .map(|ch| match ch {
            '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
            other => other,
        })
        .collect()
}

fn has_extglob(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    bytes
        .windows(2)
        .any(|pair| matches!(pair, [b'?' | b'*' | b'+' | b'@' | b'!', b'(']))
}

struct BraceGroup<'a> {
    open: usize,
    close: usize,
    alternatives: Vec<&'a str>,
}

/// Finds the first top-level `{...}` group (ignoring brackets) and returns its
/// byte bounds plus top-level comma-separated alternatives.
fn find_brace_group(pattern: &str) -> Result<Option<BraceGroup<'_>>, ()> {
    let mut in_class = false;
    let mut class_start = false;
    let mut open_idx = None;
    let mut brace_depth: usize = 0;
    let mut alt_start: usize = 0;
    let mut alternatives = Vec::new();

    for (idx, ch) in pattern.char_indices() {
        if in_class {
            if class_start && matches!(ch, '!' | '^') {
                class_start = false;
                continue;
            }
            if ch == ']' && !class_start {
                in_class = false;
            }
            class_start = false;
            continue;
        }
        match ch {
            '[' => {
                in_class = true;
                class_start = true;
            }
            '{' => {
                if brace_depth == 0 {
                    open_idx = Some(idx);
                    alt_start = idx.saturating_add(1);
                }
                brace_depth = brace_depth.saturating_add(1);
            }
            ',' if brace_depth == 1 => {
                alternatives.push(pattern.get(alt_start..idx).ok_or(())?);
                alt_start = idx.saturating_add(1);
            }
            '}' => {
                if brace_depth == 0 {
                    return Err(());
                }
                brace_depth = brace_depth.saturating_sub(1);
                if brace_depth == 0 {
                    alternatives.push(pattern.get(alt_start..idx).ok_or(())?);
                    return Ok(Some(BraceGroup {
                        open: open_idx.ok_or(())?,
                        close: idx,
                        alternatives,
                    }));
                }
            }
            _ => {}
        }
    }
    if brace_depth != 0 {
        return Err(());
    }
    Ok(None)
}

fn expand_glob_braces(pattern: &str, depth: usize) -> Option<Vec<String>> {
    if depth > MAX_GLOB_BRACE_DEPTH {
        return None;
    }
    let Some(group) = find_brace_group(pattern).ok()? else {
        return Some(vec![pattern.to_owned()]);
    };
    let inner = pattern.get(group.open.saturating_add(1)..group.close)?;
    if inner.contains("..") {
        return None;
    }
    let prefix = pattern.get(..group.open)?;
    let suffix = pattern.get(group.close.saturating_add(1)..)?;
    let suffixes = expand_glob_braces(suffix, depth.saturating_add(1))?;
    let mut expanded = Vec::new();
    for alt in group.alternatives {
        for inner_expanded in expand_glob_braces(alt, depth.saturating_add(1))? {
            for tail in &suffixes {
                if expanded.len() >= MAX_GLOB_BRACE_EXPANSIONS {
                    return None;
                }
                expanded.push(format!("{prefix}{inner_expanded}{tail}"));
            }
        }
    }
    Some(expanded)
}

enum GlobAtom {
    Literal(char),
    AnyChar,
    AnySeq,
    CharClass {
        negated: bool,
        ranges: Vec<(char, char)>,
        any: bool,
    },
}

fn parse_char_class(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<GlobAtom> {
    let negated = if matches!(chars.peek(), Some('!' | '^')) {
        let _flag = chars.next();
        true
    } else {
        false
    };
    let mut ranges = Vec::new();
    let mut any = false;
    let mut saw_item = false;
    while let Some(ch) = chars.next() {
        if ch == ']' {
            return saw_item.then_some(GlobAtom::CharClass {
                negated,
                ranges,
                any,
            });
        }
        if ch == '[' && chars.peek() == Some(&':') {
            let _colon = chars.next();
            let mut closed = false;
            while let Some(inner) = chars.next() {
                if inner == ':' && chars.peek() == Some(&']') {
                    let _end = chars.next();
                    closed = true;
                    break;
                }
            }
            if !closed {
                return None;
            }
            any = true;
            saw_item = true;
            continue;
        }
        if chars.peek() == Some(&'-') {
            let _dash = chars.next();
            if chars.peek() == Some(&']') {
                ranges.push((ch, ch));
                ranges.push(('-', '-'));
            } else {
                let end = chars.next()?;
                if ch > end {
                    return None;
                }
                ranges.push((ch, end));
            }
        } else {
            ranges.push((ch, ch));
        }
        saw_item = true;
    }
    None
}

fn parse_segment_atoms(segment: &str) -> Option<Vec<GlobAtom>> {
    let mut atoms = Vec::new();
    let mut chars = segment.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '?' => atoms.push(GlobAtom::AnyChar),
            '*' => {
                if !matches!(atoms.last(), Some(GlobAtom::AnySeq)) {
                    atoms.push(GlobAtom::AnySeq);
                }
            }
            ']' => return None,
            '[' => atoms.push(parse_char_class(&mut chars)?),
            other => atoms.push(GlobAtom::Literal(other.to_ascii_lowercase())),
        }
    }
    Some(atoms)
}

fn atom_matches(atom: &GlobAtom, target_lower: char) -> bool {
    match atom {
        GlobAtom::Literal(expected) => *expected == target_lower,
        GlobAtom::AnyChar => true,
        GlobAtom::AnySeq => false,
        GlobAtom::CharClass {
            negated,
            ranges,
            any,
        } => {
            if *any {
                return true;
            }
            let target_upper = target_lower.to_ascii_uppercase();
            let matches_char =
                |c: char| ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&c)) != *negated;
            matches_char(target_lower) || matches_char(target_upper)
        }
    }
}

fn segment_matches_from(atoms: &[GlobAtom], ai: usize, target: &[char], ti: usize) -> bool {
    let Some(atom) = atoms.get(ai) else {
        return ti == target.len();
    };
    if matches!(atom, GlobAtom::AnySeq) {
        if segment_matches_from(atoms, ai.saturating_add(1), target, ti) {
            return true;
        }
        // A leading `*` / `**` does not match a leading `.` (so `*` / `**` / `*git*`
        // stay allowed, while `*.git` / `.*` / `.[g]it` still match `.git` or `..`).
        if ai == 0 && ti == 0 && target.first() == Some(&'.') {
            return false;
        }
        return ti < target.len() && segment_matches_from(atoms, ai, target, ti.saturating_add(1));
    }
    let Some(&ch) = target.get(ti) else {
        return false;
    };
    atom_matches(atom, ch)
        && segment_matches_from(atoms, ai.saturating_add(1), target, ti.saturating_add(1))
}

fn static_glob_prefix(pattern: &str) -> std::path::PathBuf {
    let mut prefix = std::path::PathBuf::new();
    for segment in pattern.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment.contains(['*', '?', '[']) {
            break;
        }
        prefix.push(segment);
    }
    prefix
}

fn static_prefix_allowed(worktree: &Path, search_path: Option<&str>, prefix: &Path) -> bool {
    if prefix.as_os_str().is_empty() {
        return true;
    }
    if let Some(base) = search_path {
        let base_path = Path::new(base);
        let resolved = if base_path.is_absolute() {
            base_path.to_path_buf()
        } else {
            worktree.join(base_path)
        };
        if !resolved.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return super::policy::worktree_read(worktree, &base_path.join(prefix), true);
        }
    }
    super::policy::worktree_read(worktree, prefix, true)
}

fn expanded_glob_pattern_allowed(
    worktree: &Path,
    search_path: Option<&str>,
    pattern: &str,
) -> bool {
    let trimmed = pattern.trim_start();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.starts_with('~')
        || trimmed.starts_with('@')
        || trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        return false;
    }
    for segment in pattern.split('/') {
        let Some(atoms) = parse_segment_atoms(segment) else {
            return false;
        };
        if segment_matches_from(&atoms, 0, &['.', '.'], 0)
            || segment_matches_from(&atoms, 0, &['.', 'g', 'i', 't'], 0)
        {
            return false;
        }
    }
    static_prefix_allowed(worktree, search_path, &static_glob_prefix(pattern))
}

fn worktree_glob_pattern_allowed(
    worktree: &Path,
    search_path: Option<&str>,
    pattern: &str,
    allow_negation: bool,
) -> bool {
    if pattern.contains('\0') || pattern.contains('\\') {
        return false;
    }
    let normalized = normalize_glob_spaces(pattern);
    if has_extglob(&normalized) {
        return false;
    }
    let candidate = if allow_negation {
        normalized.strip_prefix('!').unwrap_or(&normalized)
    } else {
        normalized.as_str()
    };
    if candidate.trim().is_empty() {
        return false;
    }
    let Some(expanded) = expand_glob_braces(candidate, 0) else {
        return false;
    };
    expanded
        .iter()
        .all(|item| expanded_glob_pattern_allowed(worktree, search_path, item))
}

fn automatic_grep_glob_allowed(
    worktree: &Path,
    search_path: Option<&str>,
    glob: Option<&Value>,
) -> bool {
    match glob {
        None | Some(Value::Null) => true,
        Some(Value::String(glob)) => {
            worktree_glob_pattern_allowed(worktree, search_path, glob, true)
        }
        Some(_) => false,
    }
}

fn automatic_claude_tool_allowed(worktree: &Path, request: &Value) -> bool {
    match request.get("tool_name").and_then(Value::as_str) {
        Some("Edit" | "Write") => request
            .pointer("/input/file_path")
            .and_then(Value::as_str)
            .is_some_and(|path| super::policy::worktree_write(worktree, Path::new(path))),
        Some("Read") => request
            .pointer("/input/file_path")
            .and_then(Value::as_str)
            .is_some_and(|path| super::policy::worktree_read(worktree, Path::new(path), false)),
        Some("Glob") => {
            let path = request.pointer("/input/path");
            automatic_search_path_allowed(worktree, path)
                && request
                    .pointer("/input/pattern")
                    .and_then(Value::as_str)
                    .is_some_and(|pattern| {
                        worktree_glob_pattern_allowed(
                            worktree,
                            path.and_then(Value::as_str),
                            pattern,
                            false,
                        )
                    })
        }
        Some("Grep") => {
            let path = request.pointer("/input/path");
            automatic_search_path_allowed(worktree, path)
                && automatic_grep_glob_allowed(
                    worktree,
                    path.and_then(Value::as_str),
                    request.pointer("/input/glob"),
                )
        }
        // MergeTray checks the session's policy on every request.
        Some(name) => name.starts_with("mcp__mergetray__"),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_claude_tool_policy_confines_reads_searches_and_writes_to_worktree() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        let nested = worktree.join("src");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let inside_file = nested.join("main.rs");
        std::fs::write(&inside_file, "fn main() {}").unwrap();
        let secret = outside.join("mergetray.sqlite");
        std::fs::write(&secret, "db").unwrap();
        std::os::unix::fs::symlink(&secret, worktree.join("db-link")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("outside-dir")).unwrap();

        assert!(automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": inside_file}})
        ));
        assert!(automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": "src/main.rs"}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": secret}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": "db-link"}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": "outside-dir/mergetray.sqlite"}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": "../outside/mergetray.sqlite"}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Read", "input": {"file_path": "."}})
        ));

        for search_tool in ["Glob", "Grep"] {
            assert!(automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"pattern": "*.rs"}})
            ));
            assert!(automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": ".", "pattern": "*.rs"}})
            ));
            assert!(automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": "src", "pattern": "*.rs"}})
            ));
            assert!(!automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": outside, "pattern": "*"}})
            ));
            assert!(!automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": "outside-dir", "pattern": "*"}})
            ));
            assert!(!automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": ".git", "pattern": "*"}})
            ));
            assert!(!automatic_claude_tool_allowed(
                &worktree,
                &json!({"tool_name": search_tool, "input": {"path": "", "pattern": "*"}})
            ));
        }

        for allowed_pattern in [
            "src/**/*.rs",
            "foo..bar/*.rs",
            "**/*.{ts,tsx}",
            "{src,crates}/**/*.rs",
            "src/[a-z]*.rs",
            "*.[jt]sx",
            "**/*git*",
            ".github/**",
            ".env*",
        ] {
            assert!(
                automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Glob", "input": {"pattern": allowed_pattern}})
                ),
                "Glob should allow {allowed_pattern}"
            );
            assert!(
                automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Grep", "input": {"pattern": "fn", "glob": allowed_pattern}})
                ),
                "Grep should allow glob {allowed_pattern}"
            );
        }
        for allowed_grep_glob in ["!*.test.ts", "!**/*.snap", "!{dist,build}/**"] {
            assert!(
                automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Grep", "input": {"pattern": "fn", "glob": allowed_grep_glob}})
                ),
                "Grep should allow negated glob {allowed_grep_glob}"
            );
        }
        assert!(automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Grep", "input": {"path": "src/main.rs", "pattern": "fn", "glob": "main.rs"}})
        ));
        assert!(automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Grep", "input": {"pattern": "fn", "glob": null}})
        ));

        for blocked_pattern in [
            "",
            "/etc/*",
            "~/Library/*",
            "file:///etc/passwd",
            "../../outside/*",
            "src/../../outside/*",
            "..",
            ".git/**",
            ".GIT/**",
            "{/etc/*,*.rs}",
            "{~/.ssh/*,*.rs}",
            "{..,src}/*",
            ".{.,a}/*",
            "{.,a}{.,b}/*",
            "{.git,src}/**",
            ".{git,github}/config",
            "{.git}/config",
            "{-..0}/*",
            "{unclosed",
            "unopened}",
            "[.][.]/*",
            ".[.]/*",
            "[.-.][.-.]/*",
            "[.]git/**",
            ".[g]it/**",
            ".[gG]it/**",
            ".[!G]it/**",
            ".[^G]it/**",
            ".[!A-Z]it/**",
            ".g[!I]t/**",
            ".g[i]t/**",
            "[^a]git/**",
            "[!a][!a]/*",
            "[/]etc/*",
            "[unclosed",
            "unclosed]",
            r"\.\./outside/*",
            r".\git/**",
            r"\/etc/*",
            "@(..|src)/*",
            "+(.)/*",
            "@(.git|src)/**",
            "!(foo)/**",
            "outside-dir/*",
            "db-link",
            ".*",
            "??/*",
        ] {
            assert!(
                !automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Glob", "input": {"pattern": blocked_pattern}})
                ),
                "Glob should block {blocked_pattern}"
            );
            assert!(
                !automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Glob", "input": {"path": ".", "pattern": blocked_pattern}})
                ),
                "Glob with path=. should block {blocked_pattern}"
            );
            assert!(
                !automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Grep", "input": {"pattern": "secret", "glob": blocked_pattern}})
                ),
                "Grep should block glob {blocked_pattern}"
            );
            assert!(
                !automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Grep", "input": {"path": ".", "pattern": "secret", "glob": blocked_pattern}})
                ),
                "Grep with path=. should block glob {blocked_pattern}"
            );
        }
        for blocked_grep_glob in ["!/etc/*", "!../outside/*", "!.git/**", "![.][.]/*", ""] {
            assert!(
                !automatic_claude_tool_allowed(
                    &worktree,
                    &json!({"tool_name": "Grep", "input": {"pattern": "secret", "glob": blocked_grep_glob}})
                ),
                "Grep should block glob {blocked_grep_glob}"
            );
        }
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Grep", "input": {"pattern": "secret", "glob": 123}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Glob", "input": {"path": "."}})
        ));
        let deep_sequential_braces = "{a}".repeat(10_000);
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Glob", "input": {"pattern": deep_sequential_braces}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Grep", "input": {"pattern": "secret", "glob": deep_sequential_braces}})
        ));

        assert!(automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "mcp__mergetray__read_context", "input": {}})
        ));
        assert!(!automatic_claude_tool_allowed(
            &worktree,
            &json!({"tool_name": "Bash", "input": {"command": "cat /etc/passwd"}})
        ));
    }

    fn idle_claude_session(dir: &Path) -> (Core, SessionId) {
        use crate::actions::{Action, ActionOutcome, Actor};
        use crate::domain::{EnvironmentKind, EnvironmentState, StreamKind};
        use crate::ids::EnvironmentId;
        use crate::tools::env::{PathSource, ToolPaths};

        let tools = ToolPaths::from_path_env("/usr/bin:/bin", PathSource::Fallback, None);
        let mut deps = crate::CoreDeps::system(tools, dir.join("worktrees"));
        deps.chats_root = dir.join("chats");
        let core = Core::open_in_memory(deps).unwrap();

        let ActionOutcome::StreamCreated { stream } = core
            .dispatch(
                Actor::Human,
                Action::CreateStream {
                    title: "Autonomous race".to_owned(),
                    intent: String::new(),
                    repository_id: None,
                    parent_id: None,
                    source: None,
                    local_checkout: false,
                    kind: Some(StreamKind::Delivery),
                },
            )
            .unwrap()
        else {
            panic!("expected StreamCreated");
        };

        let now = core.now();
        let environment = Environment {
            id: EnvironmentId::generate(),
            stream_id: stream.id,
            repository_id: None,
            kind: EnvironmentKind::Standalone,
            path: dir.display().to_string(),
            branch: String::new(),
            base_ref: String::new(),
            base_commit: String::new(),
            state: EnvironmentState::Active,
            created_at: now,
            retired_at: None,
        };
        let session = Session {
            id: SessionId::generate(),
            stream_id: stream.id,
            environment_id: environment.id,
            provider: SessionProvider::ClaudeCode,
            provider_thread_id: "claude-thread".to_owned(),
            title: "Monitor session".to_owned(),
            brief: String::new(),
            state: SessionState::Idle,
            state_detail: None,
            current_turn_id: None,
            model: None,
            reasoning_effort: None,
            execution_policy: super::super::ExecutionPolicy::Ordinary,
            approval_level: None,
            reviewed_turn_id: None,
            ended_at: None,
            task: None,
            created_at: now,
            updated_at: now,
        };
        {
            let conn = core.lock().unwrap();
            db::insert_environment(&conn, &environment).unwrap();
            store::insert_session(&conn, &session).unwrap();
        }
        (core, session.id)
    }

    #[test]
    fn active_or_autonomous_turn_waits_for_follow_up_admission() {
        use std::sync::mpsc;
        use std::time::Duration;

        let dir = tempfile::tempdir().unwrap();
        let (core, session_id) = idle_claude_session(dir.path());
        let now = core.now();

        // Hold follow_up_admission to simulate an in-flight follow-up turn startup.
        let admission = core.sessions.follow_up_admission(session_id).unwrap();
        let guard = admission.lock().unwrap();

        let runtime = Arc::clone(&core.sessions);
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = runtime.active_or_autonomous_turn(session_id);
            done_tx.send(result).unwrap();
        });

        assert!(
            done_rx.recv_timeout(Duration::from_millis(50)).is_err(),
            "active_or_autonomous_turn must wait for follow_up_admission before opening a turn"
        );

        // Commit the follow-up turn while still holding follow_up_admission.
        {
            let conn = core.lock().unwrap();
            assert!(
                store::turns_for_session(&conn, session_id)
                    .unwrap()
                    .is_empty()
            );
            let mut updated = store::require_session(&conn, session_id).unwrap();
            assert!(store::record_turn_started(&conn, session_id, "turn-followup", now).unwrap());
            updated.state = SessionState::Working;
            updated.current_turn_id = Some("turn-followup".to_owned());
            store::save_session_state(&conn, &updated).unwrap();
        }
        drop(guard);

        let observed = done_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(observed.as_deref(), Some("turn-followup"));
        let turns = store::turns_for_session(&core.lock().unwrap(), session_id).unwrap();
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].turn_id, "turn-followup");

        // Now simulate end_session racing with an autonomous turn on an idle session.
        {
            let conn = core.lock().unwrap();
            let mut updated = store::require_session(&conn, session_id).unwrap();
            updated.state = SessionState::Idle;
            updated.current_turn_id = None;
            store::save_session_state(&conn, &updated).unwrap();
        }
        let guard = admission.lock().unwrap();
        let runtime = Arc::clone(&core.sessions);
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = runtime.active_or_autonomous_turn(session_id);
            done_tx.send(result).unwrap();
        });
        assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
        {
            let conn = core.lock().unwrap();
            let mut updated = store::require_session(&conn, session_id).unwrap();
            updated.ended_at = Some(now);
            store::save_session_marks(&conn, &updated).unwrap();
        }
        drop(guard);

        let observed = done_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(observed, None);
        let turns = store::turns_for_session(&core.lock().unwrap(), session_id).unwrap();
        assert_eq!(turns.len(), 1);
    }
}
