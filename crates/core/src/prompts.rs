//! Agent tasks: recurring jobs MergeTray hands an agent, each with standing
//! instructions. A readiness rule decides when a task is the next step (see
//! `readiness::calls_to_action`); starting one is an action, so a person
//! clicking the button and a future automation do exactly the same thing.
//!
//! Legacy task selectors remain readable; launches resolve stored definitions.

use std::fmt::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor};
use crate::db;
use crate::domain::text_enum;
use crate::domain::{EnvironmentState, LinkRole, LinkedSource};
use crate::error::CoreError;
use crate::ids::{ActionId, SessionId, StreamId};
use crate::pulls::store;
use crate::sessions::store as session_store;
use crate::sessions::{SessionLaunch, SessionProvider};
use crate::settings::SessionAction;

/// Rendering and result settings owned by one automation or workflow node.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PromptSettings {
    /// Context used as the intent of a new automation stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub context: Option<String>,
    #[serde(default)]
    pub plain_text: bool,
    pub parameters: Vec<crate::tasks::TaskParameter>,
    pub result_schema: Option<serde_json::Value>,
}

impl PromptSettings {
    pub(crate) fn snapshot_definition(
        &self,
        name: &str,
        instructions: &str,
        execution_policy: &crate::sessions::ExecutionPolicy,
    ) -> crate::tasks::TaskDefinition {
        crate::tasks::TaskDefinition {
            id: crate::ids::TaskDefinitionId::generate(),
            revision: 1,
            name: name.to_owned(),
            template: instructions.to_owned(),
            plain_text: self.plain_text,
            parameters: self
                .parameters
                .iter()
                .copied()
                .filter(|p| instructions.contains(&format!("{{{{{}}}}}", p.as_str())))
                .collect(),
            result_schema: self.result_schema.clone(),
            execution_policy: execution_policy.clone(),
        }
    }
}

text_enum!(
    /// A kind of job MergeTray can hand an agent.
    AgentTaskKind {
        AutomationTask => "automation_task",
        LocalReview => "local_review",
        AddressComments => "address_comments",
        MergeBaseBranch => "merge_base_branch",
        RebaseBranch => "rebase_branch",
        /// Merge the pull request's base branch and resolve its conflicts.
        ResolveMergeConflicts => "resolve_merge_conflicts",
        /// Work through the review on your pull request.
        AddressReview => "address_review",
        /// Find out why a pull request's checks fail and fix it.
        FixFailingChecks => "fix_failing_checks",
        /// Review a pull request's changes in its worktree.
        ReviewPullRequest => "review_pull_request",
        /// Follow repo instructions, run checks, and draft a pull request.
        PreparePullRequest => "prepare_pull_request",
    }
);

impl AgentTaskKind {
    /// The task's name, as its button and Settings show it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::AutomationTask => "Stored task",
            Self::LocalReview => "Review local work",
            Self::AddressComments => "Address local comments",
            Self::MergeBaseBranch => "Merge base branch",
            Self::RebaseBranch => "Rebase branch",
            Self::ResolveMergeConflicts => "Resolve conflicts",
            Self::AddressReview => "Address review",
            Self::FixFailingChecks => "Fix failing checks",
            Self::ReviewPullRequest => "Review PR",
            Self::PreparePullRequest => "Prepare PR",
        }
    }
}

/// A job to hand an agent, and what it's about.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum AgentTask {
    AddressComments {
        snapshot: Box<crate::tasks::TaskSnapshot>,
        comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    LocalReview {
        snapshot: Box<crate::tasks::TaskSnapshot>,
        #[serde(default)]
        previous_review_id: Option<crate::ids::CodeReviewId>,
    },
    PreparePullRequest {
        snapshot: Box<crate::tasks::TaskSnapshot>,
    },
    AutomationTask {
        snapshot: Box<crate::tasks::TaskSnapshot>,
        /// A person chose to build, so Continue work can reuse this session.
        #[serde(default)]
        person_started_build: bool,
    },
    Definition {
        number: u32,
        definition_id: crate::ids::TaskDefinitionId,
        purpose: AgentTaskKind,
        snapshot: Option<Box<crate::tasks::TaskSnapshot>>,
        #[serde(default)]
        comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    MergeBaseBranch {
        number: u32,
    },
    RebaseBranch {
        number: u32,
    },
    ResolveMergeConflicts {
        number: u32,
    },
    AddressReview {
        number: u32,
        #[serde(default)]
        comment_ids: Vec<crate::ids::ReviewCommentId>,
    },
    FixFailingChecks {
        number: u32,
    },
    ReviewPullRequest {
        number: u32,
    },
}

impl AgentTask {
    pub(crate) fn result_schema(&self) -> Option<&serde_json::Value> {
        self.snapshot()?.definition.result_schema.as_ref()
    }

    /// The task definition and prompt the session started with, if recorded.
    pub(crate) fn snapshot(&self) -> Option<&crate::tasks::TaskSnapshot> {
        match self {
            Self::Definition {
                snapshot: Some(snapshot),
                ..
            }
            | Self::AddressComments { snapshot, .. }
            | Self::LocalReview { snapshot, .. }
            | Self::PreparePullRequest { snapshot }
            | Self::AutomationTask { snapshot, .. } => Some(&**snapshot),
            Self::Definition { .. }
            | Self::MergeBaseBranch { .. }
            | Self::RebaseBranch { .. }
            | Self::ResolveMergeConflicts { .. }
            | Self::AddressReview { .. }
            | Self::FixFailingChecks { .. }
            | Self::ReviewPullRequest { .. } => None,
        }
    }

    pub(crate) fn snapshot_mut(&mut self) -> Option<&mut crate::tasks::TaskSnapshot> {
        match self {
            Self::Definition {
                snapshot: Some(snapshot),
                ..
            }
            | Self::AddressComments { snapshot, .. }
            | Self::LocalReview { snapshot, .. }
            | Self::PreparePullRequest { snapshot }
            | Self::AutomationTask { snapshot, .. } => Some(&mut **snapshot),
            Self::Definition { .. }
            | Self::MergeBaseBranch { .. }
            | Self::RebaseBranch { .. }
            | Self::ResolveMergeConflicts { .. }
            | Self::AddressReview { .. }
            | Self::FixFailingChecks { .. }
            | Self::ReviewPullRequest { .. } => None,
        }
    }

    pub const fn kind(&self) -> AgentTaskKind {
        match self {
            Self::AutomationTask { .. } => AgentTaskKind::AutomationTask,
            Self::LocalReview { .. } => AgentTaskKind::LocalReview,
            Self::PreparePullRequest { .. } => AgentTaskKind::PreparePullRequest,
            Self::AddressComments { .. } => AgentTaskKind::AddressComments,
            Self::Definition { purpose, .. } => *purpose,
            Self::MergeBaseBranch { .. } => AgentTaskKind::MergeBaseBranch,
            Self::RebaseBranch { .. } => AgentTaskKind::RebaseBranch,
            Self::ResolveMergeConflicts { .. } => AgentTaskKind::ResolveMergeConflicts,
            Self::AddressReview { .. } => AgentTaskKind::AddressReview,
            Self::FixFailingChecks { .. } => AgentTaskKind::FixFailingChecks,
            Self::ReviewPullRequest { .. } => AgentTaskKind::ReviewPullRequest,
        }
    }

    /// Unified review comments this task is addressing, if any.
    pub(crate) fn address_comment_ids(&self) -> &[crate::ids::ReviewCommentId] {
        match self {
            Self::AddressComments { comment_ids, .. }
            | Self::AddressReview { comment_ids, .. }
            | Self::Definition {
                purpose: AgentTaskKind::AddressReview | AgentTaskKind::AddressComments,
                comment_ids,
                ..
            } => comment_ids,
            Self::LocalReview { .. }
            | Self::PreparePullRequest { .. }
            | Self::AutomationTask { .. }
            | Self::Definition { .. }
            | Self::MergeBaseBranch { .. }
            | Self::RebaseBranch { .. }
            | Self::ResolveMergeConflicts { .. }
            | Self::FixFailingChecks { .. }
            | Self::ReviewPullRequest { .. } => &[],
        }
    }

    /// The pull request (in the stream) the task is about.
    pub(crate) fn pull_request(&self) -> Result<u32, CoreError> {
        match self {
            Self::LocalReview { .. } => Err(CoreError::invalid(
                "Local reviews must launch through StartLocalReview.",
            )),
            Self::PreparePullRequest { .. } => Err(CoreError::invalid(
                "Pull request preparation must launch through PreparePullRequest.",
            )),
            Self::AddressComments { .. } | Self::AutomationTask { .. } => Err(CoreError::invalid(
                "Stored tasks must launch through a workflow run.",
            )),
            Self::Definition { number, .. }
            | Self::MergeBaseBranch { number }
            | Self::RebaseBranch { number }
            | Self::ResolveMergeConflicts { number }
            | Self::AddressReview { number, .. }
            | Self::FixFailingChecks { number }
            | Self::ReviewPullRequest { number } => Ok(*number),
        }
    }
}

impl AgentTaskKind {
    pub(crate) const fn session_action(self) -> Option<SessionAction> {
        Some(match self {
            Self::MergeBaseBranch | Self::RebaseBranch => SessionAction::UpdateBranch,
            Self::ResolveMergeConflicts => SessionAction::ResolveMergeConflicts,
            Self::AddressReview => SessionAction::AddressReview,
            Self::FixFailingChecks => SessionAction::FixFailingChecks,
            Self::ReviewPullRequest => SessionAction::ReviewPullRequest,
            Self::LocalReview => SessionAction::LocalReview,
            Self::AutomationTask | Self::AddressComments | Self::PreparePullRequest => return None,
        })
    }
}

impl Core {
    pub(crate) fn re_review_pull_request(
        &self,
        id: ActionId,
        actor: Actor,
        session_id: SessionId,
    ) -> Result<ActionOutcome, CoreError> {
        let session = session_store::require_session(&*self.lock()?, session_id)?;
        let number = session
            .task
            .as_ref()
            .filter(|task| task.kind() == AgentTaskKind::ReviewPullRequest)
            .ok_or_else(|| CoreError::invalid("This session is not a local pull request review."))?
            .pull_request()?;
        if session.state.is_active() {
            return Err(CoreError::invalid(
                "Wait for this review session to finish.",
            ));
        }
        let pr = store::for_stream(&*self.lock()?, session.stream_id)?
            .filter(|pr| pr.snapshot.number == number)
            .ok_or_else(|| {
                CoreError::invalid("This review's pull request is no longer attached.")
            })?;
        if pr.snapshot.state != crate::pulls::PullRequestState::Open {
            return Err(CoreError::invalid("This pull request is no longer open."));
        }
        let _refreshed = self.dispatch(
            actor,
            Action::RefreshPullRequest {
                pull_request_id: pr.id,
            },
        )?;
        let refreshed = store::for_stream(&*self.lock()?, session.stream_id)?.ok_or_else(|| {
            CoreError::invalid("This review's pull request is no longer attached.")
        })?;
        if refreshed.snapshot.state != crate::pulls::PullRequestState::Open {
            return Err(CoreError::invalid("This pull request is no longer open."));
        }
        let environment = db::environment_for_stream(&*self.lock()?, session.stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no worktree to review."))?;
        if environment.id != session.environment_id
            || environment.branch != refreshed.snapshot.head_branch
        {
            return Err(CoreError::invalid(
                "The review session's worktree is not on this pull request's branch.",
            ));
        }
        self.pull_latest_for_action(id, session.stream_id)?;
        let git = self.git()?;
        if git
            .resolve_commit(Path::new(&environment.path), "HEAD")?
            .as_deref()
            != Some(refreshed.snapshot.head_sha.as_str())
        {
            return Err(CoreError::invalid(
                "The worktree does not match the pull request's latest head. Refresh the pull request and worktree before reviewing.",
            ));
        }
        self.send_follow_up(
            id,
            session_id,
            &format!(
                "Re-review #{number} at commit {}. Check whether each finding from your previous review was fixed, then look for any new issues. Report remaining and new findings clearly.",
                refreshed.snapshot.head_sha
            ),
            &[],
            crate::sessions::TurnOptions { approval_level: None,  model: None, effort: None, purpose: crate::sessions::TurnPurpose::Task, spoken: false },
        )
    }

    pub(crate) fn prepare_pr_review(
        &self,
        id: ActionId,
        stream_id: StreamId,
        snapshot: &crate::pulls::PullRequestSnapshot,
    ) -> Result<(), CoreError> {
        // A review reads the pull request's code where it runs: refuse
        // rather than review some other branch.
        let (environment, _created) = self.ensure_environment(id, stream_id)?;
        self.validate_pr_review_checkout(Path::new(&environment.path), snapshot)
    }

    pub(crate) fn validate_pr_review_checkout(
        &self,
        path: &Path,
        snapshot: &crate::pulls::PullRequestSnapshot,
    ) -> Result<(), CoreError> {
        let number = snapshot.number;
        let git = self.git()?;
        let branch = git.current_branch(path)?;
        if branch.as_deref() != Some(&snapshot.head_branch) {
            return Err(CoreError::invalid(format!(
                "This stream's worktree is on {}, not #{number}'s branch {}.",
                branch.unwrap_or_else(|| "detached HEAD".to_owned()),
                snapshot.head_branch
            )));
        }
        if git.resolve_commit(path, "HEAD")?.as_deref() != Some(&snapshot.head_sha) {
            return Err(CoreError::invalid(format!(
                "This worktree isn't at #{number}'s recorded head {}. Update the worktree and refresh the pull request before reviewing.",
                snapshot.head_sha
            )));
        }
        if git.changed_paths(path)? != 0 {
            return Err(CoreError::invalid(
                "This worktree has local changes. Commit or remove them before reviewing the pull request.",
            ));
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors Action::StartLocalReview launch parameters plus actor"
    )]
    pub(crate) fn start_local_review(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        provider: SessionProvider,
        model: Option<&str>,
        effort: Option<&str>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<ActionOutcome, CoreError> {
        let (stream, definition) = {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, stream_id)?;
            if stream.repository_id.is_none() {
                return Err(CoreError::invalid("Local review needs a repository."));
            }
            let definition = conn.query_row(
                "SELECT definition_json FROM task_definitions WHERE id = '00000000-0000-7000-8000-000000000005'",
                [],
                |row| db::json_column::<crate::tasks::TaskDefinition>(row, 0),
            )?;
            (stream, definition)
        };
        let approval_level = match (actor, approval_level) {
            (Actor::Agent { session_id }, None)
                if definition.execution_policy == crate::sessions::ExecutionPolicy::Ordinary =>
            {
                let parent = session_store::require_session(&*self.lock()?, session_id)?;
                Some(
                    if parent.provider == provider {
                        parent.approval_level
                    } else {
                        None
                    }
                    .unwrap_or_else(|| crate::sessions::ApprovalLevel::default_for(provider)),
                )
            }
            (_, level) => level,
        };
        let mut prompt = crate::tasks::resolve(&definition, &stream, None)?;
        let previous_review_id = if definition.result_schema.is_none() {
            crate::code_reviews::review_context(&*self.lock()?, stream_id, &mut prompt)?
        } else {
            None
        };
        self.start_task_session(
            id,
            SessionAction::LocalReview,
            &SessionLaunch {
                approval_level,
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model,
                effort,
                execution_policy: definition.execution_policy.clone(),
                task: Some(AgentTask::LocalReview {
                    previous_review_id,
                    snapshot: Box::new(crate::tasks::TaskSnapshot {
                        definition,
                        prompt: prompt.clone(),
                    }),
                }),
                preview_setup: false,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Chat,
                spoken: false,
            },
        )
    }

    pub(crate) fn prepare_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: Option<SessionProvider>,
        model: Option<&str>,
        effort: Option<&str>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, _repository) = self.stream_and_repository(
            stream_id,
            "This stream has no repository to prepare a pull request in.",
        )?;
        let (provider, existing) = {
            let conn = self.lock()?;
            let provider = match provider {
                Some(provider) => provider,
                None => crate::settings::default_agent(&conn)?,
            };
            let existing = store::for_stream(&conn, stream_id)?;
            (provider, existing)
        };
        if let Some(existing) =
            existing.filter(|pull| pull.snapshot.state != crate::pulls::PullRequestState::Closed)
        {
            return Err(CoreError::invalid(format!(
                "This stream already has pull request #{}.",
                existing.snapshot.number
            )));
        }
        let _environment = self.code_checkout(stream_id)?.ok_or_else(|| {
            CoreError::invalid("This stream has no worktree branch to prepare a pull request from.")
        })?;
        let prompt = crate::pulls::PREPARE_PULL_REQUEST_INSTRUCTIONS.to_owned();
        let definition = crate::tasks::TaskDefinition {
            id: crate::ids::TaskDefinitionId::generate(),
            revision: 1,
            name: AgentTaskKind::PreparePullRequest.name().to_owned(),
            template: prompt.clone(),
            plain_text: true,
            parameters: Vec::new(),
            execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
            result_schema: Some(crate::pulls::prepare_pull_request_schema()),
        };
        let snapshot = Box::new(crate::tasks::TaskSnapshot {
            definition,
            prompt: prompt.clone(),
        });
        self.launch_session(
            id,
            &SessionLaunch {
                approval_level,
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model,
                effort,
                execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                task: Some(AgentTask::PreparePullRequest { snapshot }),
                preview_setup: false,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Chat,
                spoken: false,
            },
            |tx, session, _turn, environment_created| {
                Ok(ActionOutcome::SessionStarted {
                    stream: db::require_stream(tx, stream_id)?,
                    session: Box::new(session),
                    environment_created,
                })
            },
        )
    }

    /// Plans from the stream's intent, or from the person's own message
    /// (and files) when the new-session composer sends one.
    pub(crate) fn start_planning(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: SessionProvider,
        selection: (
            Option<&str>,
            Option<&str>,
            Option<crate::sessions::ApprovalLevel>,
        ),
        (message, files): (&str, &[String]),
    ) -> Result<ActionOutcome, CoreError> {
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        let instructions = "Plan this stream. Research the code, then write a concise approach and verification plan in the context doc with edit_context (naming key files, or recommending against the change if it isn't worth doing). Don't edit repository files or start building.";
        let message = message.trim();
        let outcome = if message.is_empty() && files.is_empty() {
            self.start_intent_session(
                id,
                &stream,
                instructions,
                crate::sessions::LaunchPurpose::Planning,
                provider,
                selection,
            )?
        } else {
            let (model, effort, approval_level) = selection;
            let opening = if message.is_empty() {
                format!("Work on {}", stream.title)
            } else {
                message.to_owned()
            };
            let prompt = format!("{opening}\n\n{instructions}");
            self.start_task_session(
                id,
                SessionAction::StreamWork,
                &SessionLaunch {
                    provider,
                    stream_id: stream.id,
                    prompt: &prompt,
                    files,
                    model,
                    effort,
                    approval_level,
                    task: None,
                    execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                    preview_setup: false,
                    workflow_memory: false,
                    purpose: crate::sessions::LaunchPurpose::Planning,
                    spoken: false,
                },
            )?
        };
        if let ActionOutcome::SessionStarted { session, .. }
        | ActionOutcome::SessionUpdated { session, .. } = &outcome
        {
            self.record_planning_session(id, stream_id, session.id)?;
        }
        Ok(outcome)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors StartStreamWork action fields plus human-actor flag"
    )]
    pub(crate) fn start_stream_work(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: SessionProvider,
        model: Option<&str>,
        effort: Option<&str>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
        human_started: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        crate::stream_workflow::refuse_building_an_issue(
            &stream,
            crate::stream_workflow::StreamWorkflowStage::Implement,
        )?;
        let repository = stream
            .repository_id
            .map(|repository_id| db::load_repository(&*self.lock()?, repository_id))
            .transpose()?
            .flatten();
        // The Build brief asks the agent to keep the context doc current.
        let instructions = if repository
            .as_ref()
            .is_some_and(|repository| repository.repo.is_some())
        {
            "Implement the stream's intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review."
        } else if repository.is_some() {
            "Implement the stream's intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review. This repository is local (no GitHub remote)."
        } else {
            "Carry out the stream's intent using this stream's working folder."
        };
        let agent = crate::workflows::attached::StepAgent {
            provider,
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            approval_level,
        };
        if let Some(outcome) = self.start_build_step(id, stream_id, agent, human_started)? {
            return Ok(outcome);
        }
        let outcome = self.start_intent_session(
            id,
            &stream,
            instructions,
            crate::sessions::LaunchPurpose::Build,
            provider,
            (model, effort, approval_level),
        )?;
        self.end_planning_after_start(id, stream_id);
        Ok(outcome)
    }

    /// Builds an Issue's plan in a new Delivery sub-stream, which takes the
    /// Issue's title (as "BUILD: …"), repository and plan. The Issue keeps
    /// planning. If the build can't start, the sub-stream stays for the person
    /// to start.
    pub(crate) fn start_delivery(
        &self,
        id: ActionId,
        actor: Actor,
        issue_id: StreamId,
        provider: SessionProvider,
        selection: (
            Option<&str>,
            Option<&str>,
            Option<crate::sessions::ApprovalLevel>,
        ),
    ) -> Result<ActionOutcome, CoreError> {
        let issue = db::require_stream(&*self.lock()?, issue_id)?;
        if issue.kind != crate::domain::StreamKind::Issue {
            return Err(CoreError::invalid(
                "Only an Issue builds in a new Delivery sub-stream.",
            ));
        }
        // An Issue nobody has named goes by the first line of its plan.
        let name = if issue.title == crate::domain::UNTITLED_STREAM {
            if issue.intent.trim().is_empty() {
                return Err(CoreError::invalid(
                    "Add a title or context before building.",
                ));
            }
            crate::naming::clean_title(&issue.intent).unwrap_or(issue.title)
        } else {
            issue.title
        };
        // "BUILD: " marks what builds the Issue, cut to fit a title.
        let title: String = format!("BUILD: {name}")
            .chars()
            .take(crate::service::MAX_TITLE_CHARS)
            .collect();
        let ActionOutcome::StreamCreated { stream } = self.create_stream(
            id,
            actor,
            (&title, &issue.intent),
            (issue.repository_id, Some(issue.id)),
            (None, Some(crate::domain::StreamKind::Delivery)),
            false,
        )?
        else {
            return Err(CoreError::invalid("Unexpected create stream result."));
        };
        let (model, effort, approval_level) = selection;
        self.start_stream_work(
            id,
            stream.id,
            provider,
            model,
            effort,
            approval_level,
            matches!(actor, Actor::Human),
        )
    }

    /// The session already started, so a failure here can't fail the action.
    /// The stream stays in Planning, which the person can change themselves.
    pub(crate) fn end_planning_after_start(&self, id: ActionId, stream_id: StreamId) {
        if let Err(error) = self.end_planning(id, stream_id) {
            tracing::warn!(%error, %stream_id, "ending Planning after starting work");
        }
    }

    fn start_intent_session(
        &self,
        id: ActionId,
        stream: &crate::domain::Stream,
        instructions: &str,
        purpose: crate::sessions::LaunchPurpose,
        provider: SessionProvider,
        selection: (
            Option<&str>,
            Option<&str>,
            Option<crate::sessions::ApprovalLevel>,
        ),
    ) -> Result<ActionOutcome, CoreError> {
        let (model, effort, approval_level) = selection;
        let prompt = format!("Work on {}\n\n{instructions}", stream.title);
        self.start_task_session(
            id,
            SessionAction::StreamWork,
            &SessionLaunch {
                provider,
                stream_id: stream.id,
                prompt: &prompt,
                files: &[],
                model,
                effort,
                approval_level,
                task: None,
                execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                preview_setup: false,
                workflow_memory: false,
                purpose,
                spoken: false,
            },
        )
    }

    /// Start work from a linked GitHub issue, using its stored facts for the task.
    pub(crate) fn start_issue_work(
        &self,
        id: ActionId,
        stream_id: StreamId,
        provider: SessionProvider,
        model: Option<&str>,
        effort: Option<&str>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<ActionOutcome, CoreError> {
        let link = {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, stream_id)?;
            crate::stream_workflow::refuse_building_an_issue(
                &stream,
                crate::stream_workflow::StreamWorkflowStage::Implement,
            )?;
            db::links_for_stream(&conn, stream_id)?
                .into_iter()
                .find(|link| {
                    link.role == LinkRole::Origin
                        && matches!(&link.source, LinkedSource::GithubIssue { .. })
                })
                .ok_or_else(|| {
                    CoreError::invalid(
                        "This stream needs a linked GitHub issue to start issue work.",
                    )
                })?
        };
        let agent = crate::workflows::attached::StepAgent {
            provider,
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            approval_level,
        };
        if let Some(outcome) = self.start_build_step(id, stream_id, agent, true)? {
            return Ok(outcome);
        }
        let reference = link.source.reference();
        let prompt = format!(
            "Implement {reference} ({}). Follow the repository instructions, run the relevant checks, and leave your changes uncommitted for review.",
            link.source.url()
        );
        let outcome = self.start_task_session(
            id,
            SessionAction::IssueWork,
            &SessionLaunch {
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model,
                effort,
                approval_level,
                task: None,
                execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                preview_setup: false,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Build,
                spoken: false,
            },
        )?;
        self.end_planning_after_start(id, stream_id);
        Ok(outcome)
    }

    /// Start a session to respond to a specific comment on a linked GitHub issue.
    pub(crate) fn respond_to_issue_comment(
        &self,
        id: ActionId,
        stream_id: StreamId,
        link_id: crate::ids::LinkId,
        comment_id: &str,
        provider: Option<SessionProvider>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<ActionOutcome, CoreError> {
        let (provider, prompt) = {
            let conn = self.lock()?;
            let _stream = db::require_stream(&conn, stream_id)?;
            let provider = match provider {
                Some(provider) => provider,
                None => crate::settings::default_agent(&conn)?,
            };
            let links = db::links_for_stream(&conn, stream_id)?;
            let prompt = links
                .into_iter()
                .find(|link| link.id == link_id)
                .and_then(|link| match link.source {
                    LinkedSource::GithubIssue { issue, snapshot } => snapshot
                        .comments
                        .into_iter()
                        .find(|comment| comment.id.as_deref() == Some(comment_id))
                        .map(|comment| {
                            let author = comment.author.as_deref().unwrap_or("ghost");
                            let mut prompt = format!(
                                "Respond to @{author}'s comment on {}#{}. Draft a reply or make any requested changes locally; don't post to GitHub unless asked.\n\n{}",
                                issue.repo,
                                issue.number,
                                comment.body.trim()
                            );
                            if let Some(url) = &comment.url {
                                let _written = write!(prompt, "\n\nComment: {url}");
                            }
                            prompt
                        }),
                    LinkedSource::LinearIssue { .. } => None,
                })
                .ok_or_else(|| {
                    CoreError::invalid("That issue comment isn't linked to this stream.")
                })?;
            (provider, prompt)
        };
        self.start_session(
            id,
            &SessionLaunch {
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model: None,
                effort: None,
                approval_level,
                task: None,
                execution_policy: crate::sessions::ExecutionPolicy::Ordinary,
                preview_setup: false,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Chat,
                spoken: false,
            },
        )
    }

    pub(crate) fn task_session_reuse(
        &self,
        stream_id: StreamId,
        action: SessionAction,
    ) -> Result<bool, CoreError> {
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        Ok(self.settings()?.session_reuse.iter().any(|preference| {
            preference.repository_id == stream.repository_id && preference.action == action
        }))
    }

    /// Reuse a compatible conversation without changing its original task contract.
    fn start_task_session(
        &self,
        id: ActionId,
        action: SessionAction,
        launch: &SessionLaunch<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        if self.task_session_reuse(launch.stream_id, action)?
            && let Some(session) = self.reusable_task_session(launch)?
            && same_selection(session.task.as_ref(), launch.task.as_ref())
        {
            let updated_task = launch
                .task
                .as_ref()
                .filter(|task| matches!(task, AgentTask::LocalReview { .. }));
            return self.send_follow_up_with_task(
                id,
                session.id,
                launch.prompt,
                launch.files,
                crate::sessions::TurnOptions {
                    approval_level: launch.approval_level,
                    model: launch.model,
                    effort: launch.effort,
                    purpose: crate::sessions::TurnPurpose::Task,
                    spoken: false,
                },
                updated_task,
            );
        }
        self.start_session(id, launch)
    }

    pub(crate) fn reusable_task_session(
        &self,
        launch: &SessionLaunch<'_>,
    ) -> Result<Option<crate::sessions::Session>, CoreError> {
        if launch
            .task
            .as_ref()
            .and_then(AgentTask::result_schema)
            .is_some()
        {
            return Ok(None);
        }
        let conn = self.lock()?;
        let environment = db::environment_for_stream(&conn, launch.stream_id)?;
        let reviewer = match &launch.task {
            Some(AgentTask::LocalReview {
                previous_review_id: Some(id),
                ..
            }) => Some(conn.query_row(
                "SELECT session_id FROM code_reviews WHERE id = ?1",
                [id],
                |row| row.get::<_, SessionId>(0),
            )?),
            _ => None,
        };
        Ok(
            session_store::sessions_for_stream(&conn, launch.stream_id, u32::MAX)?
                .into_iter()
                .find(|session| {
                    reviewer.is_none_or(|id| id == session.id)
                        && session.provider == launch.provider
                        && session.execution_policy == launch.execution_policy
                        && session.ended_at.is_none()
                        && environment
                            .as_ref()
                            .is_some_and(|env| env.id == session.environment_id)
                        && compatible_task(session.task.as_ref(), launch.task.as_ref())
                }),
        )
    }

    /// Add unread local findings and retain the exact turns being handed off.
    pub(crate) fn agent_review_context(
        &self,
        stream_id: StreamId,
        task: &AgentTask,
        prompt: &mut String,
    ) -> Result<Vec<(SessionId, String)>, CoreError> {
        use crate::sessions::{SessionItem, SessionState, store};
        if task.kind() != AgentTaskKind::AddressReview {
            return Ok(Vec::new());
        }
        let number = task.pull_request()?;
        let conn = self.lock()?;
        let mut reviews = Vec::new();
        for session in store::sessions_for_stream(&conn, stream_id, u32::MAX)? {
            if session.state != SessionState::Idle
                || session.ended_at.is_some()
                || crate::readiness::reviewed_pull_request(session.task.as_ref()) != Some(number)
            {
                continue;
            }
            let Some(turn_id) = store::latest_finished_turn(&conn, session.id)? else {
                continue;
            };
            if session.reviewed_turn_id.as_ref() == Some(&turn_id) {
                continue;
            }
            let mut statement = conn.prepare(
                "SELECT turn_id FROM session_turns WHERE session_id = ?1 AND status = 'completed'
                 AND rowid > COALESCE((SELECT rowid FROM session_turns WHERE session_id = ?1 AND turn_id = ?2), 0)
                 AND rowid <= (SELECT rowid FROM session_turns WHERE session_id = ?1 AND turn_id = ?3)",
            )?;
            let turns = statement
                .query_map(
                    rusqlite::params![session.id, session.reviewed_turn_id, turn_id],
                    |row| row.get::<_, String>(0),
                )?
                .collect::<Result<Vec<_>, _>>()?;
            for record in store::items_for_session(&conn, session.id)? {
                if turns.contains(&record.turn_id)
                    && let SessionItem::AgentMessage {
                        text,
                        final_answer: true,
                    } = record.item
                {
                    let _written = write!(
                        prompt,
                        "\n\nLocal review findings from {} (session {}):\n{}",
                        session.provider.name(),
                        session.id,
                        text
                    );
                }
            }
            reviews.push((session.id, turn_id));
        }
        Ok(reviews)
    }

    pub(crate) fn take_agent_reviews(
        &self,
        id: ActionId,
        reviews: Vec<(SessionId, String)>,
    ) -> Result<(), CoreError> {
        if reviews.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        for (session_id, turn_id) in reviews {
            let mut session = crate::sessions::store::require_session(&tx, session_id)?;
            self.record_review(&tx, id, &mut session, turn_id)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Addresses only the review threads a person kept on the stream's pull
    /// request: the address review task, told which threads.
    pub(crate) fn address_pull_request_comments(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        thread_ids: &[String],
        provider: Option<SessionProvider>,
    ) -> Result<ActionOutcome, CoreError> {
        let provider = match provider {
            Some(provider) => provider,
            None => crate::settings::default_agent(&*self.lock()?)?,
        };
        let pull_request = self.open_pull_request(stream_id)?;
        let threads = Self::picked_threads(&pull_request, thread_ids)?;
        let mut kept =
            String::from("\n\nAddress only these review threads, and leave the others alone:");
        for thread in &threads {
            let _written = write!(
                kept,
                "\n- {}{} ({}): {}",
                thread.path.as_deref().unwrap_or("the pull request"),
                thread
                    .line
                    .map_or_else(String::new, |line| format!(":{line}")),
                thread.author.as_deref().unwrap_or("someone"),
                thread.body.trim()
            );
            if let Some(url) = &thread.url {
                let _written = write!(kept, " {url}");
            }
        }
        let unified =
            crate::review_comments::open_by_github_threads(&*self.lock()?, stream_id, thread_ids)?;
        let comment_ids = crate::review_comments::append_address_instructions(&unified, &mut kept)?;
        self.start_agent_task_with(
            id,
            actor,
            stream_id,
            &AgentTask::AddressReview {
                number: pull_request.snapshot.number,
                comment_ids,
            },
            provider,
            &kept,
        )
    }

    /// Starts a task using the recorded pull request snapshot.
    pub(crate) fn start_agent_task(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        task: &AgentTask,
        provider: SessionProvider,
    ) -> Result<ActionOutcome, CoreError> {
        self.start_agent_task_with(id, actor, stream_id, task, provider, "")
    }

    /// Starts a task, with `context` added to its prompt.
    fn start_agent_task_with(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        task: &AgentTask,
        provider: SessionProvider,
        context: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let number = task.pull_request()?;
        let (snapshot, definition, stream) = {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, stream_id)?;
            let definition = if matches!(task, AgentTask::Definition { .. }) {
                crate::tasks::load(&conn)?.definition_for(task)?.clone()
            } else if let Some(shared) = shared_definition_for(&conn, stream_id, task.kind())? {
                shared
            } else {
                crate::tasks::load(&conn)?.definition_for(task)?.clone()
            };
            let snapshot = store::for_stream(&conn, stream_id)?
                .filter(|pull_request| pull_request.snapshot.number == number)
                .map(|pull_request| pull_request.snapshot)
                .ok_or_else(|| {
                    CoreError::invalid(format!("#{number} isn't this stream's pull request."))
                })?;
            (snapshot, definition, stream)
        };
        if matches!(
            task.kind(),
            AgentTaskKind::MergeBaseBranch | AgentTaskKind::RebaseBranch
        ) && snapshot.state != crate::pulls::PullRequestState::Open
        {
            return Err(CoreError::invalid("This pull request is no longer open."));
        }
        let execution_policy = definition.execution_policy.clone();
        let mut prompt = crate::tasks::resolve(&definition, &stream, Some(&snapshot))?;
        if prompt.is_empty() {
            return Err(CoreError::invalid(
                "This task's prompt is empty after binding context.",
            ));
        }
        prompt.push_str(context);
        let reviews = self.agent_review_context(stream_id, task, &mut prompt)?;
        let retired = db::environment_for_stream(&*self.lock()?, stream_id)?
            .is_some_and(|environment| environment.state == EnvironmentState::Retired);
        if retired {
            let _recreated = self.dispatch(actor, Action::RecreateEnvironment { stream_id })?;
        }
        if task.kind() == AgentTaskKind::ReviewPullRequest {
            self.prepare_pr_review(id, stream_id, &snapshot)?;
        }
        let task = AgentTask::Definition {
            number,
            definition_id: definition.id,
            purpose: task.kind(),
            snapshot: Some(Box::new(crate::tasks::TaskSnapshot {
                definition,
                prompt: prompt.clone(),
            })),
            comment_ids: task.address_comment_ids().to_vec(),
        };
        let action = task
            .kind()
            .session_action()
            .filter(|action| *action != SessionAction::LocalReview)
            .ok_or_else(|| CoreError::invalid("This task needs its dedicated launch action."))?;
        let outcome = self.start_task_session(
            id,
            action,
            &SessionLaunch {
                approval_level: None,
                provider,
                stream_id,
                prompt: &prompt,
                files: &[],
                model: None,
                effort: None,
                task: Some(task),
                execution_policy,
                preview_setup: false,
                workflow_memory: false,
                purpose: crate::sessions::LaunchPurpose::Chat,
                spoken: false,
            },
        )?;
        self.take_agent_reviews(id, reviews)?;
        Ok(outcome)
    }
}

// Reviews keep their own context. Work actions can continue an implementation
// session, including a manual build. Other workflow steps keep their own sessions.
fn compatible_task(previous: Option<&AgentTask>, next: Option<&AgentTask>) -> bool {
    if previous.and_then(AgentTask::result_schema).is_some() {
        return false;
    }
    let review = |task: &AgentTask| {
        matches!(
            task.kind(),
            AgentTaskKind::LocalReview | AgentTaskKind::ReviewPullRequest
        )
    };
    if next.is_some_and(review) {
        return previous.is_some_and(|previous| {
            next.is_some_and(|next| {
                previous.kind() == next.kind()
                    && previous.pull_request().ok() == next.pull_request().ok()
            })
        });
    }
    match previous {
        Some(AgentTask::AutomationTask {
            person_started_build,
            ..
        }) => *person_started_build,
        _ => previous
            .is_none_or(|task| !review(task) && task.kind() != AgentTaskKind::AutomationTask),
    }
}

/// A session reused here keeps its original task, and each turn's addressing
/// round takes its comments from that task. So a launch can only reuse a
/// session that selected the same comments, or none when it selects none:
/// otherwise planning or building would inherit an earlier addressing scope.
/// (The workflow runner installs the new task when it reuses a session, so it
/// needs no such check.)
fn same_selection(previous: Option<&AgentTask>, next: Option<&AgentTask>) -> bool {
    previous.map_or(&[][..], AgentTask::address_comment_ids)
        == next.map_or(&[][..], AgentTask::address_comment_ids)
}

fn shared_definition_for(
    conn: &rusqlite::Connection,
    stream_id: StreamId,
    kind: AgentTaskKind,
) -> Result<Option<crate::tasks::TaskDefinition>, CoreError> {
    if let Some(run) = crate::workflows::attached::active(conn, stream_id)?
        && let Some(node) = find_workflow_node_for_kind(&run.definition, kind)
    {
        return definition_from_workflow_node(conn, node).map(Some);
    }
    let enabled = crate::workflows::store::all(conn)?
        .into_iter()
        .filter(|workflow| workflow.state == crate::workflows::WorkflowState::Enabled);
    for workflow in enabled {
        if let Some(node) = find_workflow_node_for_kind(&workflow.definition, kind) {
            return definition_from_workflow_node(conn, node).map(Some);
        }
    }
    Ok(None)
}

fn find_workflow_node_for_kind(
    definition: &crate::workflows::WorkflowDefinition,
    kind: AgentTaskKind,
) -> Option<&crate::workflows::WorkflowNode> {
    let matches_kind = |node: &&crate::workflows::WorkflowNode| {
        matches!(
            &node.body,
            crate::workflows::NodeBody::AgentTask { purpose: Some(purpose), .. }
                if *purpose == kind
        )
    };
    let preferred = |node: &&crate::workflows::WorkflowNode| {
        matches_kind(node)
            && !(kind == AgentTaskKind::ReviewPullRequest
                && node.label.to_ascii_lowercase().contains("re-review"))
    };
    definition
        .attached
        .iter()
        .flat_map(|attached| attached.state_actions.iter().map(|rule| &rule.node))
        .chain(definition.nodes.iter())
        .find(preferred)
        .or_else(|| definition.all_nodes().find(matches_kind))
}

fn definition_from_workflow_node(
    conn: &rusqlite::Connection,
    node: &crate::workflows::WorkflowNode,
) -> Result<crate::tasks::TaskDefinition, CoreError> {
    if let Some(link) = &node.shared
        && let Some(shared) = crate::workflows::shared_nodes::load(conn, link.node_id)?
    {
        return definition_from_settings(
            &shared.settings.name,
            &shared.settings.instructions,
            shared.settings.prompt.as_ref(),
            shared.settings.result_schema.as_deref(),
            &shared.settings.execution_policy,
        );
    }
    let crate::workflows::NodeBody::AgentTask {
        instructions,
        prompt,
        result_schema,
        execution_policy,
        ..
    } = &node.body
    else {
        return Err(CoreError::invalid("This step is not an agent task."));
    };
    definition_from_settings(
        &node.label,
        instructions,
        prompt.as_ref(),
        result_schema.as_deref(),
        execution_policy,
    )
}

fn definition_from_settings(
    name: &str,
    instructions: &str,
    prompt: Option<&PromptSettings>,
    result_schema: Option<&str>,
    execution_policy: &crate::sessions::ExecutionPolicy,
) -> Result<crate::tasks::TaskDefinition, CoreError> {
    if let Some(prompt) = prompt {
        return Ok(prompt.snapshot_definition(name, instructions, execution_policy));
    }
    let parameters: Vec<crate::tasks::TaskParameter> = crate::tasks::TaskParameter::ALL
        .into_iter()
        .filter(|parameter| instructions.contains(&format!("{{{{{}}}}}", parameter.as_str())))
        .collect();
    Ok(crate::tasks::TaskDefinition {
        id: crate::ids::TaskDefinitionId::generate(),
        revision: 1,
        name: name.to_owned(),
        template: instructions.to_owned(),
        plain_text: parameters.is_empty(),
        parameters,
        result_schema: result_schema.map(serde_json::from_str).transpose()?,
        execution_policy: execution_policy.clone(),
    })
}
