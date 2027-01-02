//! Session-scoped MCP tools over a local socket. The bridge has no database access.
//!
//! The same socket takes `mergetray open` and `mergetray hook` requests
//! (`crate::links`), which need no session: they open a view or deliver
//! through a trigger's link source, which checks its token.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor, SourceInput};
use crate::db;
use crate::error::CoreError;
use crate::ids::{RepositoryId, SessionId, StreamId};
use crate::sessions::{ExecutionPolicy, SessionProvider, store};

mod catalog;
mod configuration;
mod context;
mod events;
pub(crate) mod history;
mod navigation;
mod orchestration;
mod reviews;
mod streams;
mod workflow_runs;

pub(crate) use catalog::SessionToolScope;
pub(crate) use events::{TargetState, latest_sequence, watch_targets, watched_events};

/// A tool call's limit. Only the user's own processes reach this socket.
const MAX_TOOL_REQUEST: usize = 64 * 1024;
/// Room for a `mergetray hook` delivery's largest body, escaped as JSON
/// (at most six bytes per byte), and the rest of the request.
const MAX_REQUEST: usize = crate::triggers::MAX_BODY_BYTES * 6 + MAX_TOOL_REQUEST;
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_CONCURRENT_CONNECTIONS: usize = 32;
const MAX_CONCURRENT_EVENT_WAITS: usize = 16;
const MAX_WAITS_PER_SESSION: usize = 2;
const BUSY_REPLY: &[u8] = br#"{"error":"MergeTray is busy handling other requests. Try again."}"#;
const SOCKET_ENV: &str = "MERGETRAY_CONTROL_SOCKET";
const TOKEN_FILE_ENV: &str = "MERGETRAY_CONTROL_TOKEN_FILE";
const MAX_CHILDREN_PER_TURN: u32 = 25;
/// How long `restart_preview` waits for servers to start, from when it's
/// called: well inside the minute the stdio bridge ([`TIMEOUT`]) and agents'
/// own clients give a tool call, so a slow start returns `pending` rather
/// than failing the call, which an agent would retry with another restart.
const RESTART_WAIT: Duration = Duration::from_secs(45);
/// A server starting for less than this is a restart still under way: calling
/// `restart_preview` again waits for it rather than restarting it again. Past
/// it, one that never printed an address restarts.
const RESTART_UNDER_WAY_MILLIS: i64 = 10 * 60 * 1000;

/// Whether a server started at one of `starting_since` and still starting is
/// a restart under way at `now`.
fn restart_under_way(
    starting_since: &[crate::time::Timestamp],
    now: crate::time::Timestamp,
) -> bool {
    starting_since
        .iter()
        .any(|since| since.plus_millis(RESTART_UNDER_WAY_MILLIS) > now)
}
/// A tool result with this key holds an image (`data`, base64, and
/// `mimeType`), which the bridge sends as MCP image content beside the rest.
const IMAGE_KEY: &str = "mcpImage";

/// The kind of a stream an agent creates. Delivery unless it asks, so
/// `start_session` can build it later; an Issue can't start building.
fn agent_stream_kind(
    kind: Option<crate::domain::StreamKind>,
    start_work: bool,
) -> Result<crate::domain::StreamKind, CoreError> {
    use crate::domain::StreamKind;
    let kind = kind.unwrap_or(StreamKind::Delivery);
    if start_work && kind == StreamKind::Issue {
        return Err(CoreError::invalid(
            "startWork builds, and an Issue stream only plans. Omit startWork, or use kind delivery.",
        ));
    }
    Ok(kind)
}

struct ControlCaller {
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateChildRequest {
    title: String,
    intent: String,
    repository_id: Option<RepositoryId>,
    #[serde(default)]
    start_work: bool,
    kind: Option<crate::domain::StreamKind>,
    provider: Option<SessionProvider>,
    model: Option<String>,
    effort: Option<String>,
    approval_level: Option<crate::sessions::ApprovalLevel>,
    parent_stream_id: Option<StreamId>,
}

/// A server a preview setup session found.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetupServer {
    name: String,
    command: String,
    #[serde(default)]
    teardown_command: Option<String>,
}

impl SetupServer {
    fn spec(self) -> crate::previews::ServerSpec {
        crate::previews::ServerSpec {
            id: None,
            name: self.name,
            command: self.command,
            teardown_command: self.teardown_command.unwrap_or_default(),
            url: String::new(),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SessionRequest {
    ResolveStream {},
    StartBuilding {},
    SavePreviewCommand {
        command: Option<String>,
        servers: Option<Vec<SetupServer>>,
        unavailable_reason: Option<String>,
        teardown_command: Option<String>,
    },
    RenameStream {
        stream_id: Option<StreamId>,
        title: String,
    },
    AttachIssue {
        stream_id: Option<StreamId>,
        reference: String,
    },
    CreateChildStream(CreateChildRequest),
    ListChildStreams {
        parent_stream_id: Option<StreamId>,
    },
    SaveWorkflowMemory {
        did: String,
        takeaway: String,
        learned: String,
        next_step: Option<String>,
    },
    RestartPreview {
        #[serde(default)]
        server_id: Option<crate::ids::ServerId>,
    },
}

/// The session tools that look at and drive the stream's simulator.
#[derive(serde::Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SimulatorRequest {
    SimulatorScreenshot {
        #[serde(default)]
        server_id: Option<crate::ids::ServerId>,
    },
    SimulatorInput {
        input: crate::simulator::SimulatorInput,
        #[serde(default)]
        server_id: Option<crate::ids::ServerId>,
    },
}

pub(crate) struct ControlToken {
    session_id: SessionId,
    provider: SessionProvider,
    generation: u64,
    scope: SessionToolScope,
    _file: tempfile::TempPath,
}

/// A tool's result as MCP content: its image, when it has one, then the rest as text.
fn tool_content(result: &Value) -> Value {
    let mut rest = result.clone();
    let image = rest
        .as_object_mut()
        .and_then(|object| object.remove(IMAGE_KEY))
        .filter(|image| image.get("data").is_some_and(Value::is_string));
    match image {
        Some(image) => json!({"content":[
            {"type":"image","data":image.get("data"),"mimeType":image.get("mimeType").cloned().unwrap_or_else(|| json!("image/png"))},
            {"type":"text","text":rest.to_string()},
        ]}),
        None => json!({"content":[{"type":"text","text":result.to_string()}]}),
    }
}

pub(crate) fn is_session_tool(name: &str, scope: SessionToolScope) -> bool {
    catalog::get().is_ok_and(|catalog| catalog.contains(scope, name))
}

impl crate::sessions::runtime::SessionRuntime {
    pub(crate) fn revoke_control_process(&self, provider: SessionProvider, generation: u64) {
        if let Ok(mut tokens) = self.control_tokens.lock() {
            tokens.retain(|_, owner| owner.provider != provider || owner.generation != generation);
        }
    }
}

fn session_tool_scope_on(
    conn: &rusqlite::Connection,
    session: &crate::sessions::Session,
    preview_setup: bool,
) -> Result<SessionToolScope, CoreError> {
    let active_review = matches!(
        session.task,
        Some(crate::prompts::AgentTask::LocalReview { .. })
    );
    let ordinary = session.execution_policy.is_ordinary();
    let workflow_memory =
        ordinary && crate::workflows::memory::session_supports_memory(conn, session.id)?;
    let permissions = crate::policy::agent_mcp_permissions_on(conn, session.stream_id)?;
    Ok(SessionToolScope {
        ordinary,
        preview_setup,
        active_review,
        workflow_memory,
        cross_stream_reads: ordinary && permissions.cross_stream_reads,
        cross_stream_orchestration: ordinary && permissions.cross_stream_orchestration,
        workflow_runs: ordinary && permissions.workflow_runs,
        workflow_configuration: ordinary && permissions.workflow_configuration,
        window_navigation: ordinary && permissions.window_navigation,
    })
}

impl Core {
    pub(crate) fn session_tool_scope(
        &self,
        session: &crate::sessions::Session,
    ) -> Result<SessionToolScope, CoreError> {
        let preview_setup = self.is_preview_setup(session.id)?;
        let conn = self.lock()?;
        session_tool_scope_on(&conn, session, preview_setup)
    }

    fn live_session_scope(
        &self,
        session_id: SessionId,
    ) -> Result<Option<SessionToolScope>, CoreError> {
        let preview_setup = self.is_preview_setup(session_id)?;
        let conn = self.lock()?;
        let Some(session) = store::load_session(&conn, session_id)? else {
            return Ok(None);
        };
        Ok(Some(session_tool_scope_on(&conn, &session, preview_setup)?))
    }

    pub(crate) fn control_server(
        &self,
        session_id: SessionId,
        policy: &ExecutionPolicy,
        provider: SessionProvider,
        generation: u64,
        scope: SessionToolScope,
    ) -> Result<Option<Value>, CoreError> {
        let mut tokens = self
            .sessions
            .control_tokens
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        tokens.retain(|_, owner| owner.session_id != session_id);
        let Some(signals) = self
            .deps
            .signals
            .as_ref()
            .filter(|_| !matches!(policy, ExecutionPolicy::Observation { .. }))
        else {
            return Ok(None);
        };
        let token = uuid::Uuid::new_v4().simple().to_string();
        let file = crate::signals::private_file_in(&signals.token_dir(), token.as_bytes())?;
        let server = signals.mcp_server(&file);
        let _previous = tokens.insert(
            token,
            ControlToken {
                session_id,
                provider,
                generation,
                scope,
                _file: file,
            },
        );
        Ok(Some(server))
    }

    pub(crate) fn revoke_control_session(&self, session_id: SessionId) {
        if let Ok(mut tokens) = self.sessions.control_tokens.lock() {
            tokens.retain(|_, owner| owner.session_id != session_id);
        }
        if let Ok(mut created) = self.sessions.control_created.lock() {
            created.retain(|(id, _), _| *id != session_id);
        }
    }

    fn control_session(
        &self,
        token: &str,
    ) -> Result<(SessionId, StreamId, SessionToolScope), CoreError> {
        let session_id = self
            .sessions
            .control_tokens
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(token)
            .map(|owner| owner.session_id)
            .ok_or_else(|| CoreError::invalid("This session's MergeTray access has expired."))?;
        let preview_setup = self.is_preview_setup(session_id)?;
        let conn = self.lock()?;
        let session = store::require_session(&conn, session_id)?;
        if session.ended_at.is_some() {
            return Err(CoreError::invalid("This session has ended."));
        }
        let scope = session_tool_scope_on(&conn, &session, preview_setup)?;
        Ok((session_id, session.stream_id, scope))
    }

    fn resolve_caller(&self, token: &str) -> Result<ControlCaller, CoreError> {
        let (session_id, root_id, scope) = self.control_session(token)?;
        Ok(ControlCaller {
            session_id,
            root_id,
            scope,
        })
    }

    /// The token's tool scope. Codex lists tools while the thread starts or
    /// resumes, before the session row exists or is active, so listing falls
    /// back to the launch-time scope until the session is recorded.
    fn token_scope(&self, token: &str) -> Result<SessionToolScope, CoreError> {
        let session = self
            .sessions
            .control_tokens
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(token)
            .map(|owner| (owner.session_id, owner.scope));
        if let Some((session_id, initial_scope)) = session {
            let scope = self
                .live_session_scope(session_id)?
                .unwrap_or(initial_scope);
            return Ok(scope);
        }
        Err(CoreError::invalid(
            "This session's MergeTray access has expired.",
        ))
    }

    fn control_list_tools(&self, token: &str) -> Result<Value, CoreError> {
        let scope = self.token_scope(token)?;
        let tools: Vec<_> = catalog::get()?.list(scope).collect();
        Ok(json!(tools))
    }

    fn control_call(
        &self,
        caller: &ControlCaller,
        name: &str,
        args: &Value,
        stopping: &AtomicBool,
    ) -> Result<Value, CoreError> {
        let ControlCaller {
            session_id,
            root_id,
            scope,
        } = *caller;
        let group = catalog::get()?.validate(scope, name, args)?;
        match group {
            catalog::Group::Session => self.session_tool(session_id, root_id, scope, name, args),
            catalog::Group::Orchestration => {
                orchestration::call(self, session_id, root_id, name, args)
            }
            catalog::Group::Streams => streams::call(self, session_id, root_id, scope, name, args),
            catalog::Group::Reviews => reviews::call(self, session_id, root_id, scope, name, args),
            catalog::Group::History => history::call(self, session_id, root_id, scope, name, args),
            catalog::Group::Events => {
                events::call(self, session_id, root_id, scope, name, args, stopping)
            }
            catalog::Group::WorkflowRuns => {
                workflow_runs::call(self, session_id, root_id, scope, name, args)
            }
            catalog::Group::Context => context::call(self, session_id, root_id, scope, name, args),
            catalog::Group::Navigation => navigation::call(self, name, args),
            catalog::Group::Configuration => configuration::call(
                self,
                Actor::Agent { session_id },
                root_id,
                scope,
                name,
                args,
            ),
        }
    }

    fn session_tool(
        &self,
        session_id: SessionId,
        root_id: StreamId,
        scope: SessionToolScope,
        name: &str,
        args: &Value,
    ) -> Result<Value, CoreError> {
        if name.starts_with("simulator_") {
            return self.simulator_tool(session_id, root_id, name, args);
        }
        let request: SessionRequest = parse_request(name, args)?;
        match request {
            SessionRequest::ResolveStream {} => {
                let _outcome = self.dispatch(
                    Actor::Agent { session_id },
                    Action::SetAttention {
                        stream_id: root_id,
                        change: crate::actions::AttentionChange::Done,
                    },
                )?;
                Ok(json!({ "resolved": true, "streamId": root_id }))
            }
            SessionRequest::StartBuilding {} => self.start_building_tool(session_id, root_id),
            SessionRequest::SavePreviewCommand {
                command,
                servers,
                unavailable_reason,
                teardown_command,
            } => self.save_preview_command_tool(
                session_id,
                root_id,
                command,
                servers.map(|servers| servers.into_iter().map(SetupServer::spec).collect()),
                unavailable_reason,
                teardown_command,
            ),
            SessionRequest::RenameStream { stream_id, title } => {
                let target_id = stream_id.unwrap_or(root_id);
                let outcome = self.dispatch(
                    Actor::Agent { session_id },
                    Action::EditStream {
                        stream_id: target_id,
                        title: Some(title),
                        intent: None,
                    },
                )?;
                let ActionOutcome::StreamEdited { stream } = outcome else {
                    return Err(CoreError::invalid("Unexpected edit stream result."));
                };
                Ok(json!({ "id": stream.id, "title": stream.title }))
            }
            SessionRequest::AttachIssue {
                stream_id,
                reference,
            } => {
                let target_id = stream_id.unwrap_or(root_id);
                let stream = crate::policy::require_orchestration_stream(
                    &*self.lock()?,
                    root_id,
                    target_id,
                    scope.cross_stream_orchestration,
                    "The target stream must be in this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to act on other streams.",
                )?;
                let issue = self.parse_source_reference(&reference, stream.repository_id)?;
                let outcome = self.dispatch(
                    Actor::Agent { session_id },
                    Action::LinkSource {
                        stream_id: target_id,
                        source: SourceInput::GithubIssue { issue },
                    },
                )?;
                let ActionOutcome::SourceLinked { link, .. } = outcome else {
                    return Err(CoreError::invalid("Unexpected link source result."));
                };
                Ok(json!({ "linkId": link.id, "reference": link.source.reference() }))
            }
            SessionRequest::CreateChildStream(request) => {
                self.create_child_stream(session_id, root_id, request)
            }
            SessionRequest::ListChildStreams { parent_stream_id } => {
                self.list_child_streams_tool(root_id, scope, parent_stream_id)
            }
            SessionRequest::RestartPreview { server_id } => {
                self.restart_preview_tool(session_id, root_id, server_id)
            }
            SessionRequest::SaveWorkflowMemory {
                did,
                takeaway,
                learned,
                next_step,
            } => {
                let _outcome = self.dispatch(
                    Actor::Agent { session_id },
                    Action::SaveWorkflowMemory {
                        session_id,
                        did,
                        takeaway,
                        learned,
                        next_step,
                    },
                )?;
                Ok(json!({ "saved": true }))
            }
        }
    }

    /// `restart_preview`: restarts the stream's servers, then waits until each
    /// prints its address and says where they are. It returns within
    /// [`RESTART_WAIT`] so the call ends before its transport's timeout, with
    /// `pending` while a server still starts; calling again then waits for
    /// that restart instead of restarting it again.
    fn restart_preview_tool(
        &self,
        session_id: SessionId,
        root_id: StreamId,
        server_id: Option<crate::ids::ServerId>,
    ) -> Result<Value, CoreError> {
        use crate::previews::{PreviewTarget, ServerState};
        let called = std::time::Instant::now();
        let targeted = || -> Result<Vec<crate::previews::ServerPreview>, CoreError> {
            Ok(self
                .stream_previews(root_id)?
                .servers
                .into_iter()
                .filter(|preview| server_id.is_none_or(|id| preview.server.id == id))
                .filter(|preview| !matches!(preview.state, ServerState::Stopped { .. }))
                .collect())
        };
        let mut starting_since = Vec::new();
        for preview in targeted()? {
            if let ServerState::Starting { terminal_id } = preview.state
                && let Some(terminal) = db::load_terminal(&*self.lock()?, terminal_id)?
            {
                starting_since.push(terminal.started_at);
            }
        }
        let restarted = !restart_under_way(&starting_since, self.now());
        if restarted {
            let _outcome = self.dispatch(
                Actor::Agent { session_id },
                Action::RestartPreview {
                    stream_id: root_id,
                    server_id,
                },
            )?;
        }
        loop {
            let servers = targeted()?;
            let starting = servers
                .iter()
                .any(|preview| matches!(preview.state, ServerState::Starting { .. }));
            if !starting || called.elapsed() >= RESTART_WAIT {
                let said: Vec<Value> = servers
                    .into_iter()
                    .map(|preview| {
                        let (state, url, simulator) = match preview.state {
                            ServerState::Running { target: PreviewTarget::Url { url }, .. } => ("running", Some(url), None),
                            ServerState::Running { target: PreviewTarget::Simulator { udid }, .. } => ("running", None, Some(udid)),
                            ServerState::Starting { .. } => ("starting", None, None),
                            ServerState::CleanupRequired { .. } => ("cleanup_required", None, None),
                            ServerState::Stopped { .. } => ("stopped", None, None),
                        };
                        json!({ "serverId": preview.server.id, "name": preview.server.name, "state": state, "url": url, "simulator": simulator })
                    })
                    .collect();
                return Ok(json!({ "servers": said, "restarted": restarted, "pending": starting }));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// `simulator_screenshot` and `simulator_input`, on the session's own stream.
    fn simulator_tool(
        &self,
        session_id: SessionId,
        root_id: StreamId,
        name: &str,
        args: &Value,
    ) -> Result<Value, CoreError> {
        match parse_request(name, args)? {
            SimulatorRequest::SimulatorScreenshot { server_id } => {
                let server_id = self.simulator_server(root_id, server_id)?;
                let device = self.simulator_device(root_id, server_id)?;
                let jpeg = self.simulator_screenshot(root_id, server_id)?;
                Ok(json!({
                    IMAGE_KEY: {
                        "data": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &jpeg),
                        "mimeType": "image/jpeg",
                    },
                    "serverId": server_id,
                    "device": device.name,
                    "screen": device.screen,
                    "inputAvailable": device.input_available,
                }))
            }
            SimulatorRequest::SimulatorInput { input, server_id } => {
                let server_id = self.simulator_server(root_id, server_id)?;
                let _outcome = self.dispatch(
                    Actor::Agent { session_id },
                    Action::SimulatorInput {
                        stream_id: root_id,
                        server_id,
                        input,
                    },
                )?;
                Ok(json!({ "sent": true, "serverId": server_id }))
            }
        }
    }

    /// The server given, or else the stream's first one running in a simulator.
    fn simulator_server(
        &self,
        stream_id: StreamId,
        server_id: Option<crate::ids::ServerId>,
    ) -> Result<crate::ids::ServerId, CoreError> {
        match server_id {
            Some(server_id) => Ok(server_id),
            None => Ok(self.stream_simulator(stream_id)?.0),
        }
    }

    fn start_building_tool(
        &self,
        session_id: SessionId,
        root_id: StreamId,
    ) -> Result<Value, CoreError> {
        let outcome = self.dispatch(
            Actor::Agent { session_id },
            Action::StartBuilding { stream_id: root_id },
        )?;
        let ActionOutcome::BuildingStarted { started, .. } = outcome else {
            return Err(CoreError::invalid("Unexpected start building result."));
        };
        Ok(if started {
            json!({ "started": true, "stage": "build" })
        } else {
            json!({
                "started": false,
                "detail": "Nothing changed: this stream isn't in Planning or already has a pull request. Carry on; there's no need to call this again.",
            })
        })
    }

    fn list_child_streams_tool(
        &self,
        root_id: StreamId,
        scope: SessionToolScope,
        parent_stream_id: Option<StreamId>,
    ) -> Result<Value, CoreError> {
        let parent_id = resolve_read_stream(self, root_id, scope, parent_stream_id)?;
        let streams: Vec<Value> = self
            .list_streams()?
            .into_iter()
            .filter(|summary| summary.stream.parent_id == Some(parent_id))
            .map(|summary| {
                json!({
                    "id": summary.stream.id,
                    "title": summary.stream.title,
                    "intent": summary.stream.intent,
                    "repositoryId": summary.stream.repository_id,
                    "attention": summary.effective_attention,
                    "readiness": summary.readiness,
                    "status": summary.status,
                })
            })
            .collect();
        Ok(json!({ "parentStreamId": parent_id, "children": streams }))
    }

    fn create_child_stream(
        &self,
        session_id: SessionId,
        root_id: StreamId,
        request: CreateChildRequest,
    ) -> Result<Value, CoreError> {
        let CreateChildRequest {
            title,
            intent,
            repository_id,
            start_work,
            kind,
            provider,
            model,
            effort,
            approval_level,
            parent_stream_id,
        } = request;
        let parent_id = parent_stream_id.unwrap_or(root_id);
        let kind = agent_stream_kind(kind, start_work)?;
        let provider = match provider {
            Some(provider) => provider,
            None => store::require_session(&*self.lock()?, session_id)?.provider,
        };
        if start_work {
            crate::sessions::approval_level::validate(
                approval_level,
                provider,
                &ExecutionPolicy::Ordinary,
            )?;
        }
        let parent = db::require_stream(&*self.lock()?, parent_id)?;
        let action = Action::CreateStream {
            title,
            intent,
            repository_id: repository_id.or(parent.repository_id),
            parent_id: Some(parent_id),
            source: None,
            local_checkout: false,
            kind: Some(kind),
        };
        let outcome = self.dispatch(Actor::Agent { session_id }, action)?;
        let ActionOutcome::StreamCreated { stream } = outcome else {
            return Err(CoreError::invalid("Unexpected create stream result."));
        };
        let (started_session_id, start_error) = if start_work {
            match self.dispatch(
                Actor::Agent { session_id },
                Action::StartStreamWork {
                    approval_level,
                    stream_id: stream.id,
                    provider,
                    model,
                    effort,
                    rows: 30,
                    cols: 100,
                },
            ) {
                Ok(ActionOutcome::SessionStarted { session, .. }) => (Some(session.id), None),
                Ok(_) => return Err(CoreError::invalid("Unexpected start session result.")),
                Err(error) => (None, Some(error.to_string())),
            }
        } else {
            (None, None)
        };
        Ok(json!({
            "id": stream.id,
            "title": stream.title,
            "kind": stream.kind,
            "parentStreamId": parent_id,
            "repositoryId": stream.repository_id,
            "sessionId": started_session_id,
            "startError": start_error,
        }))
    }

    pub(crate) fn count_child_creation(&self, session_id: SessionId) -> Result<(), CoreError> {
        let turn_id = store::require_session(&*self.lock()?, session_id)?.current_turn_id;
        let mut created = self
            .sessions
            .control_created
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        created.retain(|(id, turn), _| *id != session_id || *turn == turn_id);
        let count = created.entry((session_id, turn_id)).or_default();
        if *count >= MAX_CHILDREN_PER_TURN {
            return Err(CoreError::invalid(
                "This turn has created 25 streams. Continue in a new turn.",
            ));
        }
        *count += 1;
        Ok(())
    }
}

#[derive(Clone, Default)]
struct SessionWaitTracker {
    active: Arc<Mutex<HashMap<SessionId, usize>>>,
}

impl SessionWaitTracker {
    fn try_acquire(&self, session_id: SessionId) -> Option<SessionWaitGuard> {
        let mut active = self.active.lock().ok()?;
        let count = active.entry(session_id).or_default();
        if *count >= MAX_WAITS_PER_SESSION {
            return None;
        }
        *count += 1;
        Some(SessionWaitGuard {
            active: Arc::clone(&self.active),
            session_id,
        })
    }
}

struct SessionWaitGuard {
    active: Arc<Mutex<HashMap<SessionId, usize>>>,
    session_id: SessionId,
}

impl Drop for SessionWaitGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.lock()
            && let Some(count) = active.get_mut(&self.session_id)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                let _removed = active.remove(&self.session_id);
            }
        }
    }
}

#[derive(Debug)]
pub struct ControlServer {
    core: Arc<Core>,
    guard: crate::local_socket::SocketGuard,
    stopping: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ControlServer {
    pub fn start(core: Arc<Core>, socket: PathBuf) -> std::io::Result<Self> {
        let listener = crate::local_socket::BoundUnixListener::bind(socket)?;
        let guard = listener.socket_guard();
        let stopping = Arc::new(AtomicBool::new(false));
        let limiter = crate::local_socket::ConnectionLimiter::new(MAX_CONCURRENT_CONNECTIONS);
        let wait_limiter = crate::local_socket::ConnectionLimiter::new(MAX_CONCURRENT_EVENT_WAITS);
        let session_waits = SessionWaitTracker::default();
        let mut server = Self {
            core: Arc::clone(&core),
            guard,
            stopping: Arc::clone(&stopping),
            thread: None,
        };
        server.thread = Some(
            std::thread::Builder::new()
                .name("agent-control".to_owned())
                .spawn(move || {
                    let mut workers: Vec<(UnixStream, std::thread::JoinHandle<()>)> = Vec::new();
                    for connection in listener.incoming() {
                        if stopping.load(Ordering::SeqCst) {
                            break;
                        }
                        if let Ok(stream) = connection {
                            if let Err(error) = crate::local_socket::verify_same_user(&stream) {
                                tracing::warn!(%error, "rejected unauthorized control socket peer");
                                continue;
                            }
                            workers.retain(|(_, worker)| !worker.is_finished());
                            let Some(permit) = limiter.try_acquire() else {
                                tracing::warn!(
                                    limit = MAX_CONCURRENT_CONNECTIONS,
                                    "rejected control socket connection: too many concurrent requests"
                                );
                                crate::local_socket::reject_busy(stream, BUSY_REPLY);
                                continue;
                            };
                            let core = Arc::clone(&core);
                            let wait_limiter = wait_limiter.clone();
                            let session_waits = session_waits.clone();
                            let worker_stopping = Arc::clone(&stopping);
                            let spawned = stream.try_clone().and_then(|connection| {
                                std::thread::Builder::new()
                                    .name("agent-request".to_owned())
                                    .spawn(move || {
                                        serve(
                                            stream,
                                            &core,
                                            Some(permit),
                                            &wait_limiter,
                                            &session_waits,
                                            &worker_stopping,
                                        );
                                    })
                                    .map(|worker| (connection, worker))
                            });
                            match spawned {
                                Ok(worker) => workers.push(worker),
                                Err(error) => {
                                    tracing::error!(%error, "could not start agent request");
                                }
                            }
                        }
                    }
                    for (connection, worker) in workers {
                        let _closed = connection.shutdown(std::net::Shutdown::Both);
                        let _joined = worker.join();
                    }
                })?,
        );
        Ok(server)
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.core.notify_events();
        let _woken = UnixStream::connect(self.guard.path());
        if let Some(thread) = self.thread.take() {
            let _joined = thread.join();
        }
        self.guard.remove_if_owned();
    }
}

fn serve(
    mut stream: UnixStream,
    core: &Core,
    mut permit: Option<crate::local_socket::ConnectionPermit>,
    wait_limiter: &crate::local_socket::ConnectionLimiter,
    session_waits: &SessionWaitTracker,
    stopping: &AtomicBool,
) {
    let _timeout = stream.set_read_timeout(Some(TIMEOUT));
    let _timeout = stream.set_write_timeout(Some(TIMEOUT));
    let mut body = Vec::new();
    let limit = u64::try_from(MAX_REQUEST).unwrap_or(u64::MAX) + 1;
    let mut wait_guards = None;
    let response = Read::by_ref(&mut stream)
        .take(limit)
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())
        .and_then(|_| {
            if body.len() > MAX_REQUEST {
                return Err(too_large(MAX_REQUEST));
            }
            serde_json::from_slice::<Value>(&body).map_err(|error| error.to_string())
        })
        .and_then(|request| {
            if let Some(link) = request.get("link") {
                return crate::links::serve(core, link);
            }
            if body.len() > MAX_TOOL_REQUEST {
                return Err(too_large(MAX_TOOL_REQUEST));
            }
            let token = request
                .get("token")
                .and_then(Value::as_str)
                .ok_or("Missing token")?;
            if request.get("method").and_then(Value::as_str) == Some("tools/list") {
                return core
                    .control_list_tools(token)
                    .map_err(|error| error.to_string());
            }
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .ok_or("Missing tool name")?;
            // Null and omitted arguments both mean a call with no arguments.
            let arguments = match request.get("arguments") {
                None | Some(Value::Null) => &json!({}),
                Some(arguments) => arguments,
            };
            let caller = core
                .resolve_caller(token)
                .map_err(|error| error.to_string())?;
            if name == "wait_for_events" {
                let _group = catalog::get()
                    .and_then(|catalog| catalog.validate(caller.scope, name, arguments))
                    .map_err(|error| error.to_string())?;
                let wait_args =
                    events::parse_wait_args(arguments).map_err(|error| error.to_string())?;
                let session_guard =
                    session_waits
                        .try_acquire(caller.session_id)
                        .ok_or_else(|| {
                            "This session already has too many active event waits.".to_owned()
                        })?;
                let wait_permit = wait_limiter.try_acquire().ok_or_else(|| {
                    "Too many concurrent event waits are active. Try again shortly.".to_owned()
                })?;
                wait_guards = Some((session_guard, wait_permit));
                // Release the general control socket slot before blocking so long-poll
                // waits cannot starve fast MCP calls, hooks, or links.
                drop(permit.take());
                return events::wait_for_events(
                    core,
                    caller.session_id,
                    caller.root_id,
                    caller.scope,
                    wait_args,
                    stopping,
                )
                .map_err(|error| error.to_string());
            }
            core.control_call(&caller, name, arguments, stopping)
                .map_err(|error| error.to_string())
        });
    let reply = match response {
        Ok(value) => json!({ "result": value }),
        Err(error) => json!({ "error": error }),
    };
    let _written = stream.write_all(reply.to_string().as_bytes());
    // Close the response even while the listener retains its cancellation handle.
    let _closed = stream.shutdown(std::net::Shutdown::Write);
    drop(wait_guards);
    drop(permit);
}

fn too_large(limit: usize) -> String {
    format!("The request is larger than {} KB.", limit / 1024)
}

/// The stdio MCP bridge launched by Codex or Claude Code.
pub fn forward_mcp_from_env() -> std::io::Result<()> {
    let socket = std::env::var_os(SOCKET_ENV)
        .ok_or_else(|| std::io::Error::other("Missing control socket"))?;
    let token_file = std::env::var_os(TOKEN_FILE_ENV)
        .ok_or_else(|| std::io::Error::other("Missing control token file"))?;
    let mut token = String::new();
    let _read = crate::fs_security::open_nofollow_read(Path::new(&token_file))?
        .read_to_string(&mut token)?;
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id") else {
            continue;
        };
        let result = match request.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"mergetray","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            Some("tools/list") => {
                let message = json!({"token": token, "method": "tools/list"});
                match crate::links::call(Path::new(&socket), &message, TIMEOUT) {
                    Ok(value) => {
                        if let Some(tools) = value.get("result") {
                            json!({"tools": tools})
                        } else {
                            let message = value
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("MergeTray request failed");
                            writeln!(
                                stdout,
                                "{}",
                                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":message}})
                            )?;
                            stdout.flush()?;
                            continue;
                        }
                    }
                    Err(error) => {
                        writeln!(
                            stdout,
                            "{}",
                            json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":error.to_string()}})
                        )?;
                        stdout.flush()?;
                        continue;
                    }
                }
            }
            Some("tools/call") => {
                let params = request.get("params").unwrap_or(&Value::Null);
                let message = json!({"token":token,"name":params.get("name"),"arguments":params.get("arguments").unwrap_or(&json!({}))});
                let response = crate::links::call(Path::new(&socket), &message, TIMEOUT);
                match response {
                    Ok(value) => match value.get("result") {
                        Some(result) => tool_content(result),
                        None => {
                            json!({"isError":true,"content":[{"type":"text","text":value.get("error").and_then(Value::as_str).unwrap_or("MergeTray request failed") }]})
                        }
                    },
                    Err(error) => {
                        json!({"isError":true,"content":[{"type":"text","text":error.to_string()}]})
                    }
                }
            }
            _ => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":result})
        )?;
        stdout.flush()?;
    }
    Ok(())
}

/// Resolves an optional read target stream against the caller's visibility scope.
///
/// - The caller's own stream is always readable.
/// - Restricted (`WorktreeOnly`) sessions can only read their own stream.
/// - The hidden Oracle system stream cannot be read by another session.
/// - Ordinary sessions can read their own stream tree by default, or any existing
///   non-Oracle stream when cross-stream MCP access is enabled in Settings → Agents.
pub(super) fn resolve_read_stream_on(
    conn: &rusqlite::Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    stream_id: Option<StreamId>,
) -> Result<StreamId, CoreError> {
    let target_id = stream_id.unwrap_or(root_id);
    if target_id == root_id {
        return Ok(target_id);
    }
    if !scope.ordinary {
        return Err(CoreError::invalid(
            "An automatic step can only read its own stream.",
        ));
    }
    let stream = db::require_stream(conn, target_id)?;
    if stream.origin == crate::domain::StreamOrigin::Oracle {
        return Err(CoreError::invalid(
            "The Oracle system stream cannot be read by another session.",
        ));
    }
    if scope.cross_stream_reads || crate::policy::stream_in_tree(conn, root_id, &stream)? {
        return Ok(target_id);
    }
    Err(CoreError::invalid(
        "This session can only read streams in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
    ))
}

pub(super) fn resolve_read_stream(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    stream_id: Option<StreamId>,
) -> Result<StreamId, CoreError> {
    let conn = core.lock()?;
    resolve_read_stream_on(&conn, root_id, scope, stream_id)
}

/// Non-throwing counterpart to `resolve_read_stream_on` for filtering lists of records
/// bound to an existing stream.
pub(super) fn can_read_stream_on(
    conn: &rusqlite::Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    target_id: StreamId,
) -> Result<bool, CoreError> {
    if target_id == root_id {
        return Ok(true);
    }
    if !scope.ordinary {
        return Ok(false);
    }
    let stream = db::require_stream(conn, target_id)?;
    if stream.origin == crate::domain::StreamOrigin::Oracle {
        return Ok(false);
    }
    if scope.cross_stream_reads {
        return Ok(true);
    }
    crate::policy::stream_in_tree(conn, root_id, &stream)
}

/// Parse a tool call into its typed request. The schema has already passed, so a
/// failure here (a malformed id, say) is the caller's error, not an encoding one.
pub(crate) fn parse_request<T: serde::de::DeserializeOwned>(
    name: &str,
    args: &Value,
) -> Result<T, CoreError> {
    serde_json::from_value(json!({"tool": name, "arguments": args}))
        .map_err(|error| CoreError::invalid(format!("Invalid {name} arguments: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::readiness::RuleId;
    use crate::sessions::ApprovalLevel;
    use crate::workflows::WorkflowHandoff;
    use ts_rs::TS;

    #[test]
    fn a_server_starting_recently_is_a_restart_still_under_way() {
        let now = crate::time::Timestamp::from_millis(1_800_000_000_000);
        let minutes_ago = |minutes: i64| now.plus_millis(-minutes * 60 * 1000);
        assert!(!restart_under_way(&[], now));
        assert!(restart_under_way(&[minutes_ago(1)], now));
        assert!(restart_under_way(&[minutes_ago(30), minutes_ago(9)], now));
        // One that never printed an address restarts again in time.
        assert!(!restart_under_way(&[minutes_ago(11)], now));
    }

    fn split_top_level_union(variants: &str) -> Vec<&str> {
        let mut parts = Vec::new();
        let mut depth: usize = 0;
        let mut start = 0;
        let mut skip_until = 0;
        for (i, ch) in variants.char_indices() {
            if i < skip_until {
                continue;
            }
            match ch {
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                ' ' if depth == 0 && variants.get(i..).is_some_and(|s| s.starts_with(" | ")) => {
                    parts.push(variants.get(start..i).unwrap());
                    start = i + 3;
                    skip_until = start;
                }
                _ => {}
            }
        }
        parts.push(variants.get(start..).unwrap());
        parts
    }

    fn check_variants<T: TS>(actual: impl Iterator<Item = Value>) {
        let config = ts_rs::Config::default();
        let variants = T::inline(&config);
        let actual: std::collections::BTreeSet<_> = actual.map(|value| value.to_string()).collect();
        let expected = split_top_level_union(&variants)
            .into_iter()
            .map(|variant| {
                let variant = variant
                    .strip_prefix("{ \"kind\": ")
                    .or_else(|| variant.strip_prefix("{ \"type\": "))
                    .unwrap_or(variant);
                let end = variant.strip_prefix('"').unwrap().find('"').unwrap() + 2;
                variant.get(..end).unwrap().to_owned()
            })
            .collect();
        assert_eq!(actual, expected, "{}", T::name(&config));
    }

    fn input_schema(catalog: &catalog::Catalog, scope: SessionToolScope, name: &str) -> Value {
        catalog
            .list(scope)
            .map(|tool| serde_json::to_value(tool).unwrap())
            .find(|tool| tool["name"] == name)
            .unwrap()["inputSchema"]
            .clone()
    }

    #[test]
    fn mcp_session_enums_match_rust() {
        let catalog = catalog::get().unwrap();
        let child = input_schema(catalog, SessionToolScope::ALL, "create_child_stream");
        let properties = &child["properties"];
        check_variants::<SessionProvider>(
            enum_values(&properties["provider"]).filter(|value| !value.is_null()),
        );
        check_variants::<ApprovalLevel>(
            enum_values(&properties["approvalLevel"]).filter(|value| !value.is_null()),
        );

        let list_streams = input_schema(catalog, SessionToolScope::ALL, "list_streams");
        check_variants::<crate::domain::Attention>(
            enum_values(&list_streams["properties"]["attention"]).filter(|value| !value.is_null()),
        );

        let local_review = input_schema(catalog, SessionToolScope::ALL, "start_local_review");
        let review_properties = &local_review["properties"];
        check_variants::<SessionProvider>(
            enum_values(&review_properties["provider"]).filter(|value| !value.is_null()),
        );
        check_variants::<ApprovalLevel>(
            enum_values(&review_properties["approvalLevel"]).filter(|value| !value.is_null()),
        );

        let workflow = input_schema(catalog, SessionToolScope::ALL, "edit_workflow");
        let defs = &workflow["$defs"];
        check_variants::<ApprovalLevel>(enum_values(&defs["ApprovalLevel"]));
        let person_started = defs["WorkflowTriggerSource"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["properties"]["kind"]["const"] == "person_started")
            .unwrap();
        check_variants::<RuleId>(enum_values(&person_started["properties"]["rule"]));
        let agent = defs["WorkflowNodeBody"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["properties"]["kind"]["const"] == "agent_task")
            .unwrap();
        check_variants::<SessionProvider>(
            enum_values(&agent["properties"]["provider"]).filter(|value| !value.is_null()),
        );
        check_variants::<ExecutionPolicy>(
            defs["ExecutionPolicy"]["oneOf"]
                .as_array()
                .unwrap()
                .iter()
                .map(|policy| policy["properties"]["kind"]["const"].clone()),
        );
        check_variants::<WorkflowHandoff>(
            defs["WorkflowHandoff"]["oneOf"]
                .as_array()
                .unwrap()
                .iter()
                .map(|handoff| handoff["properties"]["kind"]["const"].clone()),
        );

        let start = input_schema(catalog, SessionToolScope::ALL, "start_session");
        check_variants::<SessionProvider>(enum_values(&start["$defs"]["SessionProvider"]));
        check_variants::<ApprovalLevel>(enum_values(&start["$defs"]["ApprovalLevel"]));
        let involvement = input_schema(catalog, SessionToolScope::ALL, "set_stream_involvement");
        check_variants::<crate::status::Involvement>(enum_values(
            &involvement["$defs"]["Involvement"],
        ));
        let attention = input_schema(catalog, SessionToolScope::ALL, "set_stream_attention");
        check_variants::<crate::domain::SnoozeScope>(enum_values(
            &attention["$defs"]["SnoozeScope"],
        ));
        let attention_states: std::collections::BTreeSet<_> =
            enum_values(&attention["$defs"]["AttentionState"])
                .map(|value| value.to_string())
                .collect();
        let expected_states: std::collections::BTreeSet<_> =
            ["\"active\"", "\"snoozed\"", "\"done\"", "\"cancelled\""]
                .into_iter()
                .map(ToOwned::to_owned)
                .collect();
        assert_eq!(attention_states, expected_states);
    }

    fn enum_values(schema: &Value) -> impl Iterator<Item = Value> + '_ {
        schema["enum"].as_array().unwrap().iter().cloned()
    }
}
