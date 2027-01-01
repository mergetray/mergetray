//! Authorization and dispatch metadata for state-changing actions.

use crate::actions::{Action, Actor};
use crate::error::CoreError;
use crate::ids::{
    PullRequestId, ReviewCommentId, SessionId, StreamId, StreamRunId, WorkflowId, WorkflowRunId,
};
use crate::service::Core;
use crate::sessions::{SessionProvider, store as session_store};
use crate::workflows::attached::StreamRunChoice;
use crate::workflows::{WorkflowState, WorkflowTarget};

#[derive(Clone, Copy)]
enum AgentScope {
    No,
    Config,
    RunWorkflow(WorkflowId),
    StartStreamWorkflow {
        stream_id: StreamId,
        workflow_id: WorkflowId,
        provider: Option<SessionProvider>,
    },
    RetryWorkflowRun(WorkflowRunId),
    CancelWorkflowRun(WorkflowRunId),
    RetryStreamRun(StreamRunId),
    StopStreamRun(StreamRunId),
    ContextStream(StreamId),
    StreamTree(StreamId),
    CreateStream(Option<StreamId>),
    StartStreamSession(StreamId),
    ControlSession(SessionId),
    Reparent,
    DiscardStream(StreamId),
    StartLocalReview(StreamId),
    ReReviewPullRequest(SessionId),
    RefreshPullRequest(PullRequestId),
    ReviewStream(StreamId),
    ReviewComment(ReviewCommentId),
    ReviewSession(SessionId),
    OwnSession(SessionId),
    WorkflowMemory(SessionId),
    StartBuilding(StreamId),
    Preview,
}

#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "permissions for different actors are independent"
)]
pub(crate) struct Policy {
    human: bool,
    agent: AgentScope,
    automation: bool,
    sync: bool,
    external: bool,
    denial: &'static str,
    pub(crate) wakes_runner: bool,
    pub(crate) stream_id: Option<StreamId>,
}

const HUMAN: Policy = Policy {
    human: true,
    agent: AgentScope::No,
    automation: false,
    sync: false,
    external: false,
    denial: "This actor cannot take this action.",
    wakes_runner: false,
    stream_id: None,
};

const ATTACHED_WORKFLOW_PERSON: Policy = Policy {
    denial: "Only a person can turn on, attach, continue, or stop a stream's workflow.",
    ..HUMAN
};

impl Action {
    #[expect(
        clippy::too_many_lines,
        reason = "one exhaustive declaration covers every action"
    )]
    pub(crate) const fn policy(&self) -> Policy {
        match self {
            Action::SaveSharedNode { .. } => Policy {
                agent: AgentScope::Config,
                wakes_runner: true,
                denial: "Only a person or an agent with workflow configuration access can change a shared node.",
                ..HUMAN
            },
            Action::ArchiveSharedNode { .. } => Policy {
                agent: AgentScope::Config,
                denial: "Only a person or an agent with workflow configuration access can archive a shared node.",
                ..HUMAN
            },
            Action::CreateAttachedWorkflow => Policy {
                denial: "Only a person can create a workflow for streams.",
                ..HUMAN
            },
            Action::ImportWorkflow { .. } => Policy {
                denial: "Only a person can import a workflow.",
                ..HUMAN
            },
            Action::AttachWorkflow {
                stream_id,
                workflow_id,
            } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StartStreamWorkflow {
                    stream_id: *stream_id,
                    workflow_id: *workflow_id,
                    provider: None,
                },
                wakes_runner: true,
                ..ATTACHED_WORKFLOW_PERSON
            },
            Action::ContinueStreamRun { run_id, .. } => Policy {
                agent: AgentScope::RetryStreamRun(*run_id),
                wakes_runner: true,
                ..ATTACHED_WORKFLOW_PERSON
            },
            Action::AdvanceStreamRun { .. } => Policy {
                human: false,
                automation: true,
                ..HUMAN
            },
            Action::StopStreamRun { run_id } => Policy {
                agent: AgentScope::StopStreamRun(*run_id),
                ..ATTACHED_WORKFLOW_PERSON
            },
            Action::CopyWorkflow { .. }
            | Action::ApproveWorkflow { .. }
            | Action::SetRepositoryWorkflow { .. } => ATTACHED_WORKFLOW_PERSON,
            Action::SetSettings { .. }
            | Action::SetAgentPreference { .. }
            | Action::RenameDevice { .. }
            | Action::SetOpenAiKey { .. }
            | Action::ClearOpenAiKey
            | Action::SetDingusPersona { .. }
            | Action::ResetDingusPersona
            | Action::SaveDingusSkin { .. }
            | Action::RenameDingusSkin { .. }
            | Action::DescribeDingusSkin { .. }
            | Action::DeleteDingusSkin { .. }
            | Action::UseDingusSkin { .. }
            | Action::ImportDingusSkin { .. }
            | Action::SetRemoteAccessConfig { .. }
            | Action::CreatePairingCode
            | Action::CancelPairingCode
            | Action::RevokePairedDevice { .. }
            | Action::SaveRemoteHost { .. }
            | Action::RemoveRemoteHost { .. }
            | Action::DeleteTaskDefinition { .. }
            | Action::ReviewWorkflowRun { .. }
            | Action::DeleteWorkflowMemory { .. }
            | Action::SaveTaskDefinition { .. }
            | Action::SetTaskMapping { .. }
            | Action::RegisterRepository { .. }
            | Action::RemoveRepository { .. }
            | Action::SetRepositoryCommands { .. }
            | Action::SetRepositoryServers { .. }
            | Action::RediscoverPreviewServers { .. }
            | Action::SetRepositoryAgentConfigTrust { .. }
            | Action::SetRepositoryPostAgentReviewsToGithub { .. }
            | Action::SetRepositoryExcludedFiles { .. }
            | Action::SuggestSessionFollowUp { .. }
            | Action::CancelRefillResume { .. }
            | Action::ResolveApproval { .. }
            | Action::AnswerSessionQuestion { .. }
            | Action::EnsureOracleStream
            | Action::RemoveWorktree { .. }
            | Action::PruneWorktrees { .. }
            | Action::CloseTerminal { .. }
            | Action::CleanUpWorktrees { .. }
            | Action::RetireEnvironment { force: true, .. }
            | Action::MarkSessionReviewed { .. } => HUMAN,
            Action::ReReviewPullRequest { session_id } => Policy {
                agent: AgentScope::ReReviewPullRequest(*session_id),
                ..HUMAN
            },
            Action::SendFollowUp { session_id, .. }
            | Action::SteerSession { session_id, .. }
            | Action::RetrySession { session_id, .. }
            | Action::QueueSessionMessage { session_id, .. }
            | Action::CancelQueuedMessage { session_id, .. } => Policy {
                agent: AgentScope::ControlSession(*session_id),
                ..HUMAN
            },
            Action::CheckForUpdates | Action::UpdateAndRestart { .. } => Policy {
                denial: "Only a person can update the app.",
                ..HUMAN
            },
            Action::MergeIntoBase { stream_id }
            | Action::CommitAndMergeIntoBase { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                denial: "Only a person can merge into the main branch.",
                wakes_runner: true,
                ..HUMAN
            },
            // A workflow's commit step commits what its agents left.
            Action::CommitChanges { stream_id, .. }
            | Action::CommentOnPullRequest { stream_id, .. }
            | Action::PullLatest { stream_id, .. }
            | Action::RecreateEnvironment { stream_id, .. }
            | Action::RequestReview { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                automation: true,
                ..HUMAN
            },
            Action::EditPullRequest { stream_id, .. }
            | Action::SetPullRequestTask { stream_id, .. }
            | Action::MarkPullRequestReady { stream_id, .. }
            | Action::ClosePullRequest { stream_id, .. }
            | Action::ReopenPullRequest { stream_id, .. }
            | Action::StageFiles { stream_id, .. }
            | Action::EditPageStyles { stream_id, .. }
            | Action::UnstageFiles { stream_id, .. }
            | Action::EditContext { stream_id, .. }
            | Action::UploadContextImage { stream_id, .. }
            | Action::UploadStreamFile { stream_id, .. }
            | Action::AcceptContextEdits { stream_id, .. }
            | Action::UndoContextEdits { stream_id, .. }
            | Action::RestoreContextVersion { stream_id, .. }
            | Action::CheckContextCommentTasks { stream_id, .. }
            | Action::DeleteContextComment { stream_id, .. }
            | Action::SetCommentState { stream_id, .. }
            | Action::SetPullRequestCommentState { stream_id, .. }
            | Action::EnsureEnvironment { stream_id, .. }
            | Action::UseLocalCheckout { stream_id, .. }
            | Action::ReleaseEnvironment { stream_id, .. }
            | Action::RunRepositoryCommand { stream_id, .. }
            | Action::StartPreview { stream_id, .. }
            | Action::OpenTerminal { stream_id, .. }
            | Action::SetUpPreview { stream_id, .. }
            | Action::DetectDesignSystem { stream_id, .. }
            | Action::CreateDesignSystem { stream_id, .. }
            | Action::CreateSketch { stream_id, .. }
            | Action::RenameSketch { stream_id, .. }
            | Action::ReorderSketches { stream_id, .. }
            | Action::DeleteSketch { stream_id, .. }
            | Action::OpenSketch { stream_id, .. }
            | Action::EditDraft { stream_id, .. }
            | Action::UndoDraft { stream_id, .. }
            | Action::StampDraftIds { stream_id, .. }
            | Action::ConvertDraft { stream_id, .. }
            | Action::AddDesignTokens { stream_id, .. }
            | Action::StartAgentTask { stream_id, .. }
            | Action::StartIssueWork { stream_id, .. }
            | Action::RespondToIssueComment { stream_id, .. }
            | Action::LinkPullRequest { stream_id, .. }
            | Action::PreparePullRequest { stream_id, .. }
            | Action::CreatePullRequest { stream_id, .. }
            | Action::MergePullRequest { stream_id, .. }
            | Action::DismissReviewThreads { stream_id, .. }
            | Action::ResolveReviewThreads { stream_id, .. }
            | Action::AddressPullRequestComments { stream_id, .. }
            | Action::StartPlanning { stream_id, .. }
            | Action::StartDelivery { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                ..HUMAN
            },
            // A workflow may be waiting for the push.
            Action::PushPullRequest { stream_id, .. }
            | Action::UpdatePullRequest { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                wakes_runner: true,
                ..HUMAN
            },
            Action::StartLocalReview { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StartLocalReview(*stream_id),
                ..HUMAN
            },
            Action::RunWorkflowNow { workflow_id, .. } => Policy {
                agent: AgentScope::RunWorkflow(*workflow_id),
                wakes_runner: true,
                ..HUMAN
            },
            Action::RetryWorkflowRun { run_id, .. } => Policy {
                agent: AgentScope::RetryWorkflowRun(*run_id),
                wakes_runner: true,
                ..HUMAN
            },
            Action::CancelWorkflowRun { run_id } => Policy {
                agent: AgentScope::CancelWorkflowRun(*run_id),
                wakes_runner: true,
                ..HUMAN
            },
            Action::InterruptSession { session_id } | Action::EndSession { session_id } => Policy {
                agent: AgentScope::ControlSession(*session_id),
                wakes_runner: true,
                ..HUMAN
            },
            Action::StartWorkflowInStream {
                stream_id,
                workflow_id,
                provider,
                ..
            } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StartStreamWorkflow {
                    stream_id: *stream_id,
                    workflow_id: *workflow_id,
                    provider: Some(*provider),
                },
                wakes_runner: true,
                denial: "Only a person can start a stream workflow.",
                ..HUMAN
            },
            Action::AdmitWorkflowRun { .. }
            | Action::ExpireWorkflow { .. }
            | Action::ExpireWorkflowRun { .. }
            | Action::AdvanceWorkflowRun { .. }
            | Action::ResumeAfterRefill { .. }
            | Action::FireEventWatch { .. } => Policy {
                automation: true,
                denial: "Only the automation runner can take this action.",
                human: false,
                ..HUMAN
            },
            Action::WatchEvents { session_id, .. } => Policy {
                agent: AgentScope::OwnSession(*session_id),
                human: false,
                wakes_runner: true,
                denial: "Only an agent can watch events, for its own session.",
                ..HUMAN
            },
            Action::CancelEventWatch { session_id } => Policy {
                agent: AgentScope::OwnSession(*session_id),
                ..HUMAN
            },
            Action::SendQueuedMessage { .. } => Policy {
                automation: true,
                denial: "Only a person or the automation runner can send a queued message.",
                ..HUMAN
            },
            Action::AnswerWorkflowReview { .. } => Policy {
                wakes_runner: true,
                denial: "Only a person can answer a workflow review.",
                ..HUMAN
            },
            Action::SaveWorkflowMemory { session_id, .. } => Policy {
                agent: AgentScope::WorkflowMemory(*session_id),
                automation: true,
                human: false,
                ..HUMAN
            },
            Action::StartBuilding { stream_id } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StartBuilding(*stream_id),
                human: false,
                denial: "Only an agent working in this stream can start building it.",
                ..HUMAN
            },
            Action::SetParent { parent_id, .. } => Policy {
                stream_id: *parent_id,
                agent: AgentScope::Reparent,
                sync: true,
                ..HUMAN
            },
            Action::CreateStream { parent_id, .. } => Policy {
                stream_id: *parent_id,
                agent: AgentScope::CreateStream(*parent_id),
                ..HUMAN
            },
            Action::DiscardStream { stream_id } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::DiscardStream(*stream_id),
                ..HUMAN
            },
            Action::EditStream { stream_id, .. }
            | Action::MoveStream { stream_id, .. }
            | Action::SetInvolvement { stream_id, .. }
            | Action::SetNote { stream_id, .. }
            | Action::SetWorkType { stream_id, .. }
            | Action::SetStreamKind { stream_id, .. }
            | Action::LinkSource { stream_id, .. }
            | Action::UnlinkSource { stream_id, .. }
            | Action::SetSourcesRead { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StreamTree(*stream_id),
                ..HUMAN
            },
            Action::AddContextImage { stream_id, .. }
            | Action::AddContextComment { stream_id, .. }
            | Action::EditContextComment { stream_id, .. }
            | Action::ReactToContextComment { stream_id, .. }
            | Action::ResolveContextThread { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::ContextStream(*stream_id),
                ..HUMAN
            },
            Action::NameStream { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                sync: true,
                human: false,
                ..HUMAN
            },
            Action::SetStreamWorkflow { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                denial: "Only a person can change a stream's workflow.",
                ..HUMAN
            },
            Action::SetStreamPinned { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                denial: "Only a person can pin or unpin a stream.",
                ..HUMAN
            },
            Action::SetAttention { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::StreamTree(*stream_id),
                automation: true,
                sync: true,
                ..HUMAN
            },
            Action::AddReviewFinding { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::ReviewStream(*stream_id),
                human: false,
                denial: "Only a reviewing agent can post findings.",
                ..HUMAN
            },
            Action::AddReviewComment { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::ReviewStream(*stream_id),
                denial: "Review changes require a person or an agent working in this stream.",
                ..HUMAN
            },
            Action::ReportReviewCoverage { session_id, .. } => Policy {
                agent: AgentScope::ReviewSession(*session_id),
                human: false,
                denial: "Only the reviewing session can report its coverage.",
                ..HUMAN
            },
            Action::ReplyToReviewComment { comment_id, .. }
            | Action::EditReviewComment { comment_id, .. }
            | Action::DeleteReviewComment { comment_id, .. }
            | Action::SetReviewCommentStatus { comment_id, .. } => Policy {
                agent: AgentScope::ReviewComment(*comment_id),
                denial: "Review changes require a person or an agent working in this stream.",
                ..HUMAN
            },
            Action::UpdateReviewComment { comment_id, .. } => Policy {
                agent: AgentScope::ReviewComment(*comment_id),
                human: false,
                denial: "Only an agent session can update a review comment here.",
                ..HUMAN
            },
            Action::ClearReviewComments { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                denial: "Only a person can clear review comments.",
                ..HUMAN
            },
            Action::SyncReviewCommentsToGithub { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                denial: "Only a person can post review replies to GitHub.",
                ..HUMAN
            },
            Action::AgentEditContext { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::ContextStream(*stream_id),
                human: false,
                ..HUMAN
            },
            Action::RefreshSource { stream_id, .. }
            | Action::AttachPullRequest { stream_id, .. }
            | Action::PostAgentReview { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                sync: true,
                ..HUMAN
            },
            Action::RetireEnvironment {
                stream_id,
                force: false,
            } => Policy {
                stream_id: Some(*stream_id),
                automation: true,
                sync: true,
                ..HUMAN
            },
            // An agent drives only its own stream's simulator, to check native UI.
            Action::SimulatorInput { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::ReviewStream(*stream_id),
                ..HUMAN
            },
            // An agent restarts its own stream's servers, to check what it
            // added; MergeTray does too, after an agent writes a design system.
            Action::RestartPreview { stream_id, .. } => Policy {
                stream_id: Some(*stream_id),
                agent: AgentScope::Preview,
                automation: true,
                ..HUMAN
            },
            Action::StopPreview { stream_id, .. } | Action::SavePreviewSetup { stream_id, .. } => {
                Policy {
                    stream_id: Some(*stream_id),
                    agent: AgentScope::Preview,
                    ..HUMAN
                }
            }
            Action::OpenSetupTerminal { .. } | Action::CloseSetupTerminal { .. } => Policy {
                denial: "Only a person can set up a coding agent.",
                ..HUMAN
            },
            Action::StartSession { stream_id, .. } | Action::StartStreamWork { stream_id, .. } => {
                Policy {
                    stream_id: Some(*stream_id),
                    agent: AgentScope::StartStreamSession(*stream_id),
                    ..HUMAN
                }
            }
            Action::TrackPullRequest { .. } | Action::NameSession { .. } => Policy {
                sync: true,
                human: false,
                ..HUMAN
            },
            Action::RefreshPullRequest { pull_request_id } => Policy {
                agent: AgentScope::RefreshPullRequest(*pull_request_id),
                automation: true,
                sync: true,
                ..HUMAN
            },
            Action::CreateTrigger { .. }
            | Action::EditTrigger { .. }
            | Action::DeleteTrigger { .. }
            | Action::SaveTriggerSource { .. }
            | Action::EnableTriggerSource { .. }
            | Action::PauseTriggerSource { .. }
            | Action::DeleteTriggerSource { .. }
            | Action::CreateWorkflow { .. }
            | Action::PauseWorkflow { .. }
            | Action::ArchiveWorkflow { .. } => Policy {
                agent: AgentScope::Config,
                ..HUMAN
            },
            Action::ReceiveExternalEvent { .. } => Policy {
                external: true,
                wakes_runner: true,
                denial: "Only a trigger's source can record an external event.",
                human: false,
                ..HUMAN
            },
            Action::EditWorkflow { .. } | Action::EnableWorkflow { .. } => Policy {
                agent: AgentScope::Config,
                wakes_runner: true,
                ..HUMAN
            },
        }
    }
}

impl Core {
    pub(crate) fn allows(
        &self,
        actor: Actor,
        action: &Action,
        policy: Policy,
    ) -> Result<(), CoreError> {
        let allowed = match actor {
            Actor::Human => policy.human,
            Actor::Automation => policy.automation,
            Actor::Sync => policy.sync,
            Actor::Hook => false,
            Actor::External { .. } | Actor::Source { .. } => {
                return self.allows_delivery(actor, action, policy);
            }
            Actor::Agent { session_id } => self.allows_agent(session_id, action, policy.agent)?,
        };
        allowed
            .then_some(())
            .ok_or_else(|| CoreError::invalid(policy.denial))
    }

    fn allows_delivery(
        &self,
        actor: Actor,
        action: &Action,
        policy: Policy,
    ) -> Result<(), CoreError> {
        if policy.external
            && let Action::ReceiveExternalEvent {
                trigger_id,
                source_id,
                external_id,
                ..
            } = action
        {
            match actor {
                Actor::External {
                    trigger_id: target,
                    source_id: through,
                } if target == *trigger_id && through == *source_id && external_id.is_none() => {
                    return Ok(());
                }
                Actor::Source {
                    trigger_id: target,
                    source_id: through,
                } if target == *trigger_id && through == *source_id && external_id.is_some() => {
                    return self.source_may_poll(through, target);
                }
                Actor::Human
                | Actor::Hook
                | Actor::Sync
                | Actor::Automation
                | Actor::Agent { .. }
                | Actor::External { .. }
                | Actor::Source { .. } => {}
            }
        }
        Err(CoreError::invalid(
            if matches!(actor, Actor::Source { .. }) {
                "A source can only deliver an item to its own trigger."
            } else {
                "A delivery can only record its own source's event."
            },
        ))
    }

    fn allows_agent(
        &self,
        session_id: SessionId,
        action: &Action,
        scope: AgentScope,
    ) -> Result<bool, CoreError> {
        let session = session_store::require_session(&*self.lock()?, session_id)?;
        check_agent_execution_policy(&session.execution_policy, action)?;
        if session.ended_at.is_some()
            && !matches!(scope, AgentScope::No | AgentScope::WorkflowMemory(_))
        {
            return Err(CoreError::invalid("This session has ended."));
        }
        Ok(match scope {
            AgentScope::No => false,
            AgentScope::Config => {
                if !agent_mcp_permissions_on(&*self.lock()?, session.stream_id)?
                    .workflow_configuration
                {
                    return Err(CoreError::invalid(
                        "Workflow and trigger configuration MCP access is off. Turn it on in Settings → Agents.",
                    ));
                }
                true
            }
            AgentScope::RunWorkflow(workflow_id) => {
                self.allow_agent_run_workflow(session.stream_id, workflow_id)?
            }
            AgentScope::StartStreamWorkflow {
                stream_id,
                workflow_id,
                provider,
            } => self.allow_agent_start_stream_workflow(
                session.stream_id,
                stream_id,
                workflow_id,
                provider,
            )?,
            AgentScope::RetryWorkflowRun(run_id) => {
                self.allow_agent_retry_workflow_run(session.stream_id, run_id)?
            }
            AgentScope::CancelWorkflowRun(run_id) => {
                self.allow_agent_cancel_workflow_run(session.stream_id, run_id)?
            }
            AgentScope::StopStreamRun(run_id) => {
                self.allow_agent_stop_stream_run(session.stream_id, run_id)?
            }
            AgentScope::RetryStreamRun(run_id) => {
                self.allow_agent_retry_stream_run(session.stream_id, run_id, action)?
            }
            AgentScope::ReviewStream(stream_id) => stream_id == session.stream_id,
            AgentScope::ContextStream(stream_id) => {
                if stream_id == session.stream_id {
                    true
                } else if !session.execution_policy.is_ordinary() {
                    false
                } else {
                    self.agent_stream_in_scope(session.stream_id, stream_id)?;
                    true
                }
            }
            AgentScope::StreamTree(stream_id) => {
                self.allows_agent_stream_tree(session.stream_id, stream_id, action)?
            }
            AgentScope::CreateStream(parent_id) => {
                self.allows_agent_create_stream(session.stream_id, parent_id, action)?
            }
            AgentScope::StartStreamSession(stream_id) => {
                self.allows_agent_start_session(session.stream_id, stream_id, action)?
            }
            AgentScope::ControlSession(target_session_id) => self.allows_agent_control_session(
                session_id,
                session.stream_id,
                target_session_id,
                action,
            )?,
            AgentScope::Reparent => self.allows_agent_reparent(session.stream_id, action)?,
            AgentScope::DiscardStream(stream_id) => {
                self.allows_agent_discard_stream(session.stream_id, stream_id)?
            }
            AgentScope::StartLocalReview(stream_id) => {
                self.allows_agent_start_local_review(session.stream_id, stream_id, action)?
            }
            AgentScope::ReReviewPullRequest(target_session_id) => {
                self.allows_agent_re_review_pull_request(session.stream_id, target_session_id)?
            }
            AgentScope::RefreshPullRequest(pull_request_id) => {
                self.allows_agent_refresh_pull_request(session.stream_id, pull_request_id)?
            }
            AgentScope::StartBuilding(stream_id) => {
                stream_id == session.stream_id && self.may_start_building(stream_id, session_id)?
            }
            AgentScope::ReviewComment(comment_id) => {
                self.allow_agent_review_comment(session.stream_id, comment_id, action)?
            }
            AgentScope::ReviewSession(target)
            | AgentScope::OwnSession(target)
            | AgentScope::WorkflowMemory(target) => target == session_id,
            AgentScope::Preview => self.allows_agent_preview(&session, action)?,
        })
    }

    fn allows_agent_stream_tree(
        &self,
        root_stream_id: StreamId,
        stream_id: StreamId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if matches!(
            action,
            Action::EditStream {
                intent: Some(_),
                ..
            }
        ) {
            return Ok(false);
        }
        self.agent_stream_in_scope(root_stream_id, stream_id)?;
        Ok(true)
    }

    fn allows_agent_discard_stream(
        &self,
        root_stream_id: StreamId,
        stream_id: StreamId,
    ) -> Result<bool, CoreError> {
        if stream_id == root_stream_id {
            return Err(CoreError::invalid(
                "A session cannot discard its own stream.",
            ));
        }
        self.agent_stream_in_scope(root_stream_id, stream_id)?;
        Ok(true)
    }

    fn allows_agent_start_local_review(
        &self,
        root_stream_id: StreamId,
        stream_id: StreamId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        self.agent_stream_in_scope(root_stream_id, stream_id)?;
        Ok(!matches!(
            action,
            Action::StartLocalReview {
                approval_level: Some(level),
                ..
            } if level.is_full_access()
        ))
    }

    fn allows_agent_re_review_pull_request(
        &self,
        root_stream_id: StreamId,
        target_session_id: SessionId,
    ) -> Result<bool, CoreError> {
        let target_stream =
            session_store::require_session(&*self.lock()?, target_session_id)?.stream_id;
        self.agent_stream_in_scope(root_stream_id, target_stream)?;
        Ok(true)
    }

    fn allows_agent_refresh_pull_request(
        &self,
        root_stream_id: StreamId,
        pull_request_id: PullRequestId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let pull = crate::pulls::store::load(&conn, pull_request_id)?
            .ok_or_else(|| CoreError::not_found("Pull request", &pull_request_id))?;
        let cross_stream = agent_mcp_permissions_on(&conn, root_stream_id)?.cross_stream_reads;
        if pull.stream_id != root_stream_id && !cross_stream {
            let target = crate::db::require_stream(&conn, pull.stream_id)?;
            if !stream_in_tree(&conn, root_stream_id, &target)? {
                return Err(CoreError::invalid(
                    "This session can only refresh pull requests in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to access other streams.",
                ));
            }
        }
        Ok(true)
    }

    fn allow_agent_review_comment(
        &self,
        caller_stream_id: StreamId,
        comment_id: ReviewCommentId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let target = crate::review_comments::comment_stream(&conn, comment_id)?;
        if target != caller_stream_id {
            return Ok(false);
        }
        if matches!(action, Action::SetReviewCommentStatus { status, .. }
            if *status != crate::review_comments::CommentStatus::Open)
        {
            return Err(CoreError::invalid(
                "Use update_review_comment with an explanatory reply.",
            ));
        }
        Ok(true)
    }

    fn allows_agent_preview(
        &self,
        session: &crate::sessions::Session,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if matches!(
            action,
            Action::StopPreview {
                teardown_command: Some(_),
                ..
            }
        ) {
            return Err(CoreError::invalid(
                "Only a person can change a preview's teardown command.",
            ));
        }
        Ok(if let Action::SavePreviewSetup { stream_id, .. } = action {
            *stream_id == session.stream_id && self.is_preview_setup(session.id)?
        } else if let Action::StopPreview { stream_id, .. }
        | Action::RestartPreview { stream_id, .. } = action
        {
            *stream_id == session.stream_id
        } else {
            false
        })
    }

    pub(crate) fn agent_stream_in_scope(
        &self,
        root_id: StreamId,
        target_id: StreamId,
    ) -> Result<(), CoreError> {
        let conn = self.lock()?;
        let cross_stream = agent_mcp_permissions_on(&conn, root_id)?.cross_stream_orchestration;
        let _target = require_orchestration_stream(
            &conn,
            root_id,
            target_id,
            cross_stream,
            "The target stream must be in this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to act on other streams.",
        )?;
        Ok(())
    }

    fn allows_agent_create_stream(
        &self,
        root_id: StreamId,
        parent_id: Option<StreamId>,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if matches!(
            action,
            Action::CreateStream {
                local_checkout: true,
                ..
            }
        ) {
            return Ok(false);
        }
        let conn = self.lock()?;
        let cross_stream = agent_mcp_permissions_on(&conn, root_id)?.cross_stream_orchestration;
        if let Some(parent_id) = parent_id {
            let parent = crate::db::require_stream(&conn, parent_id)?;
            if parent.origin == crate::domain::StreamOrigin::Oracle {
                return Err(CoreError::invalid(
                    "The Oracle system stream cannot have sub-streams.",
                ));
            }
            if !cross_stream && !stream_in_tree(&conn, root_id, &parent)? {
                return Err(CoreError::invalid(
                    "The parent must be in this session's stream tree.",
                ));
            }
        } else if !cross_stream {
            return Err(CoreError::invalid(
                "An agent must create a child stream. Turn on cross-stream orchestration MCP access in Settings → Agents to create a top-level stream.",
            ));
        }
        Ok(true)
    }

    fn allows_agent_start_session(
        &self,
        root_id: StreamId,
        stream_id: StreamId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if stream_id == root_id {
            return Err(CoreError::invalid(
                "An agent must start work in another stream, such as a child stream.",
            ));
        }
        self.agent_stream_in_scope(root_id, stream_id)?;
        Ok(
            if let Action::StartSession {
                execution_policy,
                approval_level,
                ..
            } = action
            {
                execution_policy.is_ordinary()
                    && !approval_level.is_some_and(crate::sessions::ApprovalLevel::is_full_access)
            } else if let Action::StartStreamWork { approval_level, .. } = action {
                !approval_level.is_some_and(crate::sessions::ApprovalLevel::is_full_access)
            } else {
                false
            },
        )
    }

    fn allows_agent_control_session(
        &self,
        caller_session_id: SessionId,
        root_id: StreamId,
        target_session_id: SessionId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if target_session_id == caller_session_id {
            return Err(CoreError::invalid("This session cannot target itself."));
        }
        let target = session_store::require_session(&*self.lock()?, target_session_id)?;
        if matches!(
            target.execution_policy,
            crate::sessions::ExecutionPolicy::Observation { .. }
        ) {
            return Err(CoreError::invalid(
                "An agent cannot control an observation session.",
            ));
        }
        self.agent_stream_in_scope(root_id, target.stream_id)?;
        Ok(!matches!(
            action,
            Action::SendFollowUp {
                approval_level: Some(level),
                ..
            } | Action::RetrySession {
                approval_level: Some(level),
                ..
            } if level.is_full_access()
        ))
    }

    fn allows_agent_reparent(&self, root_id: StreamId, action: &Action) -> Result<bool, CoreError> {
        let Action::SetParent {
            stream_ids,
            parent_id,
        } = action
        else {
            return Ok(false);
        };
        let cross_stream =
            agent_mcp_permissions_on(&*self.lock()?, root_id)?.cross_stream_orchestration;
        if let Some(parent_id) = parent_id {
            let parent = crate::db::require_stream(&*self.lock()?, *parent_id)?;
            if parent.origin == crate::domain::StreamOrigin::Oracle {
                return Err(CoreError::invalid(
                    "The Oracle system stream cannot be a parent stream.",
                ));
            }
        }
        for &stream_id in stream_ids {
            let stream = crate::db::require_stream(&*self.lock()?, stream_id)?;
            if stream.origin == crate::domain::StreamOrigin::Oracle {
                return Err(CoreError::invalid(
                    "The Oracle system stream cannot be reparented.",
                ));
            }
        }
        if !cross_stream {
            let parent_id = parent_id.ok_or_else(|| {
                CoreError::invalid(
                    "Promoting a stream to top-level requires cross-stream orchestration MCP access in Settings → Agents.",
                )
            })?;
            self.agent_stream_in_scope(root_id, parent_id)?;
            for &stream_id in stream_ids {
                self.agent_stream_in_scope(root_id, stream_id)?;
            }
        }
        Ok(true)
    }

    fn allow_agent_run_workflow(
        &self,
        caller_stream_id: StreamId,
        workflow_id: WorkflowId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        let workflow = crate::workflows::store::require(&conn, workflow_id)?;
        if workflow.definition.attached.is_some() {
            return Err(CoreError::invalid(
                "Use start_stream_workflow for stream workflows.",
            ));
        }
        if workflow.state != WorkflowState::Enabled {
            return Err(CoreError::invalid(
                "Only an enabled workflow can be started by an agent.",
            ));
        }
        let default_agent = crate::settings::default_agent(&conn)?;
        if workflow
            .definition
            .uses_full_access_for_provider(&conn, Some(default_agent))?
        {
            return Err(CoreError::invalid(
                "Only a person can run a workflow with Full access.",
            ));
        }
        if let WorkflowTarget::Stream { stream_id } = workflow.definition.target {
            require_orchestration_stream_tx(
                &conn,
                caller_stream_id,
                stream_id,
                permissions.cross_stream_orchestration,
                "This workflow targets a stream outside this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to run it.",
            )?;
        }
        Ok(true)
    }

    fn allow_agent_start_stream_workflow(
        &self,
        caller_stream_id: StreamId,
        stream_id: StreamId,
        workflow_id: WorkflowId,
        provider: Option<SessionProvider>,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        require_orchestration_stream_tx(
            &conn,
            caller_stream_id,
            stream_id,
            permissions.cross_stream_orchestration,
            "The target stream must be in this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to orchestrate other streams.",
        )?;
        let workflow = crate::workflows::store::require(&conn, workflow_id)?;
        if workflow.state != WorkflowState::Enabled {
            return Err(CoreError::invalid(
                "Only an enabled workflow can be started by an agent.",
            ));
        }
        if workflow.definition.attached.is_some() {
            let approved = crate::workflows::attached::approved(&conn, workflow_id)?
                .ok_or_else(|| CoreError::invalid("Turn this workflow on before using it."))?;
            let default_agent = crate::settings::default_agent(&conn)?;
            if approved
                .definition
                .uses_full_access_for_provider(&conn, Some(default_agent))?
            {
                return Err(CoreError::invalid(
                    "Only a person can run a workflow with Full access.",
                ));
            }
        } else if workflow
            .definition
            .uses_full_access_for_provider(&conn, provider)?
        {
            return Err(CoreError::invalid(
                "Only a person can run a workflow with Full access.",
            ));
        }
        Ok(true)
    }

    fn allow_agent_retry_workflow_run(
        &self,
        caller_stream_id: StreamId,
        run_id: WorkflowRunId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        let original = crate::workflows::runs::load(&conn, run_id)?;
        let workflow = crate::workflows::store::require(&conn, original.workflow_id)?;
        if workflow.state != WorkflowState::Enabled {
            return Err(CoreError::invalid(
                "Only runs of an enabled workflow can be retried by an agent.",
            ));
        }
        if original.uses_full_access(&conn)? {
            return Err(CoreError::invalid(
                "Only a person can retry a workflow with Full access.",
            ));
        }
        require_workflow_run_orchestration_scope(
            &conn,
            caller_stream_id,
            &original,
            permissions.cross_stream_orchestration,
        )?;
        Ok(true)
    }

    fn allow_agent_cancel_workflow_run(
        &self,
        caller_stream_id: StreamId,
        run_id: WorkflowRunId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        let run = crate::workflows::runs::load(&conn, run_id)?;
        if run.uses_full_access(&conn)? {
            return Err(CoreError::invalid(
                "Only a person can cancel a workflow with Full access.",
            ));
        }
        require_workflow_run_orchestration_scope(
            &conn,
            caller_stream_id,
            &run,
            permissions.cross_stream_orchestration,
        )?;
        Ok(true)
    }

    fn allow_agent_stop_stream_run(
        &self,
        caller_stream_id: StreamId,
        run_id: StreamRunId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        let run = crate::workflows::attached::load(&conn, run_id)?;
        if stream_run_uses_full_access(&conn, &run)? {
            return Err(CoreError::invalid(
                "Only a person can stop a workflow with Full access.",
            ));
        }
        require_orchestration_stream_tx(
            &conn,
            caller_stream_id,
            run.stream_id,
            permissions.cross_stream_orchestration,
            "This run belongs to a stream outside this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to manage it.",
        )?;
        Ok(true)
    }

    fn allow_agent_retry_stream_run(
        &self,
        caller_stream_id: StreamId,
        run_id: StreamRunId,
        action: &Action,
    ) -> Result<bool, CoreError> {
        if !matches!(
            action,
            Action::ContinueStreamRun {
                choice: StreamRunChoice::Start { agent: None },
                ..
            }
        ) {
            return Ok(false);
        }
        let conn = self.lock()?;
        let permissions = require_workflow_runs_mcp(&conn, caller_stream_id)?;
        let run = crate::workflows::attached::load(&conn, run_id)?;
        if stream_run_uses_full_access(&conn, &run)? {
            return Err(CoreError::invalid(
                "Only a person can retry a workflow with Full access.",
            ));
        }
        require_orchestration_stream_tx(
            &conn,
            caller_stream_id,
            run.stream_id,
            permissions.cross_stream_orchestration,
            "This run belongs to a stream outside this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to manage it.",
        )?;
        if !run.is_retryable_flow_agent_step() {
            return Err(CoreError::invalid(
                "Only a failed, interrupted, or stopped Flow agent step can be retried by an agent.",
            ));
        }
        Ok(true)
    }
}

pub(crate) fn stream_run_uses_full_access(
    conn: &rusqlite::Connection,
    run: &crate::workflows::attached::StreamRun,
) -> Result<bool, CoreError> {
    if let Some(agent) = run.agent() {
        if agent
            .approval_level
            .is_some_and(crate::sessions::ApprovalLevel::is_full_access)
        {
            return Ok(true);
        }
        if agent.approval_level.is_none() {
            let default_approval = crate::settings::default_approval_level(conn, agent.provider)?;
            let allow_automatic_full_access = crate::settings::allow_automatic_full_access(conn)?;
            if default_approval.is_some_and(crate::sessions::ApprovalLevel::is_full_access)
                || crate::sessions::ApprovalLevel::resolve_for_step(
                    None,
                    default_approval,
                    agent.provider,
                    &crate::sessions::ExecutionPolicy::WorktreeOnly,
                    allow_automatic_full_access,
                )
                .is_some_and(crate::sessions::ApprovalLevel::is_full_access)
            {
                return Ok(true);
            }
        }
        if run
            .definition
            .uses_full_access_for_provider(conn, Some(agent.provider))?
        {
            return Ok(true);
        }
    }
    let default_agent = crate::settings::default_agent(conn)?;
    run.definition
        .uses_full_access_for_provider(conn, Some(default_agent))
}

fn require_workflow_run_orchestration_scope(
    conn: &rusqlite::Connection,
    caller_stream_id: StreamId,
    run: &crate::workflows::WorkflowRun,
    allow_cross_stream: bool,
) -> Result<(), CoreError> {
    let Some(stream_id) = run.stream_id else {
        return Ok(());
    };
    if allow_cross_stream {
        return Ok(());
    }
    if run.definition.target == WorkflowTarget::NewStream
        && let Some(origin_stream_id) = run.started_by_stream_id
        && let Some(origin_stream) = crate::db::load_stream(conn, origin_stream_id)?
        && stream_in_tree(conn, caller_stream_id, &origin_stream)?
    {
        return Ok(());
    }
    require_orchestration_stream_tx(
        conn,
        caller_stream_id,
        stream_id,
        false,
        "This run belongs to a stream outside this session's stream tree. Turn on cross-stream orchestration MCP access in Settings → Agents to manage it.",
    )
}

pub(crate) fn agent_mcp_permissions_on(
    conn: &rusqlite::Connection,
    caller_stream_id: StreamId,
) -> Result<crate::settings::McpPermissions, CoreError> {
    if crate::db::is_oracle_stream(conn, caller_stream_id)? {
        return Ok(crate::settings::McpPermissions {
            cross_stream_reads: true,
            cross_stream_orchestration: true,
            workflow_runs: true,
            workflow_configuration: true,
            window_navigation: true,
        });
    }
    crate::settings::mcp_permissions(conn)
}

fn require_workflow_runs_mcp(
    conn: &rusqlite::Connection,
    caller_stream_id: StreamId,
) -> Result<crate::settings::McpPermissions, CoreError> {
    let permissions = agent_mcp_permissions_on(conn, caller_stream_id)?;
    if !permissions.workflow_runs {
        return Err(CoreError::invalid(
            "Running workflows via MCP is off. Turn it on in Settings → Agents.",
        ));
    }
    Ok(permissions)
}

pub(crate) fn require_orchestration_stream(
    conn: &rusqlite::Connection,
    root_id: StreamId,
    target_id: StreamId,
    allow_cross_stream: bool,
    message: &'static str,
) -> Result<crate::domain::Stream, CoreError> {
    let target = crate::db::require_stream(conn, target_id)?;
    if target.origin == crate::domain::StreamOrigin::Oracle {
        return Err(CoreError::invalid(
            "The Oracle system stream cannot be targeted by this action.",
        ));
    }
    if allow_cross_stream || stream_in_tree(conn, root_id, &target)? {
        return Ok(target);
    }
    Err(CoreError::invalid(message))
}

fn require_orchestration_stream_tx(
    conn: &rusqlite::Connection,
    root_id: StreamId,
    target_id: StreamId,
    allow_cross_stream: bool,
    message: &'static str,
) -> Result<(), CoreError> {
    let _target =
        require_orchestration_stream(conn, root_id, target_id, allow_cross_stream, message)?;
    Ok(())
}

pub(crate) fn stream_in_tree(
    conn: &rusqlite::Connection,
    root_id: StreamId,
    target: &crate::domain::Stream,
) -> Result<bool, CoreError> {
    let mut cursor = Some(target.clone());
    while let Some(stream) = cursor {
        if stream.id == root_id {
            return Ok(true);
        }
        cursor = stream
            .parent_id
            .map(|id| crate::db::require_stream(conn, id))
            .transpose()?;
    }
    Ok(false)
}

impl Core {
    /// Plan's own session writes the plan and a local review reads the
    /// change, so neither can start building.
    fn may_start_building(
        &self,
        stream_id: StreamId,
        session_id: SessionId,
    ) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        if matches!(
            session_store::require_session(&conn, session_id)?.task,
            Some(crate::prompts::AgentTask::LocalReview { .. })
        ) {
            return Err(CoreError::invalid(
                "A local review reads the change; it can't start building.",
            ));
        }
        if crate::workflows::attached::is_planning_session(&conn, stream_id, session_id)? {
            return Err(CoreError::invalid(
                "Planning's session writes the plan; it can't start building.",
            ));
        }
        Ok(true)
    }
}

fn check_agent_execution_policy(
    execution_policy: &crate::sessions::ExecutionPolicy,
    action: &Action,
) -> Result<(), CoreError> {
    match execution_policy {
        crate::sessions::ExecutionPolicy::WorktreeOnly
            if !matches!(
                action,
                Action::AddReviewComment { .. }
                    | Action::AddReviewFinding { .. }
                    | Action::ReplyToReviewComment { .. }
                    | Action::EditReviewComment { .. }
                    | Action::UpdateReviewComment { .. }
                    | Action::SetReviewCommentStatus { .. }
                    | Action::ReportReviewCoverage { .. }
                    | Action::AgentEditContext { .. }
                    | Action::AddContextImage { .. }
                    | Action::AddContextComment { .. }
                    | Action::EditContextComment { .. }
            ) =>
        {
            return Err(CoreError::invalid(
                "An automatic step can only change its worktree, reviews, and context.",
            ));
        }
        crate::sessions::ExecutionPolicy::Observation { .. } => {
            return Err(CoreError::invalid(
                "Observation sessions cannot change MergeTray state.",
            ));
        }
        crate::sessions::ExecutionPolicy::Ordinary
        | crate::sessions::ExecutionPolicy::WorktreeOnly => {}
    }
    Ok(())
}

pub(crate) fn require_workflow_edit_access(
    conn: &rusqlite::Connection,
    id: crate::ids::ActionId,
    actor: Actor,
    current: &crate::workflows::WorkflowDefinition,
    definition: &crate::workflows::WorkflowDefinition,
) -> Result<(), CoreError> {
    if actor != Actor::Human
        && (current.uses_full_access(conn)? || definition.uses_full_access(conn)?)
    {
        if matches!(actor, Actor::Agent { .. }) {
            return crate::workflows::person::require(conn, id, "edit a workflow with Full access");
        }
        return Err(CoreError::invalid(
            "Only a person can edit a workflow with Full access.",
        ));
    }
    Ok(())
}

pub(crate) fn require_workflow_enable_access(
    conn: &rusqlite::Connection,
    id: crate::ids::ActionId,
    actor: Actor,
    workflow: &crate::workflows::Workflow,
) -> Result<(), CoreError> {
    if workflow.state == WorkflowState::Enabled {
        return Ok(());
    }
    if actor != Actor::Human && workflow.definition.uses_full_access(conn)? {
        if matches!(actor, Actor::Agent { .. }) {
            return crate::workflows::person::require(
                conn,
                id,
                "enable a workflow with Full access",
            );
        }
        return Err(CoreError::invalid(
            "Only a person can enable a workflow with Full access.",
        ));
    }
    Ok(())
}

pub(crate) fn require_workflow_kind_change(actor: Actor) -> Result<(), CoreError> {
    if matches!(actor, Actor::Agent { .. }) {
        return Err(CoreError::invalid(
            "An agent can't change between a stream workflow and a routine.",
        ));
    }
    Ok(())
}

pub(crate) fn agent_session(actor: Actor) -> Result<SessionId, CoreError> {
    actor
        .session_id()
        .ok_or_else(|| CoreError::invalid("This action requires an agent session."))
}
