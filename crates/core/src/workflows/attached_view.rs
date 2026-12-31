//! What a stream shows about its attached workflow: what's happening, what
//! can come next, where it next stops for a person, what it could use
//! instead, and the single ordered list of active actions shared by the
//! stream header and Workflow tab.

use std::collections::{HashSet, VecDeque};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use super::attached::{
    self, StreamRun, StreamRunChoice, StreamRunState, StreamStepStatus, has_flow, missing_stage,
    place, starting_node,
};
use super::{
    NodeBody, PersonTask, RepositoryWorkflowKind, Workflow, WorkflowDefinition, WorkflowHandoff,
    WorkflowNode, WorkflowState, state_action_label, store,
};
use crate::actions::{Action, ActionOutcome};
use crate::db;
use crate::domain::Stream;
use crate::error::CoreError;
use crate::ids::{ActionId, RepositoryId, WorkflowId};
use crate::prompts::AgentTaskKind;
use crate::pulls::{PullRequest, PullRequestState};
use crate::queries::{SessionSummary, StreamSummary};
use crate::readiness::{CallToAction, ReadinessCategory, RuleId};
use crate::service::Core;
use crate::sessions::{SessionProvider, SessionState};
use crate::stream_workflow::{WorkflowSessionActivity, WorkflowStage};

/// The shipped Manual workflow, which repositories start with for own streams.
fn manual() -> WorkflowId {
    WorkflowId::from_uuid(Uuid::from_u128(0x7002_8000_0000_0000_0001))
}

/// The shipped Teammate PR workflow, which repositories start with for teammate PRs.
fn teammate_pr() -> WorkflowId {
    WorkflowId::from_uuid(Uuid::from_u128(0x7002_8000_0000_0000_0003))
}

fn is_shipped(id: WorkflowId) -> bool {
    id == manual()
        || id == WorkflowId::from_uuid(Uuid::from_u128(0x7002_8000_0000_0000_0002))
        || id == teammate_pr()
}

/// Where an active stream action came from, so the Workflow tab and stream
/// header can explain why it is offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum StreamActionSource {
    /// Live runtime interrupt: approval, question, or stopping active work.
    Interrupt,
    /// Current step on the attached workflow's Flow canvas.
    FlowStep { node_id: String },
    /// A matching State → Action rule from the attached workflow.
    StateAction {
        rule_id: String,
        state: RuleId,
        state_label: String,
        automatic: bool,
    },
    /// The stream's own next step, which its workflow has no action for.
    NextStep { rule: RuleId },
}

/// One active action for a stream, consumed identically by the stream header
/// (top 1–2 + overflow) and the Workflow tab (full list).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamWorkflowAction {
    pub id: String,
    pub label: String,
    pub source: StreamActionSource,
    pub action: CallToAction,
    pub primary: bool,
    pub unavailable: Option<String>,
    pub provider: Option<SessionProvider>,
    /// What taking it can't undo, to confirm first.
    pub caution: Option<String>,
}

/// A workflow this stream could use.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowChoice {
    pub workflow_id: WorkflowId,
    pub name: String,
    /// Every step where it normally waits for a person, in order.
    pub stops: Vec<String>,
    /// Why this stream can't switch to it now.
    pub unavailable: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachedWorkflowView {
    /// The stream's current run, or its last one if it has finished.
    pub run: Option<StreamRun>,
    /// A person has turned on a newer version than this run uses.
    pub newer_version: bool,
    /// The current step, or the end step once it has finished. `None` without a cursor.
    pub now: Option<String>,
    /// Where it could next stop for a person after the current step.
    pub stops_next: Vec<String>,
    pub choices: Vec<WorkflowChoice>,
    /// What new own streams in this repository get.
    pub default_workflow: WorkflowId,
    /// What teammate PR streams in this repository get.
    pub default_review_workflow: WorkflowId,
    /// What Take over switches to.
    pub manual_workflow: WorkflowId,
    /// The Build it action when the active run is at Planning.
    pub build_action: Option<Action>,
    pub review_suggestion: Option<Action>,
    /// The single ordered list of active actions for this stream: live
    /// runtime interrupts first, then the workflow's current step and all
    /// matching State → Action rules in list order. When the stream needs
    /// you, the button for the step its header names leads.
    pub actions: Vec<StreamWorkflowAction>,
}

fn find<'a>(definition: &'a WorkflowDefinition, id: &str) -> Option<&'a WorkflowNode> {
    definition.nodes.iter().find(|node| node.id == id)
}

/// A step in an approved stream workflow that a routine can hand off to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HandoffStep {
    pub id: String,
    pub label: String,
}

/// A workflow you can attach to a stream, as the Automate page shows it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachedWorkflowSummary {
    /// As last saved, which might not be turned on yet.
    pub definition: WorkflowDefinition,
    pub revision: u32,
    /// The revision new streams get. `None` until a person turns one on.
    pub approved_revision: Option<u32>,
    /// It came with MergeTray.
    pub shipped: bool,
    /// Every step where it normally waits for a person, in order.
    pub stops: Vec<String>,
    /// Number of State → Action rules configured on this workflow.
    pub state_action_count: u32,
    /// Selectable steps in the approved revision that a routine can hand off to.
    pub handoff_steps: Vec<HandoffStep>,
    /// Streams using it now, including older versions.
    pub active_streams: u32,
    /// Repositories whose new own streams get it.
    pub default_for: Vec<RepositoryId>,
    /// Repositories whose teammate PR streams get it.
    pub review_default_for: Vec<RepositoryId>,
    /// Names of workflows whose end hands off to it.
    pub handoff_from: Vec<String>,
    /// Repositories that can choose the approved revision as their default.
    pub available_for: Vec<RepositoryId>,
}

/// Whether a run normally waits for a person here.
fn stops_here(definition: &WorkflowDefinition, node: &WorkflowNode) -> bool {
    !matches!(node.body, NodeBody::End { .. })
        && place(definition, &node.id).is_some_and(|place| !place.automatic)
}

fn following<'a>(definition: &'a WorkflowDefinition, id: &str) -> Vec<&'a WorkflowNode> {
    definition
        .next_steps(id)
        .filter(|(edge, _)| edge.port != "failed")
        .filter_map(|(_, to)| find(definition, to))
        .collect()
}

fn push_new(labels: &mut Vec<String>, label: &str) {
    if !labels.iter().any(|existing| existing == label) {
        labels.push(label.to_owned());
    }
}

/// Finds the first step on each path from `from` that waits for a person.
fn first_stops_after(definition: &WorkflowDefinition, from: &str) -> Vec<String> {
    let mut labels = Vec::new();
    let mut seen = HashSet::new();
    let mut queue: VecDeque<_> = following(definition, from).into();
    while let Some(node) = queue.pop_front() {
        if stops_here(definition, node) {
            push_new(&mut labels, &node.label);
        } else if seen.insert(node.id.as_str()) {
            queue.extend(following(definition, &node.id));
        }
    }
    labels
}

fn stops(definition: &WorkflowDefinition) -> Vec<String> {
    let mut labels = Vec::new();
    for node in &definition.nodes {
        if stops_here(definition, node) {
            push_new(&mut labels, &node.label);
        }
    }
    if labels.is_empty()
        && let Some(attached) = &definition.attached
    {
        for rule in &attached.state_actions {
            if !rule.automatic {
                push_new(&mut labels, &rule.node.label);
            }
        }
    }
    labels
}

/// Every workflow a person has turned on, as they turned it on.
fn approved(conn: &Connection) -> Result<Vec<WorkflowDefinition>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT a.definition_json FROM workflow_approvals a JOIN workflows w ON w.id = a.workflow_id
         WHERE w.state = ?1 ORDER BY w.created_at, w.id",
    )?;
    Ok(statement
        .query_map([WorkflowState::Enabled], |row| db::json_column(row, 0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Those that work in this repository.
fn approved_choices(
    conn: &Connection,
    repository_id: Option<RepositoryId>,
) -> Result<Vec<WorkflowDefinition>, CoreError> {
    Ok(approved(conn)?
        .into_iter()
        .filter(|definition| definition.matches_repository(repository_id))
        .collect())
}

/// The repository's choice for own streams while it can still be used, or Manual.
pub(super) fn default_workflow(
    conn: &Connection,
    repository_id: Option<RepositoryId>,
) -> Result<WorkflowId, CoreError> {
    let chosen: Option<WorkflowDefinition> = conn
        .query_row(
            "SELECT a.definition_json FROM repository_workflows r
             JOIN workflow_approvals a ON a.workflow_id = r.workflow_id
             JOIN workflows w ON w.id = r.workflow_id
             WHERE r.repository_id = ?1 AND w.state = ?2",
            params![repository_id, WorkflowState::Enabled],
            |row| db::json_column(row, 0),
        )
        .optional()?;
    Ok(chosen
        .filter(|definition| definition.matches_repository(repository_id))
        .map_or_else(manual, |definition| definition.id))
}

/// The repository's choice for teammate PRs while it can still be used, or Teammate PR.
pub(super) fn default_review_workflow(
    conn: &Connection,
    repository_id: Option<RepositoryId>,
) -> Result<WorkflowId, CoreError> {
    let chosen: Option<WorkflowDefinition> = conn
        .query_row(
            "SELECT a.definition_json FROM repository_review_workflows r
             JOIN workflow_approvals a ON a.workflow_id = r.workflow_id
             JOIN workflows w ON w.id = r.workflow_id
             WHERE r.repository_id = ?1 AND w.state = ?2",
            params![repository_id, WorkflowState::Enabled],
            |row| db::json_column(row, 0),
        )
        .optional()?;
    Ok(chosen
        .filter(|definition| definition.matches_repository(repository_id))
        .map_or_else(teammate_pr, |definition| definition.id))
}

fn review_suggestion(run: &StreamRun) -> Option<Action> {
    let node_id = starting_node(&run.definition, WorkflowStage::LocalReview)?;
    let node = find(&run.definition, node_id)?;
    matches!(
        node.body,
        NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::LocalReview),
            ..
        }
    )
    .then(|| Action::ContinueStreamRun {
        run_id: run.id,
        visit: run.visit,
        choice: StreamRunChoice::Move {
            node_id: node_id.to_owned(),
            agent: None,
            start: false,
        },
    })
}

fn agent_provider(node: &WorkflowNode) -> Option<SessionProvider> {
    if let NodeBody::AgentTask { provider, .. } = node.body {
        provider
    } else {
        None
    }
}

fn run_cta(name: &str, action: Action) -> CallToAction {
    CallToAction::RunAction {
        name: name.to_owned(),
        action: Box::new(action),
    }
}

/// A step's name inside a sentence-case label: "Build" reads "build".
/// Acronyms and names with capitals of their own (`PR`, `CodeRabbit`) keep
/// them.
fn mid_sentence(label: &str) -> String {
    let first_word = label.split_whitespace().next().unwrap_or_default();
    let mut chars = first_word.chars();
    let (Some(first), rest) = (chars.next(), chars.as_str()) else {
        return label.to_owned();
    };
    if rest.is_empty() || !first.is_uppercase() || rest.chars().any(char::is_uppercase) {
        return label.to_owned();
    }
    let mut out: String = first.to_lowercase().collect();
    out.push_str(label.get(first.len_utf8()..).unwrap_or_default());
    out
}

/// An Issue's newest Delivery sub-stream that isn't done, which Build it now
/// opens instead of starting another.
fn open_delivery(
    conn: &Connection,
    issue: crate::ids::StreamId,
) -> Result<Option<crate::ids::StreamId>, CoreError> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT id FROM streams
             WHERE parent_id = ?1 AND kind = 'delivery' AND attention <> 'done'
             ORDER BY created_at DESC, id DESC LIMIT 1",
            [issue],
            |row| row.get(0),
        )
        .optional()?)
}

fn push_planning_actions(
    actions: &mut Vec<StreamWorkflowAction>,
    cursor: &str,
    summary: &StreamSummary,
    default_agent: SessionProvider,
    busy: Option<String>,
    (has_sessions, open_delivery): (bool, Option<crate::ids::StreamId>),
) {
    let source = || StreamActionSource::FlowStep {
        node_id: cursor.to_owned(),
    };
    let has_context = !summary.stream.intent.trim().is_empty()
        || (!summary.stream.title.trim().is_empty()
            && summary.stream.title.trim() != "Untitled stream");
    if !has_context && !has_sessions {
        return;
    }
    let unavailable = if has_context {
        busy
    } else {
        Some("Add a title or intent before building.".to_owned())
    };
    // Planning goes on in the session composer, so there's no button for it.
    // An Issue never builds itself: Build it now builds the plan in a new
    // Delivery sub-stream, or Open build opens the one already under way.
    let issue = summary.stream.kind == crate::domain::StreamKind::Issue;
    actions.push(match (issue, open_delivery) {
        (false, _) => StreamWorkflowAction {
            id: format!("flow:{cursor}:build"),
            label: "Build it".to_owned(),
            source: source(),
            action: run_cta(
                "Build it",
                Action::StartStreamWork {
                    stream_id: summary.stream.id,
                    provider: default_agent,
                    rows: 0,
                    cols: 0,
                    model: None,
                    effort: None,
                    approval_level: None,
                },
            ),
            primary: false,
            unavailable,
            provider: Some(default_agent),
            caution: None,
        },
        (true, Some(child)) => StreamWorkflowAction {
            id: format!("flow:{cursor}:open_build"),
            label: "Open build".to_owned(),
            source: source(),
            action: crate::readiness::open_build(child),
            primary: false,
            unavailable: None,
            provider: None,
            caution: None,
        },
        (true, None) => StreamWorkflowAction {
            id: format!("flow:{cursor}:build"),
            label: "Build it now".to_owned(),
            source: source(),
            action: crate::readiness::start_delivery(summary.stream.id, default_agent),
            primary: false,
            unavailable,
            provider: Some(default_agent),
            caution: None,
        },
    });
}

/// A Build the person did in a session waits for them to say it's ready.
fn push_manual_build_actions(
    actions: &mut Vec<StreamWorkflowAction>,
    (run, summary): (&StreamRun, &StreamSummary),
    (cursor, node): (&str, &WorkflowNode),
    busy: Option<String>,
    (local_only, default_agent): (bool, SessionProvider),
) {
    let source = || StreamActionSource::FlowStep {
        node_id: cursor.to_owned(),
    };
    let choose = |choice: StreamRunChoice| Action::ContinueStreamRun {
        run_id: run.id,
        visit: run.visit,
        choice,
    };
    let provider = agent_provider(node);
    let review = attached::next_review(run);
    let (label, action) =
        attached::ready_for_review((run.id, run.visit), review, local_only, default_agent);
    let starts_review = local_only && review.is_some();
    actions.push(StreamWorkflowAction {
        id: format!("flow:{cursor}:ready_for_review"),
        label: label.clone(),
        source: source(),
        action: run_cta(&label, action),
        primary: false,
        unavailable: busy.clone(),
        provider: starts_review.then(|| {
            review
                .and_then(|review| review.provider)
                .unwrap_or(default_agent)
        }),
        caution: None,
    });
    // Without a GitHub remote, the work can also be committed, or
    // committed and merged, as readiness offers it. Building again
    // happens in the session.
    if local_only {
        push_commit_actions(actions, summary, cursor, busy.as_deref());
        return;
    }
    actions.push(StreamWorkflowAction {
        id: format!("flow:{cursor}:start"),
        label: format!("Run {}", mid_sentence(&node.label)),
        source: source(),
        action: run_cta(
            &format!("Run {}", mid_sentence(&node.label)),
            choose(StreamRunChoice::Start { agent: None }),
        ),
        primary: false,
        unavailable: busy,
        provider,
        caution: None,
    });
}

fn push_task_step_actions(
    actions: &mut Vec<StreamWorkflowAction>,
    (run, summary): (&StreamRun, &StreamSummary),
    (cursor, node): (&str, &WorkflowNode),
    busy: Option<String>,
    // Whether the repository has no GitHub remote, and the agent to use.
    (local_only, default_agent): (bool, SessionProvider),
) {
    let source = || StreamActionSource::FlowStep {
        node_id: cursor.to_owned(),
    };
    let choose = |choice: StreamRunChoice| Action::ContinueStreamRun {
        run_id: run.id,
        visit: run.visit,
        choice,
    };
    let last = run.steps.last();
    let again = last.is_some_and(|step| {
        step.node_id == cursor
            && matches!(
                step.status,
                StreamStepStatus::Failed | StreamStepStatus::Interrupted
            )
    });
    let provider = agent_provider(node);
    if run.is_manual_build() {
        push_manual_build_actions(
            actions,
            (run, summary),
            (cursor, node),
            busy,
            (local_only, default_agent),
        );
        return;
    }
    let start_label = if again {
        format!("Run {} again", mid_sentence(&node.label))
    } else {
        node.label.clone()
    };
    actions.push(StreamWorkflowAction {
        id: format!("flow:{cursor}:start"),
        label: start_label.clone(),
        source: source(),
        action: run_cta(&start_label, choose(StreamRunChoice::Start { agent: None })),
        primary: false,
        unavailable: busy.clone(),
        provider,
        caution: None,
    });
    let is_local_review = matches!(
        node.body,
        NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::LocalReview),
            ..
        }
    );
    // A step that stopped is run again or the stream is archived; nothing
    // skips past it.
    if !is_local_review
        && !again
        && run
            .definition
            .edges
            .iter()
            .any(|edge| edge.from == cursor && edge.port == "next")
    {
        actions.push(StreamWorkflowAction {
            id: format!("flow:{cursor}:skip"),
            label: "Skip".to_owned(),
            source: source(),
            action: run_cta(
                "Skip",
                choose(StreamRunChoice::Follow {
                    port: "next".to_owned(),
                    agent: None,
                }),
            ),
            primary: false,
            unavailable: busy,
            provider: None,
            caution: None,
        });
    }
}

/// Readiness's Commit, and Commit and merge, as the Next card shows them.
fn push_commit_actions(
    actions: &mut Vec<StreamWorkflowAction>,
    summary: &StreamSummary,
    cursor: &str,
    busy: Option<&str>,
) {
    for step in &summary.readiness.actions {
        let kind = if step.action == CallToAction::Commit {
            "commit"
        } else if matches!(step.action, CallToAction::CommitAndMerge { .. }) {
            "commit_and_merge"
        } else {
            continue;
        };
        actions.push(StreamWorkflowAction {
            id: format!("flow:{cursor}:{kind}"),
            label: step.action.label(),
            source: StreamActionSource::FlowStep {
                node_id: cursor.to_owned(),
            },
            action: step.action.clone(),
            primary: false,
            unavailable: step.unavailable.clone().or_else(|| busy.map(str::to_owned)),
            provider: None,
            caution: None,
        });
    }
}

fn push_flow_step_actions(
    actions: &mut Vec<StreamWorkflowAction>,
    run: &StreamRun,
    summary: &StreamSummary,
    default_agent: SessionProvider,
    busy_reason: Option<&str>,
    has_sessions: bool,
    // Whether the pull request is open, and, without a GitHub remote, the
    // main branch work merges into instead.
    (pull_open, local_main): (bool, Option<&str>),
) {
    let Some(cursor) = run.cursor.as_deref() else {
        return;
    };
    let Some(node) = find(&run.definition, cursor) else {
        return;
    };
    let source = || StreamActionSource::FlowStep {
        node_id: cursor.to_owned(),
    };
    let choose = |choice: StreamRunChoice| Action::ContinueStreamRun {
        run_id: run.id,
        visit: run.visit,
        choice,
    };
    let busy = busy_reason.map(str::to_owned);
    match &node.body {
        NodeBody::Planning => {
            push_planning_actions(
                actions,
                cursor,
                summary,
                default_agent,
                busy,
                (has_sessions, None),
            );
        }
        // Without a GitHub remote there's no pull request to open, update,
        // or respond to.
        NodeBody::YourTurn { .. } if local_main.is_some() => {}
        // The runner moves past this step on its next pass. Once the pull
        // request is open, there's nothing left to create.
        NodeBody::YourTurn {
            task: PersonTask::OpenPullRequest,
        } if pull_open => {}
        NodeBody::YourTurn {
            task: PersonTask::OpenPullRequest,
        } => {
            actions.push(StreamWorkflowAction {
                id: format!("flow:{cursor}:open_pr"),
                label: "Create PR".to_owned(),
                source: source(),
                action: CallToAction::PreparePullRequest,
                primary: false,
                unavailable: busy,
                provider: None,
                caution: None,
            });
        }
        NodeBody::YourTurn {
            task: PersonTask::UpdatePullRequest,
        } => {
            actions.push(StreamWorkflowAction {
                id: format!("flow:{cursor}:update_pr"),
                label: "Update PR".to_owned(),
                source: source(),
                action: CallToAction::UpdatePullRequest,
                primary: false,
                unavailable: busy,
                provider: None,
                caution: None,
            });
        }
        NodeBody::Check { .. } => {
            actions.push(StreamWorkflowAction {
                id: format!("flow:{cursor}:continue"),
                label: "Continue".to_owned(),
                source: source(),
                action: run_cta("Continue", choose(StreamRunChoice::Start { agent: None })),
                primary: false,
                unavailable: busy,
                provider: None,
                caution: None,
            });
        }
        NodeBody::YourTurn {
            task: PersonTask::RespondToPullRequest,
        }
        | NodeBody::End { .. } => {}
        NodeBody::Trigger { .. }
        | NodeBody::AgentTask { .. }
        | NodeBody::DirectAction { .. }
        | NodeBody::Wait { .. }
        | NodeBody::Branch { .. }
        | NodeBody::HumanReview { .. } => {
            push_task_step_actions(
                actions,
                (run, summary),
                (cursor, node),
                busy,
                (local_main.is_some(), default_agent),
            );
        }
    }
}

fn push_state_action_items(
    conn: &Connection,
    actions: &mut Vec<StreamWorkflowAction>,
    run: &StreamRun,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    busy_reason: Option<&str>,
) -> Result<(), CoreError> {
    let Some(attached) = &run.definition.attached else {
        return Ok(());
    };
    let open_comments: u32 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM review_comments WHERE stream_id = ?1 AND {}",
            crate::review_comments::OPEN_HERE
        ),
        [summary.stream.id],
        |row| row.get(0),
    )?;
    for rule in &attached.state_actions {
        if !crate::queries::supplemental_rule_holds(conn, summary, pull, rule.state)? {
            continue;
        }
        // Any posted review admits a re-review; offer it only when one is needed.
        if rule.state == RuleId::PrAgentReReviewNeeded
            && !crate::queries::readiness_holds(summary, rule.state)
        {
            continue;
        }
        let label = if rule.state == RuleId::LocalCommentsOpen && open_comments > 0 {
            format!("{} ({open_comments})", rule.node.label)
        } else {
            rule.node.label.clone()
        };
        let action = Action::ContinueStreamRun {
            run_id: run.id,
            visit: run.visit,
            choice: StreamRunChoice::StartStateAction {
                rule_id: rule.id.clone(),
                agent: None,
                comment_ids: None,
            },
        };
        actions.push(StreamWorkflowAction {
            id: format!("state:{}", rule.id),
            label: label.clone(),
            source: StreamActionSource::StateAction {
                rule_id: rule.id.clone(),
                state: rule.state,
                state_label: state_action_label(rule.state).to_owned(),
                automatic: rule.automatic,
            },
            action: run_cta(&label, action),
            primary: false,
            unavailable: busy_reason.map(str::to_owned),
            provider: agent_provider(&rule.node),
            caution: None,
        });
    }
    Ok(())
}

fn is_ambient_state_action(action: &StreamWorkflowAction) -> bool {
    matches!(
        action.source,
        StreamActionSource::StateAction {
            state: RuleId::PrBranchUpdateAvailable,
            ..
        }
    )
}

/// The main branch of the stream's repository when it has no GitHub remote,
/// so its work merges locally. A stream with no repository keeps the GitHub
/// steps, as before.
fn local_main_branch(
    conn: &Connection,
    summary: &StreamSummary,
) -> Result<Option<String>, CoreError> {
    let Some(id) = summary.stream.repository_id else {
        return Ok(None);
    };
    Ok(db::load_repository(conn, id)?
        .filter(|repository| repository.repo.is_none())
        .map(|repository| repository.default_branch))
}

/// The current step's actions, then matching State → Action rules. An Issue
/// stays at Planning wherever its run is.
fn push_step_actions(
    conn: &Connection,
    actions: &mut Vec<StreamWorkflowAction>,
    run: &StreamRun,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    (has_sessions, busy_reason): (bool, Option<&str>),
    default_agent: SessionProvider,
) -> Result<(), CoreError> {
    if summary.stream.kind == crate::domain::StreamKind::Issue {
        // 2. An Issue stays at Planning wherever its run is.
        push_planning_actions(
            actions,
            run.cursor.as_deref().unwrap_or("planning"),
            summary,
            default_agent,
            busy_reason.map(str::to_owned),
            (has_sessions, open_delivery(conn, summary.stream.id)?),
        );
    } else {
        // 2. Current Flow step actions (including explicit Open PR / Update PR checkpoints).
        push_flow_step_actions(
            actions,
            run,
            summary,
            default_agent,
            busy_reason,
            has_sessions,
            (
                pull.is_some_and(|pull| pull.snapshot.state == PullRequestState::Open),
                local_main_branch(conn, summary)?.as_deref(),
            ),
        );

        // 3. Matching State → Action rules in the workflow's saved list order.
        push_state_action_items(conn, actions, run, summary, pull, busy_reason)?;
    }
    Ok(())
}

/// A session waiting for an approval or an answer.
fn session_interrupt(sessions: &[SessionSummary]) -> Option<StreamWorkflowAction> {
    let waiting = |state| sessions.iter().find(|s| s.session.state == state);
    let (session, kind, label) = waiting(SessionState::WaitingForApproval)
        .map(|s| (s, "approval", "Review approval"))
        .or_else(|| {
            waiting(SessionState::WaitingForInput).map(|s| (s, "input", "Answer question"))
        })?;
    Some(StreamWorkflowAction {
        id: format!("interrupt:{kind}:{}", session.session.id),
        label: label.to_owned(),
        source: StreamActionSource::Interrupt,
        action: CallToAction::OpenSession {
            session_id: session.session.id,
        },
        primary: true,
        unavailable: None,
        provider: Some(session.session.provider),
        caution: None,
    })
}

fn build_stream_actions(
    conn: &Connection,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    sessions: &[SessionSummary],
    current: Option<&StreamRun>,
    default_agent: SessionProvider,
) -> Result<Vec<StreamWorkflowAction>, CoreError> {
    let mut actions = Vec::new();

    // 1. Live runtime interrupts always take priority.
    if let Some(interrupt) = session_interrupt(sessions) {
        actions.push(interrupt);
        return Ok(actions);
    }
    if summary.readiness.rule == RuleId::WorktreeBroken && summary.readiness.from_stream.is_none() {
        return Ok(actions);
    }

    let Some(run) = current else {
        return Ok(actions);
    };

    if matches!(run.state(), StreamRunState::Ready | StreamRunState::Running) {
        actions.push(StreamWorkflowAction {
            id: format!("interrupt:stop:{}", run.id),
            label: "Stop".to_owned(),
            source: StreamActionSource::Interrupt,
            action: run_cta("Stop", Action::StopStreamRun { run_id: run.id }),
            primary: false,
            unavailable: None,
            provider: None,
            caution: None,
        });
        if run.workflow_id != manual() && run.switch_to().is_none() {
            actions.push(StreamWorkflowAction {
                id: format!("interrupt:take_over:{}", run.id),
                label: "Take over".to_owned(),
                source: StreamActionSource::Interrupt,
                action: run_cta(
                    "Take over",
                    Action::AttachWorkflow {
                        stream_id: summary.stream.id,
                        workflow_id: manual(),
                    },
                ),
                primary: false,
                unavailable: None,
                provider: None,
                caution: None,
            });
        }
        return Ok(actions);
    }

    let busy = sessions.iter().any(|s| s.session.state.is_active());
    let busy_reason = busy.then_some("Wait for the current work to finish.");

    push_step_actions(
        conn,
        &mut actions,
        run,
        summary,
        pull,
        (!sessions.is_empty(), busy_reason),
        default_agent,
    )?;

    // Mark the first non-ambient action primary so the header and Workflow tab agree.
    // Agent review is offered on any pull request no agent has reviewed, but
    // leads only when it's the stream's next step (not while checks run, say).
    // Re-review leads on the same terms.
    let offered_only = |action: &StreamWorkflowAction| {
        matches!(
            action.source,
            StreamActionSource::StateAction {
                state: state @ (RuleId::PrAgentReviewNeeded | RuleId::PrAgentReReviewNeeded),
                ..
            } if state != summary.readiness.rule
        )
    };
    if let Some(first) = actions
        .iter_mut()
        .find(|action| !is_ambient_state_action(action) && !offered_only(action))
    {
        first.primary = true;
    }

    Ok(actions)
}

/// Whether an active action does the step `rule` asks for.
fn does_step(action: &StreamWorkflowAction, run: Option<&StreamRun>, rule: RuleId) -> bool {
    match &action.source {
        StreamActionSource::StateAction { rule_id, state, .. } => {
            // One that stopped is run again.
            *state == rule || (rule == RuleId::WorkflowStopped && last_ran(run, rule_id))
        }
        StreamActionSource::NextStep { .. } => true,
        StreamActionSource::Interrupt => {
            matches!(rule, RuleId::ApprovalPending | RuleId::SessionNeedsInput)
                && matches!(action.action, CallToAction::OpenSession { .. })
        }
        StreamActionSource::FlowStep { .. } => {
            run.is_some_and(|run| flow_step_does(&action.action, run, rule))
        }
    }
}

fn last_ran(run: Option<&StreamRun>, id: &str) -> bool {
    run.and_then(|run| run.steps.last())
        .is_some_and(|step| step.node_id == id)
}

fn flow_step_does(action: &CallToAction, run: &StreamRun, rule: RuleId) -> bool {
    let operation = if let CallToAction::RunAction { action, .. } = action {
        Some(action.as_ref())
    } else {
        None
    };
    let starts = matches!(
        operation,
        Some(Action::ContinueStreamRun {
            choice: StreamRunChoice::Start { .. },
            ..
        })
    );
    let starts_task = |wanted: AgentTaskKind| {
        starts
            && run.cursor_node().is_some_and(|node| {
                matches!(node.body, NodeBody::AgentTask { purpose: Some(purpose), .. } if purpose == wanted)
            })
    };
    // Ready for review moves a manual build on to its review.
    let ready_for_review = run.is_manual_build()
        && matches!(
            operation,
            Some(Action::ContinueStreamRun {
                choice: StreamRunChoice::Follow { .. },
                ..
            })
        );
    // A state action that stopped the workflow is what runs again, not the
    // step the workflow was waiting at.
    let state_action_stopped = run.steps.last().is_some_and(|step| {
        run.definition.attached.as_ref().is_some_and(|attached| {
            attached
                .state_actions
                .iter()
                .any(|rule| rule.id == step.node_id)
        })
    });
    (rule == RuleId::WorkflowStopped && !state_action_stopped)
        || (rule == RuleId::PrReadyToCreate && *action == CallToAction::PreparePullRequest)
        || (rule == RuleId::PrPushNeeded && *action == CallToAction::UpdatePullRequest)
        || (rule == RuleId::LocalCommentsOpen && starts_task(AgentTaskKind::AddressComments))
        || (rule == RuleId::Planning
            && matches!(
                action,
                CallToAction::RunAction { .. } | CallToAction::OpenStream { .. }
            ))
        || (matches!(
            rule,
            RuleId::LocalReviewAvailable | RuleId::LocalReReviewAvailable
        ) && (ready_for_review || starts_task(AgentTaskKind::LocalReview)))
        || (matches!(
            rule,
            RuleId::PrAgentReviewNeeded | RuleId::PrAgentReReviewNeeded
        ) && starts_task(AgentTaskKind::LocalReview))
}

/// The pull request to reopen before a stopped workflow can go on. Every
/// choice in the workflow is refused while it's closed.
fn closed_pull(rule: RuleId, pull: Option<&PullRequest>) -> Option<&PullRequest> {
    pull.filter(|pull| {
        rule == RuleId::WorkflowStopped && pull.snapshot.state == PullRequestState::Closed
    })
}

/// Buttons for a step none of the active actions does: another step of the
/// attached workflow that does it, or readiness's own.
fn next_step_actions(
    conn: &Connection,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    run: Option<&StreamRun>,
) -> Result<Vec<StreamWorkflowAction>, CoreError> {
    let rule = summary.readiness.rule;
    // An Issue stays at Planning, so its workflow has no other step to go to.
    let run = run.filter(|_| summary.stream.kind != crate::domain::StreamKind::Issue);
    let own = if let Some(closed) = closed_pull(rule, pull) {
        vec![CallToAction::OpenPullRequest {
            number: closed.snapshot.number,
            url: closed.snapshot.url.clone(),
        }]
    } else {
        actions_for_rule(conn, summary, pull, run, rule)?
    };
    let mut steps: Vec<_> = own.into_iter().map(|action| (action, None, None)).collect();
    if steps.is_empty() {
        steps = crate::readiness::step_buttons(&summary.readiness)
            .into_iter()
            .map(|step| (step.action, step.unavailable, step.caution))
            .collect();
    }
    Ok(steps
        .into_iter()
        .enumerate()
        .map(
            |(index, (action, unavailable, caution))| StreamWorkflowAction {
                id: format!("next:{rule}:{index}"),
                label: action.label(),
                source: StreamActionSource::NextStep { rule },
                action,
                primary: false,
                unavailable,
                provider: None,
                caution,
            },
        )
        .collect())
}

/// When the stream needs you, the button for the step its header names comes
/// first and is the primary one, so the text and the buttons can't disagree.
fn lead_with_next_step(
    conn: &Connection,
    mut actions: Vec<StreamWorkflowAction>,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    run: Option<&StreamRun>,
) -> Result<Vec<StreamWorkflowAction>, CoreError> {
    let readiness = &summary.readiness;
    // The header draws Merge itself, with the repository's merge methods.
    if readiness.category != ReadinessCategory::NeedsYou
        || readiness.from_stream.is_some()
        || readiness.rule == RuleId::PrReadyToMerge
    {
        return Ok(actions);
    }
    let rule = readiness.rule;
    // A workflow action that is one of readiness's own buttons for the step
    // does it, whatever its source: the workflow's version is kept.
    let own = crate::readiness::step_buttons(readiness);
    let is_own =
        |action: &StreamWorkflowAction| own.iter().any(|step| step.action == action.action);
    let answer = if closed_pull(rule, pull).is_some() {
        None
    } else {
        actions
            .iter()
            .position(|action| does_step(action, run, rule) || is_own(action))
    };
    let mut steps = match answer {
        Some(index) => vec![actions.remove(index)],
        None => next_step_actions(conn, summary, pull, run)?,
    };
    // Nothing shows twice: a button already offered stays where it is.
    steps.retain(|step| !actions.iter().any(|action| action.action == step.action));
    // After a manual build, moving on leads and reading the result is beside it.
    let moving_on = rule == RuleId::SessionFinished
        && !actions.is_empty()
        && run.is_some_and(StreamRun::is_manual_build);
    let at = usize::from(moving_on);
    let after = actions.split_off(at);
    actions.extend(steps);
    actions.extend(after);
    for (index, action) in actions.iter_mut().enumerate() {
        action.primary = index == 0;
    }
    Ok(actions)
}

/// Calls to action for a specific rule from the stream's attached workflow
/// (used by Code / Pull Request tab inline buttons like Address comments,
/// Agent review, Review PR, and Update branch).
pub(crate) fn actions_for_rule(
    conn: &Connection,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    active_run: Option<&StreamRun>,
    rule: RuleId,
) -> Result<Vec<CallToAction>, CoreError> {
    let Some(run) = active_run.filter(|run| run.state() == StreamRunState::NeedsYou) else {
        return Ok(Vec::new());
    };
    if !crate::queries::supplemental_rule_holds(conn, summary, pull, rule)? {
        return Ok(Vec::new());
    }
    let mut actions = Vec::new();
    if let Some(attached) = &run.definition.attached {
        for candidate in &attached.state_actions {
            if candidate.state != rule {
                continue;
            }
            actions.push(run_cta(
                &candidate.node.label,
                Action::ContinueStreamRun {
                    run_id: run.id,
                    visit: run.visit,
                    choice: StreamRunChoice::StartStateAction {
                        rule_id: candidate.id.clone(),
                        agent: None,
                        comment_ids: None,
                    },
                },
            ));
        }
    }
    // Fall back to Flow steps for local review / address comments when the
    // workflow models them on its Flow canvas rather than as state actions.
    if actions.is_empty() {
        let wanted = if matches!(
            rule,
            RuleId::LocalReviewAvailable | RuleId::LocalReReviewAvailable
        ) {
            Some(AgentTaskKind::LocalReview)
        } else if rule == RuleId::LocalCommentsOpen {
            Some(AgentTaskKind::AddressComments)
        } else {
            None
        };
        // Steps of the other side of the pull request opening are refused.
        let open = pull.is_some_and(|pull| pull.snapshot.state == PullRequestState::Open);
        let in_stage = |node: &WorkflowNode| {
            place(&run.definition, &node.id)
                .is_some_and(|place| (place.stage == WorkflowStage::PullRequest) == open)
        };
        if let Some(wanted) = wanted
            && let Some(node) = run.definition.nodes.iter().find(|node| {
                in_stage(node)
                    && matches!(
                        node.body,
                        NodeBody::AgentTask {
                            purpose: Some(purpose),
                            ..
                        } if purpose == wanted
                    )
            })
        {
            let choice = if run.cursor.as_deref() == Some(node.id.as_str()) {
                StreamRunChoice::Start { agent: None }
            } else {
                StreamRunChoice::Move {
                    node_id: node.id.clone(),
                    agent: None,
                    start: true,
                }
            };
            actions.push(run_cta(
                &node.label,
                Action::ContinueStreamRun {
                    run_id: run.id,
                    visit: run.visit,
                    choice,
                },
            ));
        }
    }
    Ok(actions)
}

pub(crate) fn view(
    conn: &Connection,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    sessions: &[SessionSummary],
    activity: Option<WorkflowSessionActivity>,
    run: Option<StreamRun>,
) -> Result<AttachedWorkflowView, CoreError> {
    let stream = &summary.stream;
    let current = run.as_ref().filter(|run| run.is_active());
    let stage = current.and_then(StreamRun::stage);
    let choices = approved_choices(conn, stream.repository_id)?
        .into_iter()
        .map(|definition| {
            let unavailable = if has_flow(&definition) {
                stage
                    .filter(|stage| starting_node(&definition, *stage).is_none())
                    .map(|stage| missing_stage(&definition, stage))
            } else {
                None
            };
            WorkflowChoice {
                workflow_id: definition.id,
                unavailable,
                stops: stops(&definition),
                name: definition.name,
            }
        })
        .collect();
    let (mut now, mut stops_next) = (None, Vec::new());
    if let Some(run) = current {
        let definition = &run.definition;
        if let Some(rule) = run.active_state_rule() {
            now = Some(rule.node.label.clone());
            if let Some(target) = rule.then_node.as_deref()
                && find(definition, target).is_some()
            {
                stops_next = first_stops_after(definition, target);
            }
        } else if let Some(cursor) = run.cursor.as_deref() {
            now = find(definition, cursor).map(|node| node.label.clone());
            stops_next = first_stops_after(definition, cursor);
        }
    } else if let Some(run) = run
        .as_ref()
        .filter(|run| run.state() == StreamRunState::Finished)
    {
        now = run
            .cursor
            .as_deref()
            .and_then(|cursor| find(&run.definition, cursor))
            .map(|node| node.label.clone());
    }
    let newer_version = match current {
        Some(run) => approved_revision(conn, run.workflow_id)?
            .is_some_and(|approved| approved > run.revision),
        None => false,
    };
    let default_agent = crate::settings::default_agent(conn)?;
    let build_action = current
        .filter(|_| stream.kind != crate::domain::StreamKind::Issue)
        .filter(|run| {
            run.cursor_node()
                .is_some_and(|node| matches!(node.body, NodeBody::Planning))
        })
        .map(|_| Action::StartStreamWork {
            approval_level: None,
            stream_id: stream.id,
            provider: default_agent,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        });
    let review_suggestion = current
        .filter(|_| stream.kind != crate::domain::StreamKind::Issue)
        .filter(|run| {
            run.state() == StreamRunState::NeedsYou
                && (stage == Some(WorkflowStage::Planning) || run.is_manual_build())
                && matches!(
                    activity,
                    Some(
                        WorkflowSessionActivity::BuildComplete
                            | WorkflowSessionActivity::ReviewRequested
                    )
                )
        })
        .and_then(review_suggestion);
    let actions = build_stream_actions(conn, summary, pull, sessions, current, default_agent)?;
    let actions = lead_with_next_step(conn, actions, summary, pull, current)?;
    Ok(AttachedWorkflowView {
        newer_version,
        now,
        build_action,
        review_suggestion,
        stops_next,
        choices,
        default_workflow: default_workflow(conn, stream.repository_id)?,
        default_review_workflow: default_review_workflow(conn, stream.repository_id)?,
        manual_workflow: manual(),
        actions,
        run,
    })
}

/// The revision a person turned on.
pub(super) fn approved_revision(
    conn: &Connection,
    workflow_id: WorkflowId,
) -> Result<Option<u32>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT revision FROM workflow_approvals WHERE workflow_id = ?1",
            [workflow_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(super) fn active_streams(conn: &Connection, workflow_id: WorkflowId) -> Result<u32, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM stream_runs r
         JOIN streams s ON s.id = r.stream_id
         WHERE r.workflow_id = ?1 AND r.active = 1 AND s.attention != ?2",
        params![workflow_id, crate::domain::Attention::Done],
        |row| row.get(0),
    )?)
}

/// Each handoff target with the name of a workflow whose end hands off to
/// it, saved or turned on. Drafts and archived workflows don't count: a
/// draft is checked when it's turned on.
fn handoffs(conn: &Connection) -> Result<Vec<(WorkflowId, String)>, CoreError> {
    let mut pairs = Vec::new();
    for workflow in store::all(conn)? {
        if matches!(
            workflow.state,
            WorkflowState::Draft | WorkflowState::Archived
        ) {
            continue;
        }
        let approved = attached::approved(conn, workflow.definition.id)?;
        let definitions = std::iter::once(&workflow.definition)
            .chain(approved.as_ref().map(|approved| &approved.definition));
        for definition in definitions {
            for node in &definition.nodes {
                if let NodeBody::End {
                    handoff: Some(WorkflowHandoff::Workflow { workflow_id, .. }),
                    ..
                } = &node.body
                    && *workflow_id != workflow.definition.id
                {
                    let pair = (*workflow_id, workflow.definition.name.clone());
                    if !pairs.contains(&pair) {
                        pairs.push(pair);
                    }
                }
            }
        }
    }
    Ok(pairs)
}

fn handoffs_to(pairs: &[(WorkflowId, String)], workflow_id: WorkflowId) -> Vec<String> {
    pairs
        .iter()
        .filter(|(target, _)| *target == workflow_id)
        .map(|(_, name)| name.clone())
        .collect()
}

/// Names of workflows whose end hands off to this one.
pub(super) fn handoff_sources(
    conn: &Connection,
    workflow_id: WorkflowId,
) -> Result<Vec<String>, CoreError> {
    Ok(handoffs_to(&handoffs(conn)?, workflow_id))
}

/// Repositories whose new own streams or teammate PRs currently get this workflow.
pub(super) fn default_repositories(
    conn: &Connection,
    workflow_id: WorkflowId,
) -> Result<Vec<String>, CoreError> {
    let mut names = Vec::new();
    for repository in db::all_repositories(conn)? {
        if default_workflow(conn, Some(repository.id))? == workflow_id
            || default_review_workflow(conn, Some(repository.id))? == workflow_id
        {
            names.push(repository.to_string());
        }
    }
    Ok(names)
}

impl Core {
    /// Every workflow you can attach to a stream, drafts included. Ones with
    /// a trigger are in `list_workflows`.
    pub fn attached_workflows(&self) -> Result<Vec<AttachedWorkflowSummary>, CoreError> {
        let conn = self.lock()?;
        let approved = approved(&conn)?;
        let repos = db::all_repositories(&conn)?;
        let defaults = repos
            .iter()
            .map(|repository| Ok((repository.id, default_workflow(&conn, Some(repository.id))?)))
            .collect::<Result<Vec<_>, CoreError>>()?;
        let review_defaults = repos
            .iter()
            .map(|repository| {
                Ok((
                    repository.id,
                    default_review_workflow(&conn, Some(repository.id))?,
                ))
            })
            .collect::<Result<Vec<_>, CoreError>>()?;
        let handoff_pairs = handoffs(&conn)?;
        store::all(&conn)?
            .into_iter()
            .filter(|workflow| {
                workflow.definition.attached.is_some() && workflow.state != WorkflowState::Archived
            })
            .map(
                |Workflow {
                     definition,
                     revision,
                     ..
                 }| {
                    let approved_def = approved.iter().find(|choice| choice.id == definition.id);
                    let available_for = approved_def.map_or_default(|choice| {
                        defaults
                            .iter()
                            .map(|(repository, _)| *repository)
                            .filter(|id| choice.matches_repository(Some(*id)))
                            .collect()
                    });
                    let handoff_steps = approved_def.map_or_default(|choice| {
                        choice
                            .nodes
                            .iter()
                            .filter(|node| attached::is_handoff_step(node))
                            .map(|node| HandoffStep {
                                id: node.id.clone(),
                                label: node.label.clone(),
                            })
                            .collect()
                    });
                    let state_action_count = definition.attached.as_ref().map_or(0, |attached| {
                        u32::try_from(attached.state_actions.len()).unwrap_or(u32::MAX)
                    });
                    Ok(AttachedWorkflowSummary {
                        revision,
                        approved_revision: approved_revision(&conn, definition.id)?,
                        shipped: is_shipped(definition.id),
                        active_streams: active_streams(&conn, definition.id)?,
                        available_for,
                        handoff_steps,
                        default_for: defaults
                            .iter()
                            .filter(|(_, workflow)| *workflow == definition.id)
                            .map(|(repository, _)| *repository)
                            .collect(),
                        review_default_for: review_defaults
                            .iter()
                            .filter(|(_, workflow)| *workflow == definition.id)
                            .map(|(repository, _)| *repository)
                            .collect(),
                        handoff_from: handoffs_to(&handoff_pairs, definition.id),
                        stops: stops(&definition),
                        state_action_count,
                        definition,
                    })
                },
            )
            .collect()
    }

    /// Starts a new stream in Planning, with its repository's default workflow.
    pub(crate) fn start_stream_in_planning(
        &self,
        conn: &Connection,
        id: ActionId,
        stream: &Stream,
    ) -> Result<(), CoreError> {
        crate::stream_workflow::start_in_planning(conn, stream.id)?;
        if stream.repository_id.is_none() {
            return Ok(());
        }
        let workflow = default_workflow(conn, stream.repository_id)?;
        attached::attach_new(conn, id, stream, workflow, self.now())
    }

    /// A stream moved before any work: a workflow that came with its old
    /// repository gives way to the new one's default, or ends when it moved
    /// out of any repository.
    pub(crate) fn follow_repository_default(
        &self,
        conn: &Connection,
        id: ActionId,
        stream: &Stream,
    ) -> Result<(), CoreError> {
        let to_default = stream
            .repository_id
            .map(|_| default_workflow(conn, stream.repository_id))
            .transpose()?;
        attached::follow_repository_default(conn, id, stream, to_default, self.now())
    }

    /// Changes what new streams get. Existing streams keep their workflow.
    pub(crate) fn set_repository_workflow(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        workflow_id: WorkflowId,
        kind: RepositoryWorkflowKind,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let repository = db::require_repository(tx, repository_id)?;
            let _workflow = store::require(tx, workflow_id)?;
            if !approved_choices(tx, Some(repository_id))?
                .iter()
                .any(|definition| definition.id == workflow_id)
            {
                return Err(CoreError::invalid(
                    "Turn this workflow on for this repository before making it the default.",
                ));
            }
            let table = match kind {
                RepositoryWorkflowKind::OwnStreams => "repository_workflows",
                RepositoryWorkflowKind::TeammatePullRequests => "repository_review_workflows",
            };
            let _rows = tx.execute(
                &format!(
                    "INSERT INTO {table} (repository_id, workflow_id) VALUES (?1, ?2)
                     ON CONFLICT(repository_id) DO UPDATE SET workflow_id = excluded.workflow_id"
                ),
                params![repository_id, workflow_id],
            )?;
            Ok(ActionOutcome::RepositoryWorkflowSet { repository })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::mid_sentence;

    #[test]
    fn a_step_name_reads_in_sentence_case_inside_a_label() {
        assert_eq!(
            format!("Run {} again", mid_sentence("Build")),
            "Run build again"
        );
        assert_eq!(mid_sentence("Address review"), "address review");
        // Acronyms and names keep their capitals.
        assert_eq!(mid_sentence("PR fix"), "PR fix");
        assert_eq!(mid_sentence("CodeRabbit review"), "CodeRabbit review");
        assert_eq!(mid_sentence("A"), "A");
        assert_eq!(mid_sentence(""), "");
    }
}
