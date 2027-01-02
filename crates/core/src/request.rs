//! Unified request/response interface for [`Core`].
//!
//! Covers every core-backed request/response operation in the `Backend`
//! contract (plus `stream_sessions` for headless clients), so `mergetray-headless`
//! and the remote WebSocket host share one entry point: [`Core::handle`].
//! Live channel subscriptions (`attach_session`, `attach_terminal`) and
//! transport-specific change notices stay at the transport layer.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::actions::{Action, ActionOutcome, ActionRecord, Actor};
use crate::context::ContextVersion;
use crate::device::DeviceIdentity;
use crate::error::CoreError;
use crate::ids::{DeviceId, RepositoryId, SessionId, StreamId, TerminalId, TriggerId, WorkflowId};
use crate::metrics::{Metrics, MetricsQuery};
use crate::previews::StreamPreviews;
use crate::pulls::{MergeMethods, PullRequest, PullRequestDraft};
use crate::queries::{
    Diagnostics, EnvironmentInspection, RepositoryInspection, RepositoryView, RunningTerminal,
    SessionDetail, SessionSummary, SourceResolution, StreamDetail, StreamSummary,
};
use crate::remote_access::RemoteAccessState;
use crate::service::Core;
use crate::sessions::{ModelOption, ObservationTool, PromptCommand, PromptFile, SessionProvider};
use crate::settings::Settings;
use crate::setup::{AgentTools, SetupStatus};
use crate::stream_code::{CodeScope, StreamCode};
use crate::triggers::{TriggerDelivery, TriggerSummary};
use crate::updates::UpdateStatus;
use crate::workflows::{
    AttachedWorkflowSummary, SharedNodeView, WorkflowDefinition, WorkflowProblem, WorkflowRun,
    WorkflowView,
};
use crate::worktrees::WorktreesView;

/// Result of [`Request::InspectEnvironment`]: the inspected environment plus
/// whether the underlying git probe observed changed local git facts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentProbe {
    pub inspection: Option<EnvironmentInspection>,
    pub git_changed: bool,
}

/// Every core-backed request/response call an interface or remote client can make.
///
/// State changes always flow through [`Request::Dispatch`], which executes as
/// [`Actor::Human`]. Unknown fields are rejected so callers cannot smuggle
/// provenance fields such as `actor`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "method",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Request {
    Dispatch {
        action: Box<Action>,
    },
    Settings,
    DeviceIdentity,
    RemoteAccessState,
    UpdateStatus,
    ListRepositories,
    ListMergeMethods {
        stream_id: StreamId,
    },
    DraftPullRequest {
        stream_id: StreamId,
    },
    ListReviewers {
        stream_id: StreamId,
    },
    ListPullRequests,
    ListStreams,
    OracleStream,
    /// Paginated browsing and FTS5 search over Dingus's past conversations.
    OracleChats {
        #[serde(default)]
        query: Option<String>,
        limit: u32,
        #[serde(default)]
        offset: u32,
    },
    /// What a new Dingus conversation would be told, part by part.
    DingusPrompt,
    /// The saved Dingus skins and the one in use.
    DingusSkins,
    /// Has the default agent write a skin from a description, or revise
    /// `previous` as `feedback` asks. Nothing is saved.
    GenerateDingusSkin {
        description: String,
        #[serde(default)]
        previous: Option<String>,
        #[serde(default)]
        feedback: Option<String>,
    },
    /// A saved skin as a file to share.
    ExportDingusSkin {
        skin_id: crate::ids::DingusSkinId,
    },
    StreamCode {
        stream_id: StreamId,
        scope: CodeScope,
    },
    /// Fresh stream detail, probing git directly.
    StreamDetail {
        stream_id: StreamId,
    },
    /// Cached stream detail without spawning git subprocesses.
    StreamDetailCached {
        stream_id: StreamId,
    },
    StreamSessions {
        stream_id: StreamId,
        limit: u32,
    },
    ContextHistory {
        stream_id: StreamId,
    },
    ListTriggers,
    TriggerDeliveries {
        trigger_id: TriggerId,
        limit: u32,
    },
    SharedNodes,
    AttachedWorkflows,
    ListWorkflows,
    StreamWorkflowRuns {
        stream_id: StreamId,
    },
    Workflow {
        workflow_id: WorkflowId,
    },
    ValidateWorkflow {
        definition: Box<WorkflowDefinition>,
    },
    ActionLog {
        limit: u32,
    },
    Metrics {
        query: MetricsQuery,
    },
    InspectRepository {
        path: String,
    },
    ResolveSource {
        input: String,
        #[serde(default)]
        repository_id: Option<RepositoryId>,
    },
    InspectEnvironment {
        stream_id: StreamId,
    },
    StreamPreviews {
        stream_id: StreamId,
    },
    DetachTerminal {
        terminal_id: TerminalId,
        token: u64,
    },
    WriteTerminal {
        terminal_id: TerminalId,
        data: String,
    },
    ResizeTerminal {
        terminal_id: TerminalId,
        rows: u16,
        cols: u16,
    },
    SessionImage {
        session_id: SessionId,
        path: String,
    },
    PullRequestAvatar {
        url: String,
    },
    CommentImage {
        url: String,
    },
    AttachedImage {
        path: String,
    },
    SessionFilePath {
        session_id: SessionId,
        path: String,
    },
    ContextImage {
        stream_id: StreamId,
        path: String,
    },
    SessionDetail {
        session_id: SessionId,
    },
    DetachSession {
        session_id: SessionId,
        token: u64,
    },
    FocusStream {
        #[serde(default)]
        stream_id: Option<StreamId>,
    },
    ObservationTools,
    ListModels {
        provider: SessionProvider,
    },
    PromptCommands {
        stream_id: StreamId,
        provider: SessionProvider,
    },
    SearchPromptFiles {
        stream_id: StreamId,
        provider: SessionProvider,
        query: String,
    },
    Diagnostics,
    AgentTools,
    SetupStatus,
    RunningSetupTerminals,
    Worktrees,
    RunningTerminals,
}

/// Typed reply from [`Core::handle`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Response {
    ActionOutcome(Box<ActionOutcome>),
    Settings(Box<Settings>),
    DeviceIdentity(DeviceIdentity),
    RemoteAccessState(Box<RemoteAccessState>),
    UpdateStatus(UpdateStatus),
    Repositories(Vec<RepositoryView>),
    MergeMethods(MergeMethods),
    PullRequestDraft(PullRequestDraft),
    Reviewers(Vec<String>),
    PullRequests(Vec<PullRequest>),
    Streams(Vec<StreamSummary>),
    OracleStream(Option<Box<StreamDetail>>),
    OracleChats(crate::history_search::OracleChatPage),
    DingusPrompt(Box<crate::sessions::DingusPrompt>),
    DingusSkins(crate::dingus_skins::DingusSkins),
    DingusSkinDraft(crate::dingus_skins::DingusSkinDraft),
    DingusSkinFile(crate::dingus_skins::DingusSkinFile),
    StreamCode(Option<StreamCode>),
    StreamDetail(Box<StreamDetail>),
    StreamSessions(Vec<SessionSummary>),
    ContextHistory(Vec<ContextVersion>),
    Triggers(Vec<TriggerSummary>),
    TriggerDeliveries(Vec<TriggerDelivery>),
    SharedNodes(Vec<SharedNodeView>),
    AttachedWorkflows(Vec<AttachedWorkflowSummary>),
    Workflows(Vec<WorkflowView>),
    StreamWorkflowRuns(Vec<WorkflowRun>),
    Workflow(Box<WorkflowView>),
    WorkflowProblems(Vec<WorkflowProblem>),
    ActionLog(Vec<ActionRecord>),
    Metrics(Box<Metrics>),
    RepositoryInspection(Box<RepositoryInspection>),
    SourceResolution(Box<SourceResolution>),
    EnvironmentInspection(Box<EnvironmentProbe>),
    StreamPreviews(StreamPreviews),
    SessionImage(String),
    PullRequestAvatar(String),
    CommentImage(String),
    AttachedImage(String),
    SessionFilePath(String),
    ContextImage(String),
    SessionDetail(Box<SessionDetail>),
    ObservationTools(Vec<ObservationTool>),
    Models(Vec<ModelOption>),
    PromptCommands(Vec<PromptCommand>),
    PromptFiles(Vec<PromptFile>),
    Diagnostics(Box<Diagnostics>),
    AgentTools(AgentTools),
    SetupStatus(SetupStatus),
    RunningSetupTerminals(Vec<TerminalId>),
    Worktrees(WorktreesView),
    RunningTerminals(Vec<RunningTerminal>),
    Unit,
}

impl Response {
    /// Serializes only the bare result payload, matching the JSON-lines wire
    /// format used by `mergetray-headless` (`{"id": ..., "result": <value>}`).
    pub fn to_result_value(&self) -> Result<Value, serde_json::Error> {
        match self {
            Self::ActionOutcome(value) => serde_json::to_value(value),
            Self::Settings(value) => serde_json::to_value(value),
            Self::DeviceIdentity(value) => serde_json::to_value(value),
            Self::RemoteAccessState(value) => serde_json::to_value(value),
            Self::UpdateStatus(value) => serde_json::to_value(value),
            Self::Repositories(value) => serde_json::to_value(value),
            Self::MergeMethods(value) => serde_json::to_value(value),
            Self::PullRequestDraft(value) => serde_json::to_value(value),
            Self::Reviewers(value) => serde_json::to_value(value),
            Self::PullRequests(value) => serde_json::to_value(value),
            Self::Streams(value) => serde_json::to_value(value),
            Self::OracleStream(value) => serde_json::to_value(value),
            Self::OracleChats(value) => serde_json::to_value(value),
            Self::DingusPrompt(value) => serde_json::to_value(value),
            Self::DingusSkins(value) => serde_json::to_value(value),
            Self::DingusSkinDraft(value) => serde_json::to_value(value),
            Self::DingusSkinFile(value) => serde_json::to_value(value),
            Self::StreamCode(value) => serde_json::to_value(value),
            Self::StreamDetail(value) => serde_json::to_value(value),
            Self::StreamSessions(value) => serde_json::to_value(value),
            Self::ContextHistory(value) => serde_json::to_value(value),
            Self::Triggers(value) => serde_json::to_value(value),
            Self::TriggerDeliveries(value) => serde_json::to_value(value),
            Self::SharedNodes(value) => serde_json::to_value(value),
            Self::AttachedWorkflows(value) => serde_json::to_value(value),
            Self::Workflows(value) => serde_json::to_value(value),
            Self::StreamWorkflowRuns(value) => serde_json::to_value(value),
            Self::Workflow(value) => serde_json::to_value(value),
            Self::WorkflowProblems(value) => serde_json::to_value(value),
            Self::ActionLog(value) => serde_json::to_value(value),
            Self::Metrics(value) => serde_json::to_value(value),
            Self::RepositoryInspection(value) => serde_json::to_value(value),
            Self::SourceResolution(value) => serde_json::to_value(value),
            Self::EnvironmentInspection(probe) => serde_json::to_value(&probe.inspection),
            Self::StreamPreviews(value) => serde_json::to_value(value),
            Self::SessionImage(value)
            | Self::PullRequestAvatar(value)
            | Self::CommentImage(value)
            | Self::AttachedImage(value)
            | Self::SessionFilePath(value)
            | Self::ContextImage(value) => serde_json::to_value(value),
            Self::SessionDetail(value) => serde_json::to_value(value),
            Self::ObservationTools(value) => serde_json::to_value(value),
            Self::Models(value) => serde_json::to_value(value),
            Self::PromptCommands(value) => serde_json::to_value(value),
            Self::PromptFiles(value) => serde_json::to_value(value),
            Self::Diagnostics(value) => serde_json::to_value(value),
            Self::AgentTools(value) => serde_json::to_value(value),
            Self::SetupStatus(value) => serde_json::to_value(value),
            Self::RunningSetupTerminals(value) => serde_json::to_value(value),
            Self::Worktrees(value) => serde_json::to_value(value),
            Self::RunningTerminals(value) => serde_json::to_value(value),
            Self::Unit => Ok(Value::Null),
        }
    }
}

/// Caller provenance and per-connection context for [`Core::handle_with_context`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequestContext {
    /// Authenticated remote client device ID, recorded as `actor_device_id` on
    /// dispatched actions.
    pub actor_device_id: Option<DeviceId>,
    /// Per-connection focus slot so remote `FocusStream` requests combine
    /// additively with local focus and other remote connections.
    pub focus_slot: Option<u64>,
}

impl Core {
    /// Executes one core-backed [`Request`]. State changes via
    /// [`Request::Dispatch`] always run as [`Actor::Human`].
    pub fn handle(&self, request: Request) -> Result<Response, CoreError> {
        self.handle_with_context(request, RequestContext::default())
    }

    /// Executes one core-backed [`Request`] with caller provenance and optional
    /// per-connection remote focus slot.
    #[expect(
        clippy::too_many_lines,
        reason = "single exhaustive dispatch table over every Request variant"
    )]
    pub fn handle_with_context(
        &self,
        request: Request,
        context: RequestContext,
    ) -> Result<Response, CoreError> {
        Ok(match request {
            Request::Dispatch { action } => Response::ActionOutcome(Box::new(
                self.dispatch_with_device(Actor::Human, context.actor_device_id, *action)?,
            )),
            Request::Settings => Response::Settings(Box::new(self.settings()?)),
            Request::DeviceIdentity => Response::DeviceIdentity(self.device_identity()?),
            Request::RemoteAccessState => {
                Response::RemoteAccessState(Box::new(self.remote_access_state()?))
            }
            Request::UpdateStatus => Response::UpdateStatus(self.update_status()?),
            Request::ListRepositories => Response::Repositories(self.list_repositories()?),
            Request::ListMergeMethods { stream_id } => {
                Response::MergeMethods(self.merge_methods(stream_id)?)
            }
            Request::DraftPullRequest { stream_id } => {
                Response::PullRequestDraft(self.draft_pull_request(stream_id)?)
            }
            Request::ListReviewers { stream_id } => Response::Reviewers(self.reviewers(stream_id)?),
            Request::ListPullRequests => Response::PullRequests(self.list_pull_requests()?),
            Request::ListStreams => Response::Streams(self.list_streams()?),
            Request::OracleStream => Response::OracleStream(self.oracle_stream()?.map(Box::new)),
            Request::OracleChats {
                query,
                limit,
                offset,
            } => Response::OracleChats(self.oracle_chats(query.as_deref(), limit, offset)?),
            Request::DingusPrompt => Response::DingusPrompt(Box::new(self.dingus_prompt()?)),
            Request::DingusSkins => Response::DingusSkins(self.dingus_skins()?),
            Request::GenerateDingusSkin {
                description,
                previous,
                feedback,
            } => Response::DingusSkinDraft(self.generate_dingus_skin(
                &description,
                previous.as_deref(),
                feedback.as_deref(),
            )?),
            Request::ExportDingusSkin { skin_id } => {
                Response::DingusSkinFile(self.export_dingus_skin(skin_id)?)
            }
            Request::StreamCode { stream_id, scope } => {
                Response::StreamCode(self.stream_code(stream_id, scope)?)
            }
            Request::StreamDetail { stream_id } => {
                Response::StreamDetail(Box::new(self.stream_detail(stream_id)?))
            }
            Request::StreamDetailCached { stream_id } => {
                Response::StreamDetail(Box::new(self.stream_detail_cached(stream_id)?))
            }
            Request::StreamSessions { stream_id, limit } => {
                Response::StreamSessions(self.stream_sessions(stream_id, limit)?)
            }
            Request::ContextHistory { stream_id } => {
                Response::ContextHistory(self.context_history(stream_id)?)
            }
            Request::ListTriggers => Response::Triggers(self.list_triggers()?),
            Request::TriggerDeliveries { trigger_id, limit } => {
                Response::TriggerDeliveries(self.trigger_deliveries(trigger_id, limit)?)
            }
            Request::SharedNodes => Response::SharedNodes(self.shared_nodes()?),
            Request::AttachedWorkflows => Response::AttachedWorkflows(self.attached_workflows()?),
            Request::ListWorkflows => Response::Workflows(self.list_workflows()?),
            Request::StreamWorkflowRuns { stream_id } => {
                Response::StreamWorkflowRuns(self.stream_workflow_runs(stream_id)?)
            }
            Request::Workflow { workflow_id } => {
                Response::Workflow(Box::new(self.workflow(workflow_id)?))
            }
            Request::ValidateWorkflow { definition } => {
                Response::WorkflowProblems(self.validate_workflow(&definition)?)
            }
            Request::ActionLog { limit } => Response::ActionLog(self.action_log(limit)?),
            Request::Metrics { query } => Response::Metrics(Box::new(self.metrics(&query)?)),
            Request::InspectRepository { path } => {
                Response::RepositoryInspection(Box::new(self.inspect_repository(&path)?))
            }
            Request::ResolveSource {
                input,
                repository_id,
            } => Response::SourceResolution(Box::new(self.resolve_source(&input, repository_id)?)),
            Request::InspectEnvironment { stream_id } => {
                let (inspection, git_changed) = self.inspect_environment_and_probe(stream_id)?;
                Response::EnvironmentInspection(Box::new(EnvironmentProbe {
                    inspection,
                    git_changed,
                }))
            }
            Request::StreamPreviews { stream_id } => {
                Response::StreamPreviews(self.stream_previews(stream_id)?)
            }
            Request::DetachTerminal { terminal_id, token } => {
                self.detach_terminal(terminal_id, token)?;
                Response::Unit
            }
            Request::WriteTerminal { terminal_id, data } => {
                self.write_terminal(terminal_id, data.as_bytes())?;
                Response::Unit
            }
            Request::ResizeTerminal {
                terminal_id,
                rows,
                cols,
            } => {
                self.resize_terminal(terminal_id, rows, cols)?;
                Response::Unit
            }
            Request::SessionImage { session_id, path } => {
                Response::SessionImage(self.session_image(session_id, &path)?)
            }
            Request::PullRequestAvatar { url } => {
                Response::PullRequestAvatar(self.pull_request_avatar(&url)?)
            }
            Request::CommentImage { url } => Response::CommentImage(self.comment_image(&url)?),
            Request::AttachedImage { path } => Response::AttachedImage(self.attached_image(&path)?),
            Request::SessionFilePath { session_id, path } => {
                Response::SessionFilePath(self.session_file_path(session_id, &path)?)
            }
            Request::ContextImage { stream_id, path } => {
                Response::ContextImage(self.context_image(stream_id, &path)?)
            }
            Request::SessionDetail { session_id } => {
                Response::SessionDetail(Box::new(self.session_detail(session_id)?))
            }
            Request::DetachSession { session_id, token } => {
                self.detach_session(session_id, token)?;
                Response::Unit
            }
            Request::FocusStream { stream_id } => {
                if let Some(slot) = context.focus_slot {
                    self.set_remote_focus(slot, stream_id);
                } else {
                    self.focus_stream(stream_id);
                }
                Response::Unit
            }
            Request::ObservationTools => Response::ObservationTools(self.observation_tools()?),
            Request::ListModels { provider } => Response::Models(self.list_models(provider)?),
            Request::PromptCommands {
                stream_id,
                provider,
            } => Response::PromptCommands(self.prompt_commands(stream_id, provider)?),
            Request::SearchPromptFiles {
                stream_id,
                provider,
                query,
            } => Response::PromptFiles(self.search_prompt_files(stream_id, provider, &query)?),
            Request::Diagnostics => Response::Diagnostics(Box::new(self.diagnostics())),
            Request::AgentTools => Response::AgentTools(self.agent_tools()),
            Request::SetupStatus => Response::SetupStatus(self.setup_status()),
            Request::RunningSetupTerminals => {
                Response::RunningSetupTerminals(self.running_setup_terminals()?)
            }
            Request::Worktrees => Response::Worktrees(self.worktrees()?),
            Request::RunningTerminals => Response::RunningTerminals(self.running_terminals()?),
        })
    }
}
