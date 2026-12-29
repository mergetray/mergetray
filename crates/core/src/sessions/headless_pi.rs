//! Pi sessions that run inside MergeTray: starting, continuing, and stopping
//! their process (`crate::pi`), and recording what its RPC events say. The
//! events are observations, like Claude Code's stream-json: they become turns,
//! states, items, and events through the session runtime, never through
//! `dispatch`. Turn bookkeeping is shared with headless Claude Code.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::headless_provider::{ApprovalResponder, HeadlessProvider};
use super::processes::Processes;
use super::runtime::SessionRuntime;
use super::store;
use super::{ApprovalKind, Session, SessionProvider, UserInputOption, UserInputQuestion};
use crate::domain::Environment;
use crate::error::CoreError;
use crate::ids::ApprovalId;
use crate::pi::events::{Normalizer, model_id};
use crate::pi::process::{Incoming, IncomingHandler, PiError, PiProcess, Spawn};
use crate::pi::{self, APPROVAL_TITLE};
use crate::prompts::AgentTask;
use crate::service::Core;

/// How long a new process may take to start and report its state.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
/// How long Pi may take to accept a prompt or steering message. It answers
/// once the message is accepted, before any model work.
const ACCEPT_TIMEOUT: Duration = Duration::from_secs(60);

/// Pi waits for an answer to these extension dialogs.
const DIALOGS: &[&str] = &["select", "confirm", "input", "editor"];

impl Core {
    /// Where MergeTray keeps the Pi extension it loads (beside the chats folder).
    fn pi_dir(&self) -> PathBuf {
        self.deps.chats_root.with_file_name("pi")
    }

    /// Starts the session's process in its worktree and records the model
    /// and thinking level Pi reports. A resume must find the session's
    /// history: Pi would quietly start an empty session with the same id.
    fn spawn_pi(
        &self,
        session: &Session,
        environment: &Environment,
        resume: bool,
    ) -> Result<Arc<PiProcess>, CoreError> {
        let trusted = self.trusts_agent_config(environment.repository_id)?;
        let exe = self.deps.tools.pi()?;
        self.sessions.pi.remove(session.id);
        self.revoke_control_session(session.id);
        let extension = pi::write_extension(&self.pi_dir())?;
        let automatic = session.execution_policy == super::ExecutionPolicy::WorktreeOnly;
        let cwd = Path::new(&environment.path);
        let config = automatic
            .then(|| {
                pi::automatic_config(pi::user_config_dir().as_deref(), cwd, &self.launch_dir())
            })
            .transpose()?;
        let sandbox = self.command_sandbox(session, environment)?;
        let brief = self.launch_file(
            super::policy::brief_for_policy(
                &session.brief,
                &session.execution_policy,
                sandbox.is_some(),
            )
            .as_bytes(),
        )?;
        let generation = self.sessions.pi.next_generation();
        let scope = self.session_tool_scope(session)?;
        let mcp = self
            .control_server(
                session.id,
                &session.execution_policy,
                SessionProvider::Pi,
                generation,
                scope,
            )?
            .map(|server| self.launch_file(server.to_string().as_bytes()))
            .transpose()
            .inspect_err(|_| self.revoke_control_session(session.id))?;
        let launch_options = pi::LaunchOptions {
            provider_thread_id: &session.provider_thread_id,
            model: session.model.as_deref(),
            reasoning_effort: session.reasoning_effort.as_deref(),
            approval_level: session.approval_level,
            execution_policy: &session.execution_policy,
            sandboxed_commands: sandbox.is_some(),
        };
        let args = pi::arguments(&launch_options, &extension, &brief, trusted);
        let normalizer = Mutex::new(Normalizer::new(&environment.path));
        let runtime = Arc::clone(&self.sessions);
        let mut env = crate::tools::env::child_env(
            &self.deps.tools.path_env,
            session.stream_id,
            &environment.branch,
        );
        pi::configure_env(
            &mut env,
            &launch_options,
            mcp.as_deref(),
            sandbox.as_ref().map(super::sandbox::Sandbox::prefix),
        );
        if let Some(config) = &config {
            let automatic_sessions = self.pi_dir().join("automatic-sessions");
            crate::fs_security::ensure_private_dir(&automatic_sessions)?;
            env.extend([
                ("PI_CODING_AGENT_DIR", config.path().display().to_string()),
                (
                    "PI_CODING_AGENT_SESSION_DIR",
                    automatic_sessions.display().to_string(),
                ),
            ]);
        }
        let handler: IncomingHandler = Arc::new(move |process, incoming| {
            // Pi rereads these inputs when its resources reload.
            let _launch_files = (&brief, &mcp, &config);
            runtime.on_pi(process, incoming, &normalizer);
        });
        let result_schema = (!resume)
            .then(|| {
                session
                    .task
                    .as_ref()
                    .and_then(AgentTask::result_schema)
                    .map(ToString::to_string)
            })
            .flatten();
        let process = PiProcess::spawn(
            &Spawn {
                exe: &exe,
                args,
                cwd: Some(cwd),
                env,
            },
            session.id,
            generation,
            result_schema,
            handler,
        )
        .inspect_err(|_| self.revoke_control_session(session.id))?;
        self.sessions.pi.insert(Arc::clone(&process));
        self.record_pi_startup_state(session, environment, resume, &process)?;
        Ok(process)
    }

    fn record_pi_startup_state(
        &self,
        session: &Session,
        environment: &Environment,
        resume: bool,
        process: &PiProcess,
    ) -> Result<(), CoreError> {
        let started = process
            .request(json!({ "type": "get_state" }), STARTUP_TIMEOUT)
            .map_err(CoreError::from)
            .and_then(|state| {
                if resume && state.get("messageCount").and_then(Value::as_u64) == Some(0) {
                    return Err(CoreError::invalid(format!(
                        "Pi has no history for session {} in {}, so it can't resume it. Start a new session to continue; this one's transcript stays here.",
                        session.provider_thread_id, environment.path
                    )));
                }
                Ok(state)
            });
        let state = match started {
            Ok(state) => state,
            Err(error) => {
                self.sessions.pi.remove(session.id);
                self.revoke_control_session(session.id);
                return Err(error);
            }
        };
        let model = state.get("model").and_then(|model| {
            model_id(
                model.get("provider").and_then(Value::as_str),
                model.get("id").and_then(Value::as_str),
            )
        });
        store::save_session_model(
            &*self.lock()?,
            session.id,
            model.as_deref(),
            state.get("thinkingLevel").and_then(Value::as_str),
        )?;
        self.sessions.changed(session.id);
        Ok(())
    }
}

impl HeadlessProvider for PiProcess {
    const PROVIDER: SessionProvider = SessionProvider::Pi;

    fn processes(runtime: &SessionRuntime) -> &Processes<Self> {
        &runtime.pi
    }

    fn check_effort(effort: &str) -> Result<(), CoreError> {
        Ok(pi::check_thinking(effort)?)
    }

    fn spawn(
        core: &Core,
        session: &Session,
        environment: &Environment,
        resume: bool,
    ) -> Result<Arc<Self>, CoreError> {
        core.spawn_pi(session, environment, resume)
    }

    fn start_turn(&self, core: &Core, text: &str) -> Result<bool, CoreError> {
        let message = match self.take_result_schema() {
            Some(schema) => super::results::append_schema_instructions(text, schema),
            None => text.to_owned(),
        };
        let data = self
            .request(
                json!({ "type": "prompt", "message": message }),
                ACCEPT_TIMEOUT,
            )
            .inspect_err(|error| {
                if matches!(error, PiError::Timeout(_)) {
                    // It may still run the prompt later; nothing would record it.
                    core.sessions.pi.remove(self.session_id);
                }
            })
            .map_err(pi::prompt_error)?;
        Ok(data.get("disposition").and_then(Value::as_str) == Some("handled"))
    }

    fn steer(&self, text: &str) -> Result<(), CoreError> {
        let _queued = self.request(json!({ "type": "steer", "message": text }), ACCEPT_TIMEOUT)?;
        Ok(())
    }

    fn approval_response(
        stored: &store::StoredApproval,
        decision: Option<super::ApprovalDecision>,
        answers: Option<std::collections::BTreeMap<String, Vec<String>>>,
    ) -> Result<Value, CoreError> {
        if let Some(answers) = answers {
            let Some([answer]) = answers.values().next().map(Vec::as_slice) else {
                return Err(CoreError::invalid("Pi expects one answer."));
            };
            if let Some(options) = stored
                .approval
                .request
                .questions
                .first()
                .and_then(|q| q.options.as_ref())
                && !options.iter().any(|option| option.label == *answer)
            {
                return Err(CoreError::invalid("Choose one of the options Pi provided."));
            }
            return Ok(json!({ "value": answer }));
        }
        Ok(pi::approval_response(decision.ok_or_else(|| {
            CoreError::invalid("No approval decision was provided.")
        })?)?)
    }

    fn models(core: &Core) -> Result<Vec<super::ModelOption>, CoreError> {
        let tools = &core.deps.tools;
        super::pi::models(&tools.pi()?, &tools.path_env)
    }
}

impl ApprovalResponder for PiProcess {
    fn respond_approval(&self, request_id: &Value, response: &Value) -> Result<(), CoreError> {
        Ok(self.respond_ui(request_id, response)?)
    }
}

impl SessionRuntime {
    /// Handles one record from (or the end of) a session's Pi process.
    fn on_pi(&self, process: &PiProcess, incoming: Incoming, normalizer: &Mutex<Normalizer>) {
        let session_id = process.session_id;
        if matches!(incoming, Incoming::Message(_)) && !self.pi.accepts_output(process) {
            return;
        }
        let result = match incoming {
            Incoming::Message(message) => match message.get("type").and_then(Value::as_str) {
                Some("extension_ui_request") => self.pi_ui_request(process, &message),
                Some("extension_error") => {
                    tracing::warn!(%session_id, error = ?message.get("error"),
                        extension = ?message.get("extensionPath"), "a Pi extension failed");
                    Ok(())
                }
                Some("response") => {
                    tracing::warn!(%session_id, %message, "Pi sent a response nobody waited for");
                    Ok(())
                }
                _ => normalizer
                    .lock()
                    .map_or_default(|mut normalizer| normalizer.observe(&message))
                    .into_iter()
                    .try_for_each(|observation| {
                        if let crate::claude::stream::Observation::Item {
                            item:
                                super::SessionItem::AgentMessage {
                                    text,
                                    final_answer: true,
                                },
                            ..
                        } = &observation
                            && let Some(conn) = self.writable()?
                            && let Some(turn_id) =
                                store::require_session(&conn, session_id)?.current_turn_id
                        {
                            super::results::capture(
                                &conn,
                                session_id,
                                &turn_id,
                                super::results::unwrap_json_fence(
                                    &self.chat_text(session_id, text),
                                ),
                            )?;
                        }
                        self.apply_observation(session_id, observation)
                    }),
            },
            Incoming::Closed { reason } => self.pi_closed(process, &reason, normalizer),
        };
        if let Err(error) = result {
            tracing::error!(%error, %session_id, "couldn't record a Pi update");
        }
    }

    /// Route extension UI requests to the approval controls or question form.
    fn pi_ui_request(&self, process: &PiProcess, message: &Value) -> Result<(), CoreError> {
        let request_id = message
            .get("id")
            .ok_or_else(|| CoreError::invalid("Pi omitted the extension request id."))?;
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if let Some(question) = pi_question(method, message) {
            return self.record_pi_ui_request(
                process,
                request_id,
                ApprovalKind::Question,
                &json!({ "questions": [question] }),
            );
        }
        let asked = (method == "confirm"
            && message.get("title").and_then(Value::as_str) == Some(APPROVAL_TITLE))
        .then(|| {
            message
                .get("message")
                .and_then(Value::as_str)
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
        })
        .flatten();
        let Some(asked) = asked else {
            if DIALOGS.contains(&method) {
                tracing::warn!(session_id = %process.session_id, %message,
                    "dismissing a Pi extension dialog MergeTray can't show");
                process.respond_ui(request_id, &json!({ "cancelled": true }))?;
            } else if method == "notify"
                && message.get("notifyType").and_then(Value::as_str) != Some("info")
            {
                tracing::warn!(session_id = %process.session_id,
                    notice = ?message.get("message"), "Pi extension notice");
            }
            return Ok(());
        };
        let bash = asked.get("toolName").and_then(Value::as_str) == Some("bash");
        let field = |key: &str| asked.get(key).cloned().unwrap_or(Value::Null);
        let params = json!({
            "itemId": field("toolCallId"),
            "command": if bash { asked.pointer("/input/command") } else { None },
            "reason": Value::Null,
            "permissions": if bash { Value::Null } else { json!({ "tool": field("toolName"), "input": field("input") }) },
            "pi": asked,
        });
        self.record_pi_ui_request(
            process,
            request_id,
            if bash {
                ApprovalKind::Command
            } else {
                ApprovalKind::Permissions
            },
            &params,
        )
    }

    fn record_pi_ui_request(
        &self,
        process: &PiProcess,
        request_id: &Value,
        kind: ApprovalKind,
        request: &Value,
    ) -> Result<(), CoreError> {
        let session = {
            let Some(conn) = self.writable()? else {
                return Ok(());
            };
            store::require_session(&conn, process.session_id)?
        };
        if session.execution_policy == super::ExecutionPolicy::WorktreeOnly {
            process.respond_ui(
                request_id,
                &json!({ "cancelled": true, "confirmed": false }),
            )?;
            return Ok(());
        }
        let Some(turn_id) = session.current_turn_id else {
            process.respond_ui(request_id, &json!({ "cancelled": true }))?;
            return Ok(());
        };
        if !self.record_approval(&store::NewApproval {
            id: ApprovalId::generate(),
            session_id: session.id,
            turn_id: &turn_id,
            kind,
            rpc_request_id: request_id,
            connection_generation: process.generation,
            request,
            created_at: self.clock.now(),
        })? {
            let response = if kind == ApprovalKind::Question {
                json!({ "cancelled": true })
            } else {
                json!({ "confirmed": false })
            };
            process.respond_ui(request_id, &response)?;
        }
        Ok(())
    }

    fn pi_closed(
        &self,
        process: &PiProcess,
        reason: &str,
        normalizer: &Mutex<Normalizer>,
    ) -> Result<(), CoreError> {
        self.headless_closed(
            process,
            || PiError::Closed(reason.to_owned()).to_string(),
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

/// Untimed select and input dialogs use the same form as other agents.
fn pi_question(method: &str, message: &Value) -> Option<UserInputQuestion> {
    if message
        .get("timeout")
        .is_some_and(|timeout| !timeout.is_null())
    {
        return None;
    }
    let question = message.get("title")?.as_str()?;
    let options = match method {
        "input" => None,
        "select" => {
            let choices = message.get("options")?.as_array()?;
            if choices.is_empty() {
                return None;
            }
            Some(
                choices
                    .iter()
                    .map(|value| {
                        Some(UserInputOption {
                            label: value.as_str()?.to_owned(),
                            description: String::new(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()?,
            )
        }
        _ => return None,
    };
    Some(UserInputQuestion {
        id: message.get("id")?.as_str()?.to_owned(),
        header: "Question".to_owned(),
        question: question.to_owned(),
        is_other: false,
        is_secret: false,
        multi_select: false,
        options,
    })
}
