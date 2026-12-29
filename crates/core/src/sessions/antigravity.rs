//! Google Antigravity CLI's ACP session and its translation to the session runtime.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

use super::headless_provider::{ApprovalResponder, HeadlessProvider};
use super::processes::{Incoming, JsonlChild, Processes, Spawn, Supervised};
use super::runtime::{SessionRuntime, lock};
use super::{
    ApprovalDecision, ApprovalKind, ApprovalLevel, ItemStatus, ModelOption, Session, SessionItem,
    SessionProvider, TurnStatus, store,
};
use crate::claude::stream::Observation;
use crate::domain::Environment;
use crate::error::CoreError;
use crate::ids::{ApprovalId, RepositoryId, SessionId};
use crate::prompts::AgentTask;
use crate::service::Core;
use crate::tools::env::ToolPaths;

const PROVIDER: SessionProvider = SessionProvider::Antigravity;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, thiserror::Error)]
pub enum AntigravityError {
    #[error("Antigravity stopped{}", if .0.is_empty() { String::new() } else { format!(": {}", .0) })]
    Closed(String),
    #[error("couldn't talk to Antigravity: {0}")]
    Io(String),
    #[error("{0}")]
    Rpc(String),
    #[error("Antigravity did not answer {method}: {detail}")]
    Timeout { method: String, detail: String },
    #[error("{0}")]
    Protocol(String),
}

#[derive(Default)]
struct PendingRequests {
    inner: Mutex<PendingState>,
}

#[derive(Default)]
struct PendingState {
    waiters: HashMap<u64, mpsc::Sender<Result<Value, String>>>,
    closed: Option<String>,
}

impl PendingRequests {
    fn register(&self, id: u64) -> Result<mpsc::Receiver<Result<Value, String>>, String> {
        let mut state = self
            .inner
            .lock()
            .map_err(|_poisoned| "internal lock poisoned".to_owned())?;
        if let Some(reason) = &state.closed {
            return Err(reason.clone());
        }
        let (tx, rx) = mpsc::channel();
        let _previous = state.waiters.insert(id, tx);
        Ok(rx)
    }

    fn remove(&self, id: u64) {
        if let Ok(mut state) = self.inner.lock() {
            let _removed = state.waiters.remove(&id);
        }
    }

    fn deliver(&self, id: u64, response: Result<Value, String>) -> bool {
        let waiter = self
            .inner
            .lock()
            .ok()
            .and_then(|mut state| state.waiters.remove(&id));
        let Some(waiter) = waiter else {
            return false;
        };
        let _sent = waiter.send(response);
        true
    }

    fn close(&self, reason: &str) {
        if let Ok(mut state) = self.inner.lock() {
            if state.closed.is_none() {
                state.closed = Some(reason.to_owned());
            }
            for (_, waiter) in state.waiters.drain() {
                let _sent = waiter.send(Err(reason.to_owned()));
            }
        }
    }
}

#[derive(Default)]
struct CancelSignal {
    done: Mutex<bool>,
    changed: Condvar,
}

impl CancelSignal {
    fn finish(&self) {
        if let Ok(mut done) = self.done.lock() {
            *done = true;
            self.changed.notify_all();
        }
    }

    /// Waits up to `timeout` for [`Self::finish`]. Returns `true` if the
    /// timeout elapsed before cancellation finished.
    fn wait_for_timeout(&self, timeout: Duration) -> bool {
        let Ok(done) = self.done.lock() else {
            return true;
        };
        let Ok((done, _)) = self
            .changed
            .wait_timeout_while(done, timeout, |finished| !*finished)
        else {
            return true;
        };
        !*done
    }
}

pub(crate) struct Antigravity {
    child: JsonlChild,
    session_id: SessionId,
    pub(crate) generation: u64,
    has_control_server: bool,
    conversation: OnceLock<String>,
    pending: PendingRequests,
    next_id: AtomicU64,
    started_prompt: AtomicBool,
    active_prompt_id: Mutex<Option<u64>>,
    cancelling: AtomicBool,
    cancel_signal: CancelSignal,
    brief: Option<String>,
    result_schema: Option<String>,
    transcript: Mutex<Transcript>,
}

impl Antigravity {
    /// Open and close a scratch ACP session without loading repository config.
    pub(crate) fn probe(tools: &ToolPaths) -> Result<Value, CoreError> {
        let exe = tools.agy()?;
        let scratch = crate::fs_security::private_tempdir()?;
        let process = Self::spawn(
            &Spawn {
                exe: &exe,
                args: acp_args(false),
                cwd: Some(scratch.path()),
                env: vec![("PATH", tools.path_env.clone())],
            },
            SessionId::generate(),
            0,
            false,
            None,
            None,
            None,
        )?;
        let result = process.open(scratch.path(), None, None).and_then(|opened| {
            let _closed = process.request(
                "session/close",
                &json!({"sessionId":process.conversation.get()}),
            )?;
            Ok(opened)
        });
        process.stop();
        result
    }

    fn spawn(
        spawn: &Spawn<'_>,
        session_id: SessionId,
        generation: u64,
        has_control_server: bool,
        brief: Option<String>,
        result_schema: Option<String>,
        runtime: Option<Arc<SessionRuntime>>,
    ) -> Result<Arc<Self>, CoreError> {
        let (child, stdout) =
            JsonlChild::spawn(spawn, PROVIDER.name()).map_err(AntigravityError::Io)?;
        let process = Arc::new(Self {
            child,
            session_id,
            generation,
            has_control_server,
            conversation: OnceLock::new(),
            pending: PendingRequests::default(),
            next_id: AtomicU64::new(1),
            started_prompt: AtomicBool::new(false),
            active_prompt_id: Mutex::new(None),
            cancelling: AtomicBool::new(false),
            cancel_signal: CancelSignal::default(),
            brief,
            result_schema,
            transcript: Mutex::default(),
        });
        JsonlChild::listen(
            &process,
            stdout,
            |process| &process.child,
            move |process, incoming| match incoming {
                Incoming::Message(message) if message.get("method").is_none() => {
                    if let Some(id) = field(&message, "id").as_u64()
                        && process.pending.deliver(id, rpc_result(&message))
                    {
                        return;
                    }
                    if let Some(runtime) = &runtime {
                        runtime.on_antigravity(process, Incoming::Message(message));
                    }
                }
                Incoming::Closed { ref reason } => {
                    process.pending.close(reason);
                    process.cancel_signal.finish();
                    if let Some(runtime) = &runtime {
                        runtime.on_antigravity(process, incoming);
                    }
                }
                Incoming::Message(_) => {
                    if let Some(runtime) = &runtime {
                        runtime.on_antigravity(process, incoming);
                    }
                }
            },
        )
        .map_err(AntigravityError::Io)?;
        Ok(process)
    }

    fn write(&self, message: &Value) -> Result<(), CoreError> {
        self.child
            .write(message, AntigravityError::Io, AntigravityError::Closed)
            .map_err(CoreError::from)
    }

    fn request(&self, method: &str, params: &Value) -> Result<Value, CoreError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let rx = self
            .pending
            .register(id)
            .map_err(|error| AntigravityError::Rpc(format!("Antigravity {method}: {error}")))?;
        if let Err(error) =
            self.write(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
        {
            self.pending.remove(id);
            return Err(error);
        }
        match rx.recv_timeout(STARTUP_TIMEOUT) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => {
                Err(AntigravityError::Rpc(format!("Antigravity {method}: {error}")).into())
            }
            Err(error) => {
                self.pending.remove(id);
                Err(AntigravityError::Timeout {
                    method: method.to_owned(),
                    detail: error.to_string(),
                }
                .into())
            }
        }
    }

    fn open(
        &self,
        cwd: &Path,
        resume: Option<&str>,
        mcp: Option<Value>,
    ) -> Result<Value, CoreError> {
        let initialized = self.request("initialize", &json!({
            "protocolVersion":1,"clientCapabilities":{},
            "clientInfo":{"name":"mergetray","title":"MergeTray","version":env!("CARGO_PKG_VERSION")}
        })).map_err(|error| AntigravityError::Rpc(format!(
            "{error}. Check that your Antigravity CLI supports `agy acp`."
        )))?;
        if field(&initialized, "protocolVersion").as_u64() != Some(1) {
            return Err(AntigravityError::Protocol(
                "Antigravity did not negotiate ACP version 1.".to_owned(),
            )
            .into());
        }

        let (method, params) = if let Some(id) = resume {
            if initialized
                .pointer("/agentCapabilities/sessionCapabilities/resume")
                .is_none()
            {
                return Err(AntigravityError::Protocol(
                    "This version of Antigravity does not support ACP session resume.".to_owned(),
                )
                .into());
            }
            (
                "session/resume",
                json!({"cwd":cwd,"sessionId":id,"mcpServers":mcp.into_iter().collect::<Vec<_>>() }),
            )
        } else {
            (
                "session/new",
                json!({"cwd":cwd,"mcpServers":mcp.into_iter().collect::<Vec<_>>() }),
            )
        };
        let opened = self.request(method, &params).map_err(|error| {
            if error.to_string().contains("Authentication required") {
                CoreError::from(AntigravityError::Rpc(format!(
                    "{error}. Run `agy acp --login` in a terminal and try again."
                )))
            } else {
                error
            }
        })?;
        let id = field(&opened, "sessionId")
            .as_str()
            .or(resume)
            .ok_or_else(|| {
                AntigravityError::Protocol(
                    "Antigravity did not return an ACP session ID.".to_owned(),
                )
            })?;
        self.conversation.set(id.to_owned()).map_err(|_id| {
            AntigravityError::Protocol("Antigravity already has a session.".to_owned())
        })?;
        Ok(opened)
    }

    fn configure(&self, opened: &Value, session: &Session) -> Result<Value, CoreError> {
        let mut options = field(opened, "configOptions").clone();
        // Sessions default to `auto` mode unless a person chose another mode
        // (or `Default` to keep Antigravity's own mode, or `Full access` via
        // `--dangerously-skip-permissions`). Automatic (`WorktreeOnly`) steps
        // also request `auto` mode when not running with Full access; revisit
        // hardening this in the future (e.g. `--sandbox` and verifiable ACP
        // tool/MCP identities).
        let mode = match session.approval_level {
            Some(ApprovalLevel::AntigravityAcceptEdits) => Some("accept-edits"),
            Some(ApprovalLevel::AntigravityAuto) | None => Some("auto"),
            Some(ApprovalLevel::AntigravityPlan) => Some("plan"),
            Some(
                ApprovalLevel::AntigravityDefault
                | ApprovalLevel::AntigravityFullAccess
                | ApprovalLevel::ClaudeManual
                | ApprovalLevel::ClaudeAcceptEdits
                | ApprovalLevel::ClaudeAuto
                | ApprovalLevel::ClaudePlan
                | ApprovalLevel::CodexReadOnly
                | ApprovalLevel::CodexAsk
                | ApprovalLevel::CodexAuto
                | ApprovalLevel::CodexFullAccess
                | ApprovalLevel::PiAskCommands
                | ApprovalLevel::PiAskOutside,
            ) => None,
        };
        if let Some(mode) = mode {
            let configured = self.set_mode(opened, &options, mode).map_err(
                |error| match error {
                    SetModeError::Failed(error) => error,
                    // Automatic steps have no approval-level choice, so "choose Default" can't help.
                    SetModeError::Unavailable
                        if session.execution_policy == super::ExecutionPolicy::WorktreeOnly =>
                    {
                        CoreError::invalid(
                            "This Antigravity version has no Auto mode, which automatic steps \
                             need. Update Antigravity or choose Agent on click.",
                        )
                    }
                    SetModeError::Unavailable => CoreError::invalid(format!(
                        "Antigravity doesn't offer {mode} mode here. Choose Default and try again."
                    )),
                },
            )?;
            if let Some(configured) = configured {
                options = configured;
            }
        }
        for (category, value) in [
            ("model", session.model.as_deref()),
            ("thought_level", session.reasoning_effort.as_deref()),
        ] {
            let Some(value) = value else { continue };
            let option = config_option(&options, category);
            if field(option, "currentValue").as_str() != Some(value) {
                let config_id = field(option, "id").as_str().ok_or_else(|| {
                    CoreError::invalid(format!("Antigravity did not offer the {category} setting."))
                })?;
                let configured = self.request(
                    "session/set_config_option",
                    &json!({
                        "sessionId":self.conversation.get(),"configId":config_id,"value":value
                    }),
                )?;
                options = field(&configured, "configOptions").clone();
            }
        }
        Ok(options)
    }

    /// Switches to `mode` through ACP's session modes or a mode config
    /// option, whichever the runtime offers. Returns the config options when
    /// they changed.
    fn set_mode(
        &self,
        opened: &Value,
        options: &Value,
        mode: &str,
    ) -> Result<Option<Value>, SetModeError> {
        let session_id = self.conversation.get();
        let option = config_option(options, "mode");
        if field(option, "currentValue").as_str() == Some(mode) {
            return Ok(None);
        }
        if let Some(config_id) = field(option, "id").as_str()
            && offers(field(option, "options"), "value", mode)
        {
            let configured = self.request(
                "session/set_config_option",
                &json!({"sessionId":session_id,"configId":config_id,"value":mode}),
            )?;
            return Ok(Some(field(&configured, "configOptions").clone()));
        }
        let modes = field(opened, "modes");
        if field(modes, "currentModeId").as_str() == Some(mode) {
            return Ok(None);
        }
        if offers(field(modes, "availableModes"), "id", mode) {
            let _set = self.request(
                "session/set_mode",
                &json!({"sessionId":session_id,"modeId":mode}),
            )?;
            return Ok(None);
        }
        Err(SetModeError::Unavailable)
    }

    pub(super) fn respond(&self, id: &Value, result: &Value) -> Result<(), CoreError> {
        self.write(&json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

/// Why [`Antigravity::set_mode`] couldn't switch modes.
enum SetModeError {
    /// This Antigravity doesn't offer the mode.
    Unavailable,
    /// The request to switch failed.
    Failed(CoreError),
}

impl From<CoreError> for SetModeError {
    fn from(error: CoreError) -> Self {
        Self::Failed(error)
    }
}

impl Supervised for Antigravity {
    fn session_id(&self) -> SessionId {
        self.session_id
    }
    fn generation(&self) -> u64 {
        self.generation
    }
    fn is_alive(&self) -> bool {
        self.child.is_alive()
    }
    fn was_stopped(&self) -> bool {
        self.child.was_stopped()
    }
    fn stop(&self) {
        self.cancel_signal.finish();
        self.child.stop();
    }
}

fn require_repository_trust(
    conn: &rusqlite::Connection,
    repository_id: Option<RepositoryId>,
) -> Result<(), CoreError> {
    if let Some(repository_id) = repository_id
        && crate::db::require_repository(conn, repository_id)?.agent_config_trusted != Some(true)
    {
        return Err(CoreError::invalid(
            "Antigravity requires repository config trust. Change it in Settings → Repositories.",
        ));
    }
    Ok(())
}

impl HeadlessProvider for Antigravity {
    const PROVIDER: SessionProvider = PROVIDER;
    const PERSISTS_MODEL_BEFORE_SPAWN: bool = false;
    const SUPPORTS_STEER: bool = false;

    fn processes(runtime: &SessionRuntime) -> &Processes<Self> {
        &runtime.antigravity
    }

    fn check_launch(
        conn: &rusqlite::Connection,
        repository_id: Option<RepositoryId>,
    ) -> Result<(), CoreError> {
        require_repository_trust(conn, repository_id)
    }

    fn check_effort(_effort: &str) -> Result<(), CoreError> {
        Ok(())
    }

    fn initial_thread_id() -> String {
        // ACP assigns its own ID when the conversation opens.
        format!("agy-pending-{}", uuid::Uuid::new_v4())
    }

    fn spawn(
        core: &Core,
        session: &Session,
        environment: &Environment,
        resume: bool,
    ) -> Result<Arc<Self>, CoreError> {
        // Re-check trust right before spawning in case it was revoked during worktree preparation.
        require_repository_trust(&*core.lock()?, environment.repository_id)?;
        let exe = core.deps.tools.agy()?;
        let cwd = Path::new(&environment.path);
        let registry = &core.sessions.antigravity;
        registry.remove(session.id);
        let generation = registry.next_generation();
        let resume = resume && !session.provider_thread_id.starts_with("agy-pending-");
        let scope = core.session_tool_scope(session)?;
        let mcp = core
            .control_server(
                session.id,
                &session.execution_policy,
                PROVIDER,
                generation,
                scope,
            )?
            .map(|server| {
                let env: Vec<_> = field(&server, "env").as_object().into_iter().flatten()
                    .map(|(name, value)| json!({"name":name,"value":value})).collect();
                json!({"name":"mergetray","command":field(&server, "command"),"args":field(&server, "args"),"env":env})
            });
        let opened = (|| {
            let process = Antigravity::spawn(
                &Spawn {
                    exe: &exe,
                    args: acp_args(
                        session.approval_level == Some(ApprovalLevel::AntigravityFullAccess),
                    ),
                    cwd: Some(cwd),
                    env: crate::tools::env::child_env(
                        &core.deps.tools.path_env,
                        session.stream_id,
                        &environment.branch,
                    ),
                },
                session.id,
                generation,
                mcp.is_some(),
                (!resume).then(|| {
                    super::policy::brief_for_policy(
                        &session.brief,
                        &session.execution_policy,
                        false,
                    )
                }),
                (!resume)
                    .then(|| {
                        session
                            .task
                            .as_ref()
                            .and_then(AgentTask::result_schema)
                            .map(ToString::to_string)
                    })
                    .flatten(),
                Some(Arc::clone(&core.sessions)),
            )?;
            registry.insert(Arc::clone(&process));
            let opened = process.open(
                cwd,
                resume.then_some(session.provider_thread_id.as_str()),
                mcp,
            )?;
            let mut session = session.clone();
            session
                .provider_thread_id
                .clone_from(process.conversation.get().ok_or_else(|| {
                    AntigravityError::Protocol(
                        "Antigravity did not open a conversation.".to_owned(),
                    )
                })?);
            store::save_session_identity(&*core.lock()?, &session)?;
            let options = process.configure(&opened, &session)?;
            save_config(&*core.lock()?, session.id, &options)?;
            core.sessions.changed(session.id);
            Ok(process)
        })();
        if opened.is_err() {
            registry.remove(session.id);
            core.revoke_control_session(session.id);
        }
        opened
    }

    fn start_turn(&self, _core: &Core, text: &str) -> Result<bool, CoreError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let first = !self.started_prompt.swap(true, Ordering::SeqCst);
        let mut text = match &self.brief {
            Some(brief) if first => format!("{brief}\n\n{text}"),
            _ => text.to_owned(),
        };
        if first && let Some(schema) = &self.result_schema {
            text = super::results::append_schema_instructions(&text, schema);
        }
        *lock(&self.active_prompt_id)? = Some(id);
        if let Err(error) = self.write(&json!({
            "jsonrpc":"2.0","id":id,"method":"session/prompt",
            "params":{"sessionId":self.conversation.get(),"prompt":[{"type":"text","text":text}]}
        })) {
            let mut active = lock(&self.active_prompt_id)?;
            if *active == Some(id) {
                *active = None;
            }
            return Err(error);
        }
        Ok(false)
    }

    fn interrupt(runtime: &SessionRuntime, session_id: SessionId) -> bool {
        let Some(process) = runtime.antigravity.running(session_id) else {
            return false;
        };
        if !process.cancelling.swap(true, Ordering::SeqCst) {
            let cancelled = process.write(&json!({
                "jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":process.conversation.get()}
            }));
            if cancelled.is_err() {
                process.stop();
            } else {
                let waiting = Arc::clone(&process);
                if std::thread::Builder::new()
                    .name("agy-cancel".to_owned())
                    .spawn(move || {
                        if waiting.cancel_signal.wait_for_timeout(CANCEL_TIMEOUT) {
                            waiting.stop();
                        }
                    })
                    .is_err()
                {
                    process.stop();
                }
            }
        }
        true
    }

    fn approval_response(
        stored: &store::StoredApproval,
        decision: Option<ApprovalDecision>,
        _answers: Option<BTreeMap<String, Vec<String>>>,
    ) -> Result<Value, CoreError> {
        let kinds: &[&str] = match decision {
            Some(ApprovalDecision::Accept) => &["allow_once"],
            Some(ApprovalDecision::AcceptForSession) => &["allow_always", "allow_once"],
            Some(ApprovalDecision::Decline) => &["reject_once"],
            None => {
                return Err(CoreError::invalid(
                    "Choose whether to allow the Antigravity tool call.",
                ));
            }
        };
        Ok(select_permission(&stored.request, kinds))
    }

    fn models(core: &Core) -> Result<Vec<ModelOption>, CoreError> {
        let opened = Self::probe(&core.deps.tools)?;
        Ok(model_options(field(&opened, "configOptions")))
    }
}

impl ApprovalResponder for Antigravity {
    fn respond_approval(&self, request_id: &Value, response: &Value) -> Result<(), CoreError> {
        self.respond(request_id, response)
    }
}

fn acp_args(full_access: bool) -> Vec<String> {
    let mut args = vec!["acp".to_owned(), "--process-per-session".to_owned()];
    if full_access {
        args.push("--dangerously-skip-permissions".to_owned());
    }
    args
}

fn rpc_result(message: &Value) -> Result<Value, String> {
    if let Some(result) = message.get("result") {
        return Ok(result.clone());
    }
    Err(message
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("invalid ACP response")
        .to_owned())
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

fn config_option<'a>(options: &'a Value, category: &str) -> &'a Value {
    options
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| field(option, "category").as_str() == Some(category))
        .unwrap_or(&Value::Null)
}

/// Whether a list of choices has one whose `key` is `value`.
fn offers(choices: &Value, key: &str, value: &str) -> bool {
    choices
        .as_array()
        .into_iter()
        .flatten()
        .any(|choice| field(choice, key).as_str() == Some(value))
}

/// The command a tool call will run: its raw input when Antigravity sends
/// one, else its title.
fn command_text(tool: &Value) -> &Value {
    tool.pointer("/rawInput/CommandLine")
        .filter(|value| value.is_string())
        .unwrap_or_else(|| field(tool, "title"))
}

fn model_options(options: &Value) -> Vec<ModelOption> {
    let model = config_option(options, "model");
    let thought = config_option(options, "thought_level");
    let efforts: Vec<_> = field(thought, "options")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| field(option, "value").as_str().map(ToOwned::to_owned))
        .collect();
    field(model, "options")
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let id = field(option, "value").as_str()?;
            Some(ModelOption {
                id: id.to_owned(),
                display_name: field(option, "name").as_str()?.to_owned(),
                is_default: field(model, "currentValue").as_str() == Some(id),
                resolved_id: None,
                efforts: efforts.clone(),
                default_effort: field(thought, "currentValue")
                    .as_str()
                    .map(ToOwned::to_owned),
            })
        })
        .collect()
}

fn save_config(
    conn: &rusqlite::Connection,
    id: SessionId,
    options: &Value,
) -> Result<(), CoreError> {
    store::save_session_model(
        conn,
        id,
        field(config_option(options, "model"), "currentValue").as_str(),
        field(config_option(options, "thought_level"), "currentValue").as_str(),
    )
}

fn cancelled_permission() -> Value {
    json!({"outcome":{"outcome":"cancelled"}})
}

fn select_permission(request: &Value, kinds: &[&str]) -> Value {
    let options = field(request, "options").as_array();
    let option = kinds.iter().find_map(|kind| {
        options
            .into_iter()
            .flatten()
            .find(|option| field(option, "kind").as_str() == Some(*kind))
            .and_then(|option| field(option, "optionId").as_str())
    });
    option.map_or_else(
        cancelled_permission,
        |id| json!({"outcome":{"outcome":"selected","optionId":id}}),
    )
}

/// Whether an ACP permission request's `toolCall` names a MergeTray session MCP tool
/// available to `session`. Antigravity exposes MCP tools from server `"mergetray"` as
/// `mcp_mergetray_<tool>` with `kind: "other"`. Checking against the session's scoped
/// catalog avoids matching other servers whose names begin with `mergetray_` or tools
/// unavailable to this session type.
fn is_mergetray_mcp_tool(tool: &Value, task: Option<&AgentTask>) -> bool {
    let scope = crate::external_actions::SessionToolScope {
        active_review: matches!(task, Some(AgentTask::LocalReview { .. })),
        ..crate::external_actions::SessionToolScope::default()
    };
    field(tool, "kind").as_str() == Some("other")
        && field(tool, "name")
            .as_str()
            .and_then(|name| name.strip_prefix("mcp_mergetray_"))
            .is_some_and(|name| crate::external_actions::is_session_tool(name, scope))
}

/// Stable key for emulating "Approve for session" when `agy acp` only offers
/// `allow_once`. Commands match a safe program (or subcommand) prefix for
/// simple single commands and fall back to exact command text for compound,
/// shell-wrapper, or destructive commands. Non-command tools match by
/// `(kind, name)`, falling back to `(kind, title)`.
fn session_approval_key(tool: &Value) -> Option<String> {
    if field(tool, "kind") == "execute" {
        let command = command_text(tool).as_str()?.trim();
        if command.is_empty() {
            return None;
        }
        return Some(command_approval_key(command));
    }
    let kind = field(tool, "kind").as_str().unwrap_or_default();
    if let Some(name) = field(tool, "name")
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        return Some(format!("tool:name:{kind}\0{name}"));
    }
    field(tool, "title")
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(|title| format!("tool:title:{kind}\0{title}"))
}

fn command_approval_key(command: &str) -> String {
    let exact = || format!("cmd:exact:{command}");
    let Some(words) = split_simple_command(command) else {
        return exact();
    };
    let Some(program) = words.first() else {
        return exact();
    };
    if program.contains('=') {
        return exact();
    }
    let basename = Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program);
    if is_exact_only_command(basename) {
        return exact();
    }
    if basename == "gh" {
        let Some(sub) = words.get(1).filter(|arg| !arg.starts_with('-')) else {
            return exact();
        };
        if sub == "api" {
            return exact();
        }
        if words.len() == 2 {
            return format!("cmd:prefix2:{program}\0{sub}");
        }
        if let Some(action) = words.get(2).filter(|arg| !arg.starts_with('-')) {
            return format!("cmd:prefix3:{program}\0{sub}\0{action}");
        }
        return exact();
    }
    if is_subcommand_cli(basename) {
        let Some(sub) = words.get(1).filter(|arg| !arg.starts_with('-')) else {
            return exact();
        };
        if is_exact_only_subcommand(basename, sub) {
            return exact();
        }
        if is_script_runner_subcommand(basename, sub) {
            return words
                .get(2)
                .filter(|arg| !arg.starts_with('-'))
                .map_or_else(exact, |script| {
                    format!("cmd:prefix3:{program}\0{sub}\0{script}")
                });
        }
        return format!("cmd:prefix2:{program}\0{sub}");
    }
    format!("cmd:prefix1:{program}")
}

fn is_exact_only_command(basename: &str) -> bool {
    matches!(
        basename,
        "sh" | "bash"
            | "zsh"
            | "fish"
            | "dash"
            | "ksh"
            | "csh"
            | "tcsh"
            | "eval"
            | "exec"
            | "source"
            | "."
            | "command"
            | "env"
            | "sudo"
            | "su"
            | "doas"
            | "xargs"
            | "nohup"
            | "timeout"
            | "time"
            | "nice"
            | "caffeinate"
            | "watch"
            | "npx"
            | "pnpx"
            | "bunx"
            | "make"
            | "just"
            | "tee"
            | "python"
            | "python3"
            | "node"
            | "ruby"
            | "perl"
            | "php"
            | "osascript"
            | "awk"
            | "sed"
            | "find"
            | "rm"
            | "rmdir"
            | "mv"
            | "chmod"
            | "chown"
            | "kill"
            | "killall"
            | "pkill"
            | "dd"
            | "mkfs"
            | "curl"
            | "wget"
            | "ssh"
            | "scp"
            | "rsync"
            | "nc"
            | "ncat"
    )
}

fn is_exact_only_subcommand(basename: &str, sub: &str) -> bool {
    matches!(
        (basename, sub),
        ("uv" | "poetry" | "docker" | "kubectl", "run")
            | (
                "npm" | "pnpm" | "yarn" | "bun" | "mise" | "docker" | "kubectl",
                "exec"
            )
            | ("pnpm" | "yarn", "dlx")
            | ("bun", "x")
    )
}

fn is_script_runner_subcommand(basename: &str, sub: &str) -> bool {
    matches!(
        (basename, sub),
        ("npm" | "pnpm" | "yarn" | "bun" | "mise", "run")
    )
}

fn is_subcommand_cli(basename: &str) -> bool {
    matches!(
        basename,
        "git"
            | "cargo"
            | "npm"
            | "pnpm"
            | "yarn"
            | "bun"
            | "docker"
            | "kubectl"
            | "brew"
            | "rustup"
            | "go"
            | "uv"
            | "pip"
            | "pip3"
            | "poetry"
            | "mise"
            | "asdf"
            | "jj"
            | "hg"
            | "systemctl"
            | "launchctl"
            | "diskutil"
            | "defaults"
            | "xcodebuild"
            | "xcrun"
            | "swift"
            | "tauri"
            | "agy"
            | "codex"
            | "claude"
            | "pi"
    )
}

/// Splits a simple single shell command into words, returning `None` if it uses
/// chaining, redirection, command substitution, escapes, or unclosed quotes.
fn split_simple_command(command: &str) -> Option<Vec<String>> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Quote {
        None,
        Single,
        Double,
    }

    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quote = Quote::None;

    for ch in command.chars() {
        match quote {
            Quote::Single => {
                if ch == '\'' {
                    quote = Quote::None;
                } else {
                    current.push(ch);
                }
            }
            Quote::Double => match ch {
                '"' => quote = Quote::None,
                '`' | '$' | '\\' | '\n' | '\r' => return None,
                _ => current.push(ch),
            },
            Quote::None => match ch {
                '\'' => {
                    quote = Quote::Single;
                    in_word = true;
                }
                '"' => {
                    quote = Quote::Double;
                    in_word = true;
                }
                '|' | '&' | ';' | '>' | '<' | '`' | '(' | ')' | '{' | '}' | '\\' | '$' | '\n'
                | '\r' => return None,
                c if c.is_whitespace() => {
                    if in_word {
                        words.push(std::mem::take(&mut current));
                        in_word = false;
                    }
                }
                _ => {
                    current.push(ch);
                    in_word = true;
                }
            },
        }
    }

    if quote != Quote::None {
        return None;
    }
    if in_word {
        words.push(current);
    }
    (!words.is_empty()).then_some(words)
}

impl SessionRuntime {
    fn on_antigravity(&self, process: &Antigravity, incoming: Incoming) {
        let id = process.session_id;
        let result = match incoming {
            Incoming::Closed { reason } => self.headless_closed(
                process,
                || format!("Antigravity stopped: {reason}"),
                || lock(&process.transcript)?.finish(self, id, false),
            ),
            Incoming::Message(message) => self.antigravity_message(process, &message),
        };
        if let Err(error) = result {
            tracing::error!(%error, session_id = %id, "couldn't record an Antigravity update");
        }
    }

    fn antigravity_message(&self, process: &Antigravity, message: &Value) -> Result<(), CoreError> {
        let id = process.session_id;
        if !self.antigravity.accepts_output(process) {
            return Ok(());
        }
        let params = field(message, "params");
        match field(message, "method").as_str() {
            Some("session/update")
                if process.started_prompt.load(Ordering::SeqCst)
                    && field(params, "sessionId").as_str() == process.conversation.get().map(String::as_str) => {
                let update = field(params, "update");
                if field(update, "sessionUpdate").as_str() == Some("config_option_update") {
                    if let Some(conn) = self.writable()? {
                        save_config(&conn, id, field(update, "configOptions"))?;
                    }
                    self.changed(id);
                } else {
                    lock(&process.transcript)?.update(self, id, update)?;
                }
            }
            Some("session/request_permission") => {
                let request_id = field(message, "id");
                if !self.antigravity_permission(process, request_id, params).unwrap_or_else(|error| {
                    tracing::error!(%error, session_id = %id, "couldn't record Antigravity permission request");
                    false
                }) {
                    process.respond(request_id, &cancelled_permission())?;
                }
            }
            Some(_) if message.get("id").is_some() => process.write(&json!({
                "jsonrpc":"2.0","id":field(message, "id"),"error":{"code":-32601,"message":"Unsupported ACP client method"}
            }))?,
            None => self.antigravity_prompt_response(process, message)?,
            _ => {}
        }
        Ok(())
    }

    fn antigravity_prompt_response(
        &self,
        process: &Antigravity,
        message: &Value,
    ) -> Result<(), CoreError> {
        let id = process.session_id;
        let Some(response_id) = field(message, "id").as_u64() else {
            tracing::warn!(
                session_id = %id,
                response_id = %field(message, "id"),
                "ignoring Antigravity JSON-RPC response without numeric id"
            );
            return Ok(());
        };
        let matched = {
            let mut active = lock(&process.active_prompt_id)?;
            if *active == Some(response_id) {
                *active = None;
                true
            } else {
                false
            }
        };
        if !matched {
            tracing::warn!(
                session_id = %id,
                response_id,
                "ignoring Antigravity JSON-RPC response for non-active prompt id"
            );
            return Ok(());
        }
        let response = rpc_result(message);
        let cancelled = process.cancelling.load(Ordering::SeqCst);
        let (status, error) = if cancelled
            || response
                .as_ref()
                .is_ok_and(|result| field(result, "stopReason") == "cancelled")
        {
            (TurnStatus::Interrupted, None)
        } else {
            match &response {
                Ok(result) => match field(result, "stopReason").as_str() {
                    Some("end_turn") => (TurnStatus::Completed, None),
                    Some(reason) => (
                        TurnStatus::Failed,
                        Some(format!("Antigravity stopped before finishing ({reason}).")),
                    ),
                    None => (
                        TurnStatus::Failed,
                        Some("Antigravity ended the turn without a stop reason.".to_owned()),
                    ),
                },
                Err(error) => (TurnStatus::Failed, Some(error.clone())),
            }
        };
        lock(&process.transcript)?.finish(self, id, status == TurnStatus::Completed)?;
        if cancelled {
            process.stop();
        }
        let usage = response
            .as_ref()
            .ok()
            .and_then(|result| super::usage::acp_usage(result.get("usage")))
            .map(|counts| -> Result<_, CoreError> {
                let model = store::require_session(&*lock(&self.conn)?, id)?
                    .model
                    .unwrap_or_default();
                Ok(HashMap::from([(model, counts)]))
            })
            .transpose()?;
        self.finish_headless_turn(id, status, error.as_deref(), usage.as_ref())
    }

    fn antigravity_permission(
        &self,
        process: &Antigravity,
        request_id: &Value,
        params: &Value,
    ) -> Result<bool, CoreError> {
        if process.cancelling.load(Ordering::SeqCst)
            || field(params, "sessionId").as_str() != process.conversation.get().map(String::as_str)
        {
            return Ok(false);
        }
        let tool = field(params, "toolCall");
        let session_key = session_approval_key(tool);
        let (session, approved_for_session) = {
            let Some(conn) = self.writable()? else {
                return Ok(false);
            };
            let session = store::require_session(&conn, process.session_id)?;
            let approved = if session.execution_policy.is_ordinary()
                && let Some(key) = session_key.as_deref()
            {
                store::session_has_approval_key(&conn, process.session_id, key)?
            } else {
                false
            };
            (session, approved)
        };
        let Some(turn_id) = session.current_turn_id else {
            return Ok(false);
        };
        if session.execution_policy == super::ExecutionPolicy::WorktreeOnly {
            // Automatic steps run unattended: allow MergeTray's own session MCP tools
            // (MergeTray checks the session's policy on every MCP call) and decline all
            // other permission escalation prompts.
            let decision = if process.has_control_server
                && is_mergetray_mcp_tool(tool, session.task.as_ref())
            {
                select_permission(params, &["allow_once"])
            } else {
                select_permission(params, &["reject_once"])
            };
            process.respond(request_id, &decision)?;
            return Ok(true);
        }
        if (session.execution_policy.is_ordinary()
            && session.approval_level == Some(ApprovalLevel::AntigravityFullAccess))
            || approved_for_session
        {
            // Antigravity ACP can still send session/request_permission (e.g. for MCP tools)
            // even with --dangerously-skip-permissions; honor explicit Full access and
            // per-session approvals here while MergeTray's own MCP policy and human
            // workflow approval gates remain enforced.
            let decision = select_permission(params, &["allow_always", "allow_once"]);
            process.respond(request_id, &decision)?;
            return Ok(true);
        }
        let command = field(tool, "kind") == "execute";
        self.record_approval(&store::NewApproval {
            id: ApprovalId::generate(),
            session_id: process.session_id,
            turn_id: &turn_id,
            kind: if command {
                ApprovalKind::Command
            } else {
                ApprovalKind::Permissions
            },
            rpc_request_id: request_id,
            connection_generation: process.generation,
            request: &json!({
                "itemId":field(tool, "toolCallId"),
                "command": command.then(|| command_text(tool)),
                "reason":(!command).then(|| field(tool, "title")),
                "permissions":(!command).then(|| field(tool, "rawInput")),
                "options":field(params, "options"),
                "toolKind":field(tool, "kind"),
                "toolName":field(tool, "name"),
                "sessionApprovalKey":session_key,
            }),
            created_at: self.clock.now(),
        })
    }
}

#[derive(Default)]
struct Transcript {
    text: Option<Chunk>,
    tools: HashMap<String, SessionItem>,
}

struct Chunk {
    id: String,
    message_id: Option<String>,
    text: String,
    thought: bool,
}

impl Transcript {
    fn update(
        &mut self,
        runtime: &SessionRuntime,
        id: SessionId,
        update: &Value,
    ) -> Result<(), CoreError> {
        match field(update, "sessionUpdate").as_str() {
            Some(kind @ ("agent_message_chunk" | "agent_thought_chunk")) => {
                let Some(delta) = update.pointer("/content/text").and_then(Value::as_str) else {
                    return Ok(());
                };
                let thought = kind == "agent_thought_chunk";
                let message_id = field(update, "messageId").as_str();
                if self.text.as_ref().is_some_and(|chunk| {
                    chunk.thought != thought || chunk.message_id.as_deref() != message_id
                }) {
                    self.flush_text(runtime, id, false)?;
                }
                let chunk = self.text.get_or_insert_with(|| Chunk {
                    id: uuid::Uuid::now_v7().to_string(),
                    message_id: message_id.map(ToOwned::to_owned),
                    text: String::new(),
                    thought,
                });
                chunk.text.push_str(delta);
                if !thought {
                    runtime.apply_observation(
                        id,
                        Observation::Delta {
                            item_id: chunk.id.clone(),
                            delta: delta.to_owned(),
                        },
                    )?;
                }
            }
            Some("tool_call" | "tool_call_update") => {
                self.flush_text(runtime, id, false)?;
                self.tool(runtime, id, update)?;
            }
            Some("plan") => {
                self.flush_text(runtime, id, false)?;
                let entries = field(update, "entries")
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| field(entry, "content").as_str())
                    .collect::<Vec<_>>();
                runtime.apply_observation(
                    id,
                    Observation::Item {
                        item_id: uuid::Uuid::now_v7().to_string(),
                        item: SessionItem::Plan {
                            text: entries.join("\n"),
                        },
                    },
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn tool(
        &mut self,
        runtime: &SessionRuntime,
        id: SessionId,
        update: &Value,
    ) -> Result<(), CoreError> {
        let Some(item_id) = field(update, "toolCallId").as_str() else {
            return Ok(());
        };
        let title = field(update, "title").as_str();
        let status = match field(update, "status").as_str() {
            Some("completed") => ItemStatus::Completed,
            Some("failed") => ItemStatus::Failed,
            _ => ItemStatus::InProgress,
        };
        let mut item = self
            .tools
            .remove(item_id)
            .unwrap_or_else(|| SessionItem::ToolCall {
                name: field(update, "name")
                    .as_str()
                    .or(title)
                    .unwrap_or("Antigravity tool")
                    .to_owned(),
                status,
                detail: None,
            });
        if let SessionItem::ToolCall {
            status: current,
            detail,
            name,
        } = &mut item
        {
            *current = status;
            if let Some(title) = title.filter(|title| *title != name) {
                *detail = Some(title.to_owned());
            }
        }
        let observation = if status == ItemStatus::InProgress {
            let _previous = self.tools.insert(item_id.to_owned(), item.clone());
            Observation::ItemStarted {
                item_id: item_id.to_owned(),
                item,
            }
        } else {
            Observation::Item {
                item_id: item_id.to_owned(),
                item,
            }
        };
        runtime.apply_observation(id, observation)
    }

    fn flush_text(
        &mut self,
        runtime: &SessionRuntime,
        id: SessionId,
        final_answer: bool,
    ) -> Result<(), CoreError> {
        if let Some(chunk) = self.text.take() {
            if final_answer
                && !chunk.thought
                && let Some(conn) = runtime.writable()?
                && let Some(turn_id) = store::require_session(&conn, id)?.current_turn_id
            {
                super::results::capture(
                    &conn,
                    id,
                    &turn_id,
                    super::results::unwrap_json_fence(&runtime.chat_text(id, &chunk.text)),
                )?;
            }
            let item = if chunk.thought {
                SessionItem::Reasoning {
                    summary: chunk.text,
                }
            } else {
                SessionItem::AgentMessage {
                    text: chunk.text,
                    final_answer,
                }
            };
            runtime.apply_observation(
                id,
                Observation::Item {
                    item_id: chunk.id,
                    item,
                },
            )?;
        }
        Ok(())
    }

    fn finish(
        &mut self,
        runtime: &SessionRuntime,
        id: SessionId,
        final_answer: bool,
    ) -> Result<(), CoreError> {
        self.flush_text(runtime, id, final_answer)?;
        for (item_id, mut item) in self.tools.drain() {
            if let SessionItem::ToolCall { status, .. } = &mut item {
                *status = ItemStatus::Failed;
            }
            runtime.apply_observation(id, Observation::Item { item_id, item })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use serde_json::json;

    use super::{CancelSignal, PendingRequests};

    #[test]
    fn pending_requests_deliver_only_matching_response_ids() {
        let pending = PendingRequests::default();
        let rx1 = pending.register(1).unwrap();
        let rx2 = pending.register(2).unwrap();

        // Unknown / stale IDs are not delivered to unrelated callers.
        assert!(!pending.deliver(99, Ok(json!({"stale": true}))));
        assert!(rx1.try_recv().is_err());
        assert!(rx2.try_recv().is_err());

        // Out-of-order delivery routes each response to its own caller.
        assert!(pending.deliver(2, Ok(json!({"answer": 2}))));
        assert!(rx1.try_recv().is_err());
        assert_eq!(rx2.try_recv().unwrap().unwrap(), json!({"answer": 2}));

        assert!(pending.deliver(1, Ok(json!({"answer": 1}))));
        assert_eq!(rx1.try_recv().unwrap().unwrap(), json!({"answer": 1}));

        // Duplicate delivery for an already-completed ID is ignored.
        assert!(!pending.deliver(1, Ok(json!({"duplicate": true}))));
    }

    #[test]
    fn pending_requests_fail_waiting_and_future_callers_on_close() {
        let pending = PendingRequests::default();
        let rx = pending.register(7).unwrap();
        pending.close("eof");
        assert_eq!(rx.try_recv().unwrap().unwrap_err(), "eof");
        assert_eq!(pending.register(8).unwrap_err(), "eof");
    }

    #[test]
    fn cancel_signal_wakes_immediately_when_finished_without_stopping() {
        let signal = Arc::new(CancelSignal::default());
        let stopped = Arc::new(AtomicBool::new(false));
        let started = Instant::now();

        let watchdog_signal = Arc::clone(&signal);
        let watchdog_stopped = Arc::clone(&stopped);
        let handle = std::thread::spawn(move || {
            if watchdog_signal.wait_for_timeout(Duration::from_secs(5)) {
                watchdog_stopped.store(true, Ordering::SeqCst);
            }
        });

        signal.finish();
        handle.join().unwrap();

        assert!(
            !stopped.load(Ordering::SeqCst),
            "watchdog must not stop after cancel finishes"
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "watchdog should wake immediately instead of sleeping 5s"
        );
    }

    #[test]
    fn cancel_signal_times_out_when_cancel_never_finishes() {
        let signal = CancelSignal::default();
        assert!(signal.wait_for_timeout(Duration::from_millis(20)));
    }

    #[test]
    fn antigravity_errors_map_to_tool_api_error_kind() {
        use super::AntigravityError;
        use crate::error::{ApiError, ApiErrorKind, CoreError};

        for error in [
            AntigravityError::Closed("eof".to_owned()),
            AntigravityError::Io("broken pipe".to_owned()),
            AntigravityError::Rpc("Antigravity session/new: failed".to_owned()),
            AntigravityError::Timeout {
                method: "initialize".to_owned(),
                detail: "timed out".to_owned(),
            },
            AntigravityError::Protocol("Antigravity did not negotiate ACP version 1.".to_owned()),
        ] {
            let api = ApiError::from(CoreError::from(error));
            assert_eq!(api.kind, ApiErrorKind::Tool);
        }
    }

    fn command_tool(line: &str) -> serde_json::Value {
        json!({
            "kind": "execute",
            "name": "run_command",
            "title": line,
            "rawInput": { "CommandLine": line },
        })
    }

    #[test]
    fn session_approval_key_matches_safe_command_prefixes_and_isolates_risky_ones() {
        use super::session_approval_key;

        // Simple single-purpose commands match by program name, including quoted args.
        assert_eq!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("ls src/"))
        );
        assert_eq!(
            session_approval_key(&command_tool("rg -n \"foo bar\" crates/")),
            session_approval_key(&command_tool("rg -n 'baz' apps/"))
        );
        assert_ne!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("cat README.md"))
        );

        // Multi-subcommand CLIs match on (program, subcommand), not across subcommands.
        assert_eq!(
            session_approval_key(&command_tool("git status")),
            session_approval_key(&command_tool("git status -s"))
        );
        assert_ne!(
            session_approval_key(&command_tool("git status")),
            session_approval_key(&command_tool("git push --force"))
        );
        assert_eq!(
            session_approval_key(&command_tool("cargo test -p mergetray-core")),
            session_approval_key(&command_tool("cargo test --lib"))
        );
        assert_ne!(
            session_approval_key(&command_tool("cargo test")),
            session_approval_key(&command_tool("cargo publish"))
        );
        assert_eq!(
            session_approval_key(&command_tool("gh pr view 123")),
            session_approval_key(&command_tool("gh pr view 456"))
        );
        assert_ne!(
            session_approval_key(&command_tool("gh pr view 123")),
            session_approval_key(&command_tool("gh pr merge 123"))
        );

        // Shell chaining, redirection, substitution, and wrappers only match the exact command.
        assert_ne!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("ls && rm -rf /"))
        );
        assert_ne!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("ls; rm -rf /"))
        );
        assert_ne!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("ls | sh"))
        );
        assert_ne!(
            session_approval_key(&command_tool("ls -la")),
            session_approval_key(&command_tool("ls \"$(rm -rf /)\""))
        );
        assert_eq!(
            session_approval_key(&command_tool("ls && pwd")),
            session_approval_key(&command_tool("ls && pwd"))
        );

        // Denylisted wrappers and destructive commands only match exact text (including by path).
        assert_ne!(
            session_approval_key(&command_tool("rm foo.txt")),
            session_approval_key(&command_tool("rm -rf /"))
        );
        assert_ne!(
            session_approval_key(&command_tool("/bin/sh -c 'echo hi'")),
            session_approval_key(&command_tool("/bin/sh -c 'rm -rf /'"))
        );
        assert_ne!(
            session_approval_key(&command_tool("python3 -c 'print(1)'")),
            session_approval_key(&command_tool("python3 -c 'import os'"))
        );
        assert_eq!(
            session_approval_key(&command_tool("rm foo.txt")),
            session_approval_key(&command_tool("rm foo.txt"))
        );
        assert_eq!(session_approval_key(&command_tool("   ")), None);
    }

    #[test]
    fn session_approval_key_isolates_gh_flags_and_api() {
        use super::session_approval_key;

        // `gh` commands with flags before the action and `gh api` must not collapse to `prefix2`.
        assert_ne!(
            session_approval_key(&command_tool("gh pr -R owner/repo view 123")),
            session_approval_key(&command_tool("gh pr -R owner/repo merge 123"))
        );
        assert_ne!(
            session_approval_key(&command_tool("gh pr --help")),
            session_approval_key(&command_tool("gh pr -R owner/repo merge 123"))
        );
        assert_ne!(
            session_approval_key(&command_tool("gh api -X GET /repos/owner/repo")),
            session_approval_key(&command_tool("gh api -X DELETE /repos/owner/repo"))
        );
        assert_ne!(
            session_approval_key(&command_tool("gh api /repos/owner/repo")),
            session_approval_key(&command_tool("gh api /repos/owner/repo -X DELETE"))
        );
        assert_eq!(
            session_approval_key(&command_tool("gh status")),
            session_approval_key(&command_tool("gh status"))
        );
    }

    #[test]
    fn session_approval_key_isolates_wrapper_and_runner_commands() {
        use super::session_approval_key;

        // Script-runner subcommands match on (program, run, script) and isolate different scripts.
        assert_eq!(
            session_approval_key(&command_tool("pnpm run test")),
            session_approval_key(&command_tool("pnpm run test -- --watch"))
        );
        for (a, b) in [
            ("pnpm run test", "pnpm run deploy"),
            ("npm run test", "npm run deploy"),
            ("yarn run test", "yarn run deploy"),
            ("bun run test", "bun run deploy"),
            ("mise run test", "mise run deploy"),
            ("pnpm run --silent test", "pnpm run --silent deploy"),
            ("uv run pytest", "uv run rm -rf /"),
            ("poetry run pytest", "poetry run rm -rf /"),
            ("pnpm exec vitest", "pnpm exec rm -rf /"),
            ("mise exec -- ls", "mise exec -- rm -rf /"),
            ("docker exec c1 ls", "docker exec c1 rm -rf /"),
            ("docker run alpine ls", "docker run alpine rm -rf /"),
            ("kubectl exec pod -- ls", "kubectl exec pod -- rm -rf /"),
            ("kubectl run tmp -- ls", "kubectl run tmp -- rm -rf /"),
            ("command ls", "command rm -rf /"),
            ("time ls", "time rm -rf /"),
            ("nice cargo test", "nice rm -rf /"),
            ("caffeinate cargo test", "caffeinate rm -rf /"),
            ("npx vitest", "npx rimraf dist"),
            ("pnpx vitest", "pnpx rimraf dist"),
            ("bunx vitest", "bunx rimraf dist"),
            ("make test", "make deploy"),
            ("just test", "just deploy"),
            ("tee a.txt", "tee /etc/hosts"),
        ] {
            assert_ne!(
                session_approval_key(&command_tool(a)),
                session_approval_key(&command_tool(b)),
                "expected distinct approval keys for `{a}` vs `{b}`"
            );
        }
    }

    #[test]
    fn session_approval_key_matches_non_command_tools_by_name() {
        use super::session_approval_key;

        let mcp_read_1 = json!({
            "kind": "other",
            "name": "mcp_mergetray_read_context",
            "title": "Read context",
            "rawInput": {"a": 1}
        });
        let mcp_read_2 = json!({
            "kind": "other",
            "name": "mcp_mergetray_read_context",
            "title": "Read context again",
            "rawInput": {"a": 2}
        });
        let mcp_edit = json!({
            "kind": "other",
            "name": "mcp_mergetray_edit_context",
            "title": "Edit context",
            "rawInput": {}
        });
        assert_eq!(
            session_approval_key(&mcp_read_1),
            session_approval_key(&mcp_read_2)
        );
        assert_ne!(
            session_approval_key(&mcp_read_1),
            session_approval_key(&mcp_edit)
        );
        assert_eq!(session_approval_key(&json!({"kind": "other"})), None);
    }
}
