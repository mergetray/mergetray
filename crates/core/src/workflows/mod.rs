//! Workflows: one trigger, a typed graph of steps, and one or more ends.
//!
//! The core owns the definition. A run is a durable
//! cursor over this graph with a variable bag, working in one stream. Positions
//! are presentation and aren't part of the definition, so the graph stays the
//! one truth.
//!
//! A definition may be saved incomplete while a person draws it. `validate`
//! says what's left to fix, and only a workflow with nothing left can be
//! enabled.

pub(crate) mod actions;
pub mod attached;
mod attached_view;
pub(crate) mod automation;
pub(crate) mod exchange;
pub(crate) use attached_view::actions_for_rule as attached_actions_for_rule;
pub(crate) use attached_view::view as attached_view;
pub use attached_view::{
    AttachedWorkflowSummary, AttachedWorkflowView, HandoffStep, StreamActionSource,
    StreamWorkflowAction, WorkflowChoice,
};
pub(crate) mod helpers;
mod review_facts;
pub(crate) mod runner;
pub(crate) mod schedule;
mod scheduling;
pub use runner::SchedulerHealth;
pub use scheduling::*;
mod conditions;
mod control;
mod limit;
pub(crate) mod memory;
pub(crate) mod person;
pub(crate) mod runs;
pub(crate) mod shared_nodes;
pub(crate) mod store;
mod stream_run;
pub(crate) mod template;
mod validate;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::text_enum;
use crate::ids::{RepositoryId, StreamId, TaskDefinitionId, TriggerId, WorkflowId};
use crate::readiness::RuleId;
use crate::sessions::ExecutionPolicy;
use crate::time::Timestamp;

pub use shared_nodes::{
    NodeSetting, SharedNode, SharedNodeSettings, SharedNodeUse, SharedNodeView, SharedUse,
};
pub use validate::validate;

/// What starts a run. One per workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WorkflowTriggerSource {
    Schedule {
        schedule: Schedule,
        time_zone: String,
    },
    PrCondition {
        rule: RuleId,
    },
    PullRequestMerged,
    MergeQueueRejected,
    Webhook {
        trigger_id: Option<TriggerId>,
    },
    Manual,
    /// A stream button, offered only while its readiness rule holds.
    PersonStarted {
        rule: RuleId,
    },
}

/// What a wait step waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WaitUntil {
    Duration { minutes: u32 },
    PrCondition { rule: RuleId },
    Webhook { trigger_id: Option<TriggerId> },
}

text_enum!(
    /// How a branch condition compares its variable.
    ConditionOperator {
        Equals => "equals",
        NotEquals => "not_equals",
        IsSet => "is_set",
        IsNotSet => "is_not_set",
        Contains => "contains",
    }
);

/// One way out of a branch. Its `id` is the port's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BranchCondition {
    pub id: String,
    pub label: String,
    pub variable: String,
    pub operator: ConditionOperator,
    pub value: String,
}

text_enum!(
    /// The closed set of things a run may do without an agent.
    DirectActionKind {
        MarkStreamDone => "mark_stream_done",
        RetireWorktree => "retire_worktree",
        CommentOnPullRequest => "comment_on_pull_request",
        RequestReview => "request_review",
    }
);

text_enum!(
    /// How a run finished.
    EndOutcome {
        Succeeded => "succeeded",
        Attention => "attention",
        Failed => "failed",
    }
);

/// What a routine's end step hands off to, if anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WorkflowHandoff {
    /// Attach the stream's repository default workflow.
    RepositoryDefault,
    /// Attach a specific stream workflow, optionally starting at one of its steps.
    Workflow {
        workflow_id: WorkflowId,
        /// The step to start at; `None` chooses from the stream's stage.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        node_id: Option<String>,
    },
}

/// A human answer and the stable id of its output port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewChoice {
    pub id: String,
    pub label: String,
}

text_enum!(
    /// A fact a check can look at. What each means is the core's to decide.
    WorkflowFact {
        ReviewClean => "review_clean",
        FindingsOpen => "findings_open",
        CommentsOpen => "comments_open",
        ChangesRequested => "changes_requested",
        ChecksFailing => "checks_failing",
        Conflicts => "conflicts",
    }
);

/// One way out of a check, followed if its fact is the most urgent that holds.
/// Its `id` is the port's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FactCheck {
    pub id: String,
    pub label: String,
    pub fact: WorkflowFact,
}

text_enum!(
    /// What an attached workflow waits for a person to do. The pull request
    /// itself shows when it's done.
    PersonTask {
        OpenPullRequest => "open_pull_request",
        /// Merge it, or hand its comments, checks and conflicts to an agent.
        RespondToPullRequest => "respond_to_pull_request",
        UpdatePullRequest => "update_pull_request",
    }
);

/// What a step does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum NodeBody {
    Trigger {
        source: WorkflowTriggerSource,
        bindings: Vec<String>,
    },
    AgentTask {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        prompt: Option<crate::prompts::PromptSettings>,
        task_definition_id: Option<TaskDefinitionId>,
        /// The obligation this task handles; separate from its editable prompt.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        purpose: Option<crate::prompts::AgentTaskKind>,
        instructions: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider: Option<crate::sessions::SessionProvider>,
        /// Automatic runs can continue the latest session. Person-started runs
        /// reuse a compatible session; None follows Task sessions settings.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        continue_session: Option<bool>,
        /// Run in the session from this step in the same workflow (including
        /// itself on a later round, or Planning for the stream's latest
        /// planning session). Falls back to a fresh session if none is usable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        session_from: Option<String>,
        execution_policy: ExecutionPolicy,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        approval_level: Option<crate::sessions::ApprovalLevel>,
        model: Option<String>,
        /// A reasoning effort the model supports; `None` uses its default.
        effort: Option<String>,
        /// JSON schema text for a structured result; its top-level keys become variables.
        result_schema: Option<String>,
        /// Variables this step provides to later steps.
        outputs: Vec<String>,
    },
    DirectAction {
        action: DirectActionKind,
    },
    Wait {
        until: WaitUntil,
    },
    Branch {
        conditions: Vec<BranchCondition>,
    },
    HumanReview {
        question: String,
        choices: Vec<ReviewChoice>,
        answer_variable: Option<String>,
    },
    /// Where an attached workflow waits while a person plans, across any
    /// number of sessions.
    Planning,
    Check {
        checks: Vec<FactCheck>,
    },
    YourTurn {
        task: PersonTask,
    },
    End {
        outcome: EndOutcome,
        resolve_stream: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        handoff: Option<WorkflowHandoff>,
    },
}

/// A step. Its id is unique within the workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowNode {
    pub id: String,
    pub label: String,
    /// Maximum executions of this step per run, including the first. None is unlimited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub max_iterations: Option<u32>,
    /// The shared node it uses. Its settings are filled in from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub shared: Option<SharedUse>,
    pub body: NodeBody,
}

/// One edge per output port: a port leads to exactly one next step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowEdge {
    pub id: String,
    pub from: String,
    pub port: String,
    pub to: String,
}

/// Where every run works. A run owns one stream for its whole life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WorkflowTarget {
    NewStream,
    TriggerStream,
    Stream { stream_id: StreamId },
}

/// Where a step sits in an attached workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachedNode {
    pub stage: crate::stream_workflow::WorkflowStage,
    /// Where a run starts when the stream is in this stage. One per stage.
    pub starts_stage: bool,
    /// Whether it starts on its own, rather than when a person starts it.
    pub automatic: bool,
    /// Only makes sense while there are changes the pull request doesn't have.
    /// Once it has them all, a waiting run goes back to the stage's start.
    #[serde(default)]
    pub while_changed: bool,
    /// How long an automatic agent step may run. `None` is two hours.
    #[serde(default)]
    pub time_limit_minutes: Option<u32>,
}

/// When a connection that loops back stops, and where it goes then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoopLimit {
    pub max_rounds: u32,
    pub stop_without_progress: bool,
    /// The step it goes to. `None` asks a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub on_stop: Option<String>,
}

text_enum!(
    /// Which streams in a repository receive a default attached workflow.
    #[derive(Default)]
    RepositoryWorkflowKind {
        #[default]
        OwnStreams => "own_streams",
        TeammatePullRequests => "teammate_pull_requests",
    }
);

/// Stream and pull request states a workflow's State → Action rules can match.
pub const STATE_ACTION_RULES: [RuleId; 15] = [
    RuleId::PrConflicts,
    RuleId::PrChecksFailing,
    RuleId::PrChangesRequested,
    RuleId::PrReviewCommentsOpen,
    RuleId::PrMergeQueueRejected,
    RuleId::PrAgentReviewNeeded,
    RuleId::PrAgentReReviewNeeded,
    RuleId::PrBranchUpdateAvailable,
    RuleId::PrReviewRequestedFromYou,
    RuleId::PrChangedSinceYourReview,
    RuleId::PrReviewAvailable,
    RuleId::PrReReviewAvailable,
    RuleId::LocalCommentsOpen,
    RuleId::LocalReviewAvailable,
    RuleId::LocalReReviewAvailable,
];

/// Plain label for a state-action rule's condition.
pub(crate) fn state_action_label(rule: RuleId) -> &'static str {
    const LABELS: &[(RuleId, &str)] = &[
        (RuleId::PrConflicts, "Merge conflicts"),
        (RuleId::PrChecksFailing, "Checks failing"),
        (RuleId::PrChangesRequested, "Changes requested"),
        (RuleId::PrReviewCommentsOpen, "Review comments open"),
        (RuleId::PrMergeQueueRejected, "Merge queue rejected"),
        (RuleId::PrAgentReviewNeeded, "PR agent review needed"),
        (RuleId::PrAgentReReviewNeeded, "PR agent re-review needed"),
        (RuleId::PrBranchUpdateAvailable, "Branch update available"),
        (
            RuleId::PrReviewRequestedFromYou,
            "Review requested from you",
        ),
        (
            RuleId::PrChangedSinceYourReview,
            "PR changed since your review",
        ),
        (RuleId::PrReviewAvailable, "PR ready for review"),
        (RuleId::PrReReviewAvailable, "PR ready for re-review"),
        (RuleId::LocalCommentsOpen, "Local comments open"),
        (RuleId::LocalReviewAvailable, "Local review available"),
        (RuleId::LocalReReviewAvailable, "Local re-review available"),
    ];
    LABELS
        .iter()
        .find_map(|(candidate, label)| (*candidate == rule).then_some(*label))
        .unwrap_or("State matched")
}

/// One reactive rule on an attached stream workflow: when `state` holds on the
/// stream, offer (or automatically run) `node`, optionally handing off to a
/// Flow step afterward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StateActionRule {
    pub id: String,
    pub state: RuleId,
    /// Whether this rule runs automatically when its state holds, or waits for a person.
    pub automatic: bool,
    /// Optional Flow step to enter after this action succeeds; `None` stays in place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub then_node: Option<String>,
    /// How long an automatic run of this action may run. `None` is two hours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub time_limit_minutes: Option<u32>,
    /// The agent step to run. Supports `shared: Some(...)` links like Flow steps.
    pub node: WorkflowNode,
}

/// What makes a workflow one that's attached to a stream. It starts when it's
/// attached, so it has no trigger. It may have a Flow canvas, State → Action
/// rules, or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachedWorkflow {
    /// Entry step of the Flow canvas; `None` for a pure state→action workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub start: Option<String>,
    /// Each Flow step's place, by its id.
    #[serde(default)]
    pub nodes: std::collections::BTreeMap<String, AttachedNode>,
    /// Limits on connections that loop back, by edge id.
    #[serde(default)]
    pub loops: std::collections::BTreeMap<String, LoopLimit>,
    /// Ordered state → action rules attached to this workflow.
    #[serde(default)]
    pub state_actions: Vec<StateActionRule>,
}

/// What a workflow does: its graph, and where runs work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowDefinition {
    pub id: WorkflowId,
    pub name: String,
    #[serde(
        default,
        alias = "repositoryId",
        deserialize_with = "deserialize_repositories"
    )]
    #[ts(as = "Vec<RepositoryId>")]
    pub repository_ids: Vec<RepositoryId>,
    pub target: WorkflowTarget,
    #[serde(default)]
    pub failure_policy: WorkflowFailurePolicy,
    #[serde(default = "memory_enabled_by_default")]
    pub memory_enabled: bool,
    #[serde(default)]
    pub requires_review: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overall_duration_minutes: Option<u32>,
    /// Set for a workflow attached to streams; other workflows have a trigger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub attached: Option<AttachedWorkflow>,
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
}

text_enum!(
    /// Where a workflow is in its life. Archived is the end of it.
    WorkflowState {
        Draft => "draft",
        Enabled => "enabled",
        Paused => "paused",
        Archived => "archived",
    }
);

text_enum!(#[derive(Default)] WorkflowFailurePolicy {
    #[default] PauseAfterFailures => "pause_after_failures",
    KeepEnabled => "keep_enabled",
    RetryUntilDeadline => "retry_until_deadline",
});

/// A saved workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Workflow {
    pub definition: WorkflowDefinition,
    pub revision: u32,
    pub state: WorkflowState,
    pub state_reason: Option<String>,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const fn memory_enabled_by_default() -> bool {
    true
}

fn deserialize_repositories<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<RepositoryId>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repositories {
        Multiple(Vec<RepositoryId>),
        Legacy(Option<RepositoryId>),
    }
    Ok(match Repositories::deserialize(deserializer)? {
        Repositories::Multiple(ids) => ids,
        Repositories::Legacy(id) => id.into_iter().collect(),
    })
}

impl WorkflowDefinition {
    pub(crate) fn single_repository(&self) -> Option<RepositoryId> {
        match self.repository_ids.as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn matches_repository(&self, id: Option<RepositoryId>) -> bool {
        self.repository_ids.is_empty() || id.is_some_and(|id| self.repository_ids.contains(&id))
    }

    /// Every step in the workflow: Flow nodes plus any attached state-action nodes.
    pub(crate) fn all_nodes(&self) -> impl Iterator<Item = &WorkflowNode> {
        self.nodes.iter().chain(
            self.attached
                .iter()
                .flat_map(|attached| attached.state_actions.iter().map(|rule| &rule.node)),
        )
    }

    /// Mutable iterator over Flow nodes and attached state-action nodes.
    pub(crate) fn all_nodes_mut(&mut self) -> impl Iterator<Item = &mut WorkflowNode> {
        let state_nodes = self
            .attached
            .iter_mut()
            .flat_map(|attached| attached.state_actions.iter_mut().map(|rule| &mut rule.node));
        self.nodes.iter_mut().chain(state_nodes)
    }

    pub(crate) fn uses_full_access(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<bool, crate::error::CoreError> {
        self.uses_full_access_for_provider(conn, None)
    }

    /// Whether any agent step in this definition uses Full access (explicitly or
    /// through Settings defaults). When `run_provider` is `Some`, steps without
    /// a pinned provider are checked against that provider instead of all four.
    pub(crate) fn uses_full_access_for_provider(
        &self,
        conn: &rusqlite::Connection,
        run_provider: Option<crate::sessions::SessionProvider>,
    ) -> Result<bool, crate::error::CoreError> {
        let tasks = crate::tasks::load(conn)?.definitions;
        self.uses_full_access_for_provider_with_tasks(conn, run_provider, &tasks)
    }

    /// Same as [`Self::uses_full_access_for_provider`], resolving referenced task
    /// definitions from `tasks` (e.g. a saved run's admitted task snapshots).
    pub(crate) fn uses_full_access_for_provider_with_tasks(
        &self,
        conn: &rusqlite::Connection,
        run_provider: Option<crate::sessions::SessionProvider>,
        tasks: &[crate::tasks::TaskDefinition],
    ) -> Result<bool, crate::error::CoreError> {
        use crate::sessions::SessionProvider;

        let allow_automatic_full_access = crate::settings::allow_automatic_full_access(conn)?;
        let all_providers = [
            SessionProvider::Codex,
            SessionProvider::ClaudeCode,
            SessionProvider::Pi,
            SessionProvider::Antigravity,
        ];
        for node in self.all_nodes() {
            let NodeBody::AgentTask {
                provider,
                execution_policy,
                approval_level,
                task_definition_id,
                prompt,
                ..
            } = &node.body
            else {
                continue;
            };
            if approval_level.is_some_and(crate::sessions::ApprovalLevel::is_full_access) {
                return Ok(true);
            }
            let effective_policy = if prompt.is_some() {
                execution_policy
            } else {
                tasks
                    .iter()
                    .find(|task| Some(task.id) == *task_definition_id)
                    .map_or(execution_policy, |task| &task.execution_policy)
            };
            let candidates: &[SessionProvider] = match provider.as_ref().or(run_provider.as_ref()) {
                Some(provider) => std::slice::from_ref(provider),
                None => &all_providers,
            };
            for &candidate in candidates {
                let default_approval = crate::settings::default_approval_level(conn, candidate)?;
                if crate::sessions::ApprovalLevel::resolve_for_step(
                    *approval_level,
                    default_approval,
                    candidate,
                    effective_policy,
                    allow_automatic_full_access,
                )
                .is_some_and(crate::sessions::ApprovalLevel::is_full_access)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(crate) fn person_started(&self) -> bool {
        self.nodes.iter().any(|node| {
            matches!(
                node.body,
                NodeBody::Trigger {
                    source: WorkflowTriggerSource::PersonStarted { .. },
                    ..
                }
            )
        })
    }

    pub(crate) fn binds_trigger_variables(&self) -> bool {
        self.nodes.iter().any(|node| {
            matches!(
                node.body,
                NodeBody::Trigger {
                    source: WorkflowTriggerSource::Webhook { .. },
                    ..
                }
            )
        })
    }

    /// The steps `from` can lead to: where its connections go, and where they
    /// go when their limits stop them.
    pub(crate) fn next_steps<'a>(
        &'a self,
        from: &'a str,
    ) -> impl Iterator<Item = (&'a WorkflowEdge, &'a str)> {
        self.edges
            .iter()
            .filter(move |edge| edge.from == from)
            .flat_map(|edge| {
                let on_stop = self
                    .attached
                    .as_ref()
                    .and_then(|attached| attached.loops.get(&edge.id))
                    .and_then(|limit| limit.on_stop.as_deref());
                std::iter::once(edge.to.as_str())
                    .chain(on_stop)
                    .map(move |to| (edge, to))
            })
    }

    pub(crate) fn uses_task(&self, id: TaskDefinitionId) -> bool {
        self.nodes.iter().any(|node| matches!(node.body, NodeBody::AgentTask { task_definition_id: Some(task_id), .. } if task_id == id))
    }

    /// Whether a step starts on or waits for this trigger.
    pub(crate) fn uses_trigger(&self, id: TriggerId) -> bool {
        self.nodes.iter().any(|node| match node.body {
            NodeBody::Trigger {
                source: WorkflowTriggerSource::Webhook { trigger_id },
                ..
            }
            | NodeBody::Wait {
                until: WaitUntil::Webhook { trigger_id },
            } => trigger_id == Some(id),
            NodeBody::Trigger { .. }
            | NodeBody::AgentTask { .. }
            | NodeBody::DirectAction { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::Check { .. }
            | NodeBody::YourTurn { .. }
            | NodeBody::End { .. } => false,
        })
    }
}

/// Something that stops a definition from being runnable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowProblem {
    /// `None` for problems with the workflow as a whole.
    pub node_id: Option<String>,
    pub message: String,
}

/// A saved workflow and what's left to fix before it could run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowView {
    pub workflow: Workflow,
    pub problems: Vec<WorkflowProblem>,
    pub runs: Vec<WorkflowRun>,
    pub next_due_at: Option<Timestamp>,
    pub health: SchedulerHealth,
    pub attention_count: u32,
    pub memory: Vec<WorkflowMemory>,
}

text_enum!(WorkflowRunStatus {
    Queued => "queued",
    Preparing => "preparing",
    Running => "running",
    Waiting => "waiting",
    Review => "review",
    Succeeded => "succeeded",
    Attention => "attention",
    Failed => "failed",
    Interrupted => "interrupted",
    Cancelled => "cancelled",
    Skipped => "skipped",
});

text_enum!(WorkflowStepStatus {
    Running => "running",
    Succeeded => "succeeded",
    Failed => "failed",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowStep {
    pub node_id: String,
    pub status: WorkflowStepStatus,
    pub session_id: Option<crate::ids::SessionId>,
    pub turn_id: Option<String>,
    /// The session's latest turn before this step started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_turn_id: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub detail: Option<String>,
}

/// The admitted graph and tasks stay fixed while the definition is edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowRun {
    pub id: crate::ids::WorkflowRunId,
    pub workflow_id: WorkflowId,
    pub revision: u32,
    pub definition: WorkflowDefinition,
    pub tasks: Vec<crate::tasks::TaskDefinition>,
    #[serde(default = "crate::sessions::codex_provider")]
    pub provider: crate::sessions::SessionProvider,
    pub status: WorkflowRunStatus,
    #[serde(default = "legacy_trigger")]
    pub trigger: RunTrigger,
    #[serde(default)]
    pub retry_of: Option<crate::ids::WorkflowRunId>,
    pub cursor: String,
    /// Immutable admitted inputs. Absent on runs saved before input snapshots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_variables: Option<std::collections::BTreeMap<String, serde_json::Value>>,
    pub variables: std::collections::BTreeMap<String, serde_json::Value>,
    pub stream_id: Option<StreamId>,
    #[serde(default)]
    pub repository_id: Option<RepositoryId>,
    pub triggering_event: Option<crate::events::Event>,
    pub scheduled_for: Option<Timestamp>,
    pub queued_at: Timestamp,
    /// The bounded period this admission belongs to; draft tests have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_started_at: Option<Timestamp>,
    pub finished_at: Option<Timestamp>,
    pub detail: Option<String>,
    pub steps: Vec<WorkflowStep>,
    #[serde(default)]
    pub stop_requested: Option<StopRequest>,
    #[serde(default)]
    pub condition_key: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub wait_event_cursor: Option<i64>,
    #[serde(default)]
    pub result: Option<String>,
    #[serde(default)]
    pub needs_attention: bool,
    #[serde(default)]
    pub reviewed_at: Option<Timestamp>,
    /// Set on runs started or retried by an agent so later step launches cannot
    /// escalate to Full access even if Settings change after admission.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(skip)]
    pub(crate) forbid_full_access: bool,
    /// Calling agent's stream when an agent started or retried this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(skip)]
    pub(crate) started_by_stream_id: Option<StreamId>,
    /// All run IDs queued together by a multi-repository manual start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(skip)]
    pub(crate) batch_run_ids: Vec<crate::ids::WorkflowRunId>,
}

impl WorkflowRun {
    pub(crate) fn repository(&self) -> Option<RepositoryId> {
        self.repository_id
            .or_else(|| self.definition.single_repository())
    }

    pub(crate) fn uses_full_access(
        &self,
        conn: &rusqlite::Connection,
    ) -> Result<bool, crate::error::CoreError> {
        self.definition.uses_full_access_for_provider_with_tasks(
            conn,
            Some(self.provider),
            &self.tasks,
        )
    }
}

/// A run's short note for later runs of the same workflow in its repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowMemory {
    pub run_id: crate::ids::WorkflowRunId,
    pub repository_id: Option<RepositoryId>,
    pub recorded_at: Timestamp,
    pub did: String,
    pub takeaway: String,
    pub learned: String,
    pub next_step: Option<String>,
}

// Runs saved before explicit manual admission were all trigger-driven.
fn legacy_trigger() -> RunTrigger {
    RunTrigger::Scheduled
}
