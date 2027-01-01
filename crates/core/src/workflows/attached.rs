//! Workflows attached to a stream.
//!
//! A stream has one active run, which lasts as long as its workflow is
//! attached. The run remembers what nothing else can know: the current step,
//! each step's result, and which connections it followed. It never works out
//! the stream's stage. That comes from the Workflow tab's tracking
//! (`stream_workflow`), and only pull request facts move a run: an open one
//! to the Pull request stage, a merged one to the end, and a closed one to
//! the person. Before there's a pull request, edits and commits change the
//! stage shown without moving the run. Closing the stream ends its run;
//! reopening it attaches the same workflow again where the run was.
//!
//! These runs are separate from `runs`, whose runs are short and share one
//! workflow's failures, deadline, and place in the queue. Here, a step that
//! fails or is interrupted leaves its own stream waiting for a person.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::review_facts::{chosen_port, loop_stop};
use super::stream_run::{Destination, QueuedSwitch, STOPPED};
pub use super::stream_run::{StreamRun, StreamRunState};
use super::{
    AttachedNode, NodeBody, PersonTask, StateActionRule, WorkflowDefinition, WorkflowNode,
    WorkflowState, store,
};
use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
use crate::code_reviews::ReviewStatus;
use crate::db::{self, SESSION_WORKING_STATES, WORKFLOW_EXECUTING_STATUSES};
use crate::domain::{Attention, Stream, text_enum};
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{
    ActionId, EventId, ReviewCommentId, SessionId, StreamId, StreamRunId, WorkflowId,
};
use crate::prompts::{AgentTask, AgentTaskKind};
use crate::pulls::{PullRequestSnapshot, PullRequestState};
use crate::service::Core;
use crate::sessions::{ExecutionPolicy, Session, SessionLaunch, SessionProvider, SessionState};
use crate::stream_workflow::{
    StreamWorkflowStage, Tracking, WorkflowStage, write_workflow_decision,
};
use crate::tasks::{TaskDefinition, TaskSnapshot};
use crate::time::Timestamp;

text_enum!(
    StreamStepStatus {
        Running => "running",
        Succeeded => "succeeded",
        Failed => "failed",
        /// Stopped partway. It may or may not have done its work.
        Interrupted => "interrupted",
        /// A person moved on without running it.
        Skipped => "skipped",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamStep {
    pub node_id: String,
    pub visit: u32,
    pub status: StreamStepStatus,
    /// Whether it started on its own, rather than when a person started it.
    pub automatic: bool,
    pub session_id: Option<SessionId>,
    /// The session's latest turn before this step started, when reusing one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub previous_turn_id: Option<String>,
    /// The connection followed afterwards, which is what counts a loop's rounds.
    pub port: Option<String>,
    /// What a check found still open, to tell whether a round made progress.
    #[serde(default)]
    pub findings: Vec<ReviewCommentId>,
    pub detail: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
}

/// The exact version a person turned on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApprovedWorkflow {
    pub revision: u32,
    pub definition: WorkflowDefinition,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchAccess {
    #[default]
    Standard,
    ForbidFullAccess,
}

impl LaunchAccess {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde skip_serializing_if passes a reference"
    )]
    pub(super) const fn is_default(&self) -> bool {
        matches!(self, Self::Standard)
    }

    const fn from_forbid(forbid: bool) -> Self {
        if forbid {
            Self::ForbidFullAccess
        } else {
            Self::Standard
        }
    }

    const fn forbids_full_access(self) -> bool {
        matches!(self, Self::ForbidFullAccess)
    }

    fn check(self, approval: Option<crate::sessions::ApprovalLevel>) -> Result<(), CoreError> {
        if self.forbids_full_access()
            && approval.is_some_and(crate::sessions::ApprovalLevel::is_full_access)
        {
            return Err(CoreError::invalid(
                "Only a person can run a workflow with Full access.",
            ));
        }
        Ok(())
    }
}

/// Where a run's workflow came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RunOrigin {
    /// It came with the stream's repository (or a routine's handoff), and
    /// follows the stream to another repository before work starts.
    Default,
    /// Older records may contain a personal choice. Keep it when compatible.
    #[default]
    Unknown,
    /// A person picked it for the stream.
    Person,
}

/// What a person chose at a step that's waiting for them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum StreamRunChoice {
    /// Choose a different step, optionally starting it with the step's agent
    /// (`start: true`) or an explicit override (`agent: Some(...)`).
    Move {
        node_id: String,
        agent: Option<StepAgent>,
        #[serde(default)]
        start: bool,
    },
    /// Start the step, or start it again.
    Start {
        #[serde(default)]
        agent: Option<StepAgent>,
    },
    /// Leave through this connection without running the step. With an agent,
    /// also start the step it leads to.
    Follow {
        port: String,
        #[serde(default)]
        agent: Option<StepAgent>,
    },
    /// Run a State → Action rule from this workflow.
    StartStateAction {
        rule_id: String,
        #[serde(default)]
        agent: Option<StepAgent>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        comment_ids: Option<Vec<ReviewCommentId>>,
    },
}

/// The agent a person chose for a step they're starting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepAgent {
    pub provider: SessionProvider,
    /// `None` uses the provider's default.
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approval_level: Option<crate::sessions::ApprovalLevel>,
}

impl Default for StepAgent {
    fn default() -> Self {
        Self {
            provider: SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
        }
    }
}

/// Whether a person can leave a step this way. What happens on GitHub can't
/// be skipped.
fn check_followable(body: &NodeBody, port: &str) -> Result<(), CoreError> {
    match (body, port) {
        (NodeBody::YourTurn { task }, _) => Err(CoreError::invalid(match task {
            PersonTask::OpenPullRequest => "Open the pull request to continue.",
            PersonTask::RespondToPullRequest => "Merge the pull request to finish.",
            PersonTask::UpdatePullRequest => "Update the pull request to continue.",
        })),
        (NodeBody::Planning, _) | (_, "next") => Ok(()),
        _ => Err(CoreError::invalid("You can only move on to the next step.")),
    }
}

pub(super) fn place<'a>(
    definition: &'a WorkflowDefinition,
    node_id: &str,
) -> Option<&'a AttachedNode> {
    definition.attached.as_ref()?.nodes.get(node_id)
}

pub(super) fn starting_node(definition: &WorkflowDefinition, stage: WorkflowStage) -> Option<&str> {
    definition
        .attached
        .as_ref()?
        .nodes
        .iter()
        .find(|(_, place)| place.stage == stage && place.starts_stage)
        .map(|(id, _)| id.as_str())
}

pub(super) fn is_handoff_step(node: &WorkflowNode) -> bool {
    !matches!(node.body, NodeBody::End { .. } | NodeBody::Check { .. })
}

pub(super) fn check_handoff_node<'a>(
    definition: &'a WorkflowDefinition,
    node_id: &str,
) -> Result<&'a WorkflowNode, CoreError> {
    let node = definition
        .nodes
        .iter()
        .find(|node| node.id == node_id)
        .ok_or_else(|| {
            CoreError::invalid("The chosen handoff step no longer exists in that workflow.")
        })?;
    if !is_handoff_step(node) {
        return Err(CoreError::invalid(
            "Choose a step other than a check or end for handoff.",
        ));
    }
    if place(definition, node_id).is_none() {
        return Err(CoreError::invalid("The chosen handoff step has no stage."));
    }
    Ok(node)
}

pub(super) fn missing_stage(definition: &WorkflowDefinition, stage: WorkflowStage) -> String {
    format!(
        "“{}” has no {} stage, which is where this stream is.",
        definition.name,
        stage.name()
    )
}

pub(super) fn has_flow(definition: &WorkflowDefinition) -> bool {
    definition
        .attached
        .as_ref()
        .is_some_and(|attached| attached.start.is_some())
        || !definition.nodes.is_empty()
}

pub(super) fn state_action_rule<'a>(
    definition: &'a WorkflowDefinition,
    rule_id: &str,
) -> Option<&'a StateActionRule> {
    definition
        .attached
        .as_ref()?
        .state_actions
        .iter()
        .find(|rule| rule.id == rule_id)
}

pub(crate) fn load(conn: &Connection, id: StreamRunId) -> Result<StreamRun, CoreError> {
    conn.query_row(
        "SELECT run_json FROM stream_runs WHERE id = ?1",
        [id],
        |row| db::json_column(row, 0),
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Workflow run", &id))
}

pub(crate) fn active(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<StreamRun>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE stream_id = ?1 AND active = 1",
            [stream_id],
            |row| db::json_column(row, 0),
        )
        .optional()?)
}

/// The stream's current run, or its last one.
pub(crate) fn latest(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<StreamRun>, CoreError> {
    let mut run: Option<StreamRun> = conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE stream_id = ?1
             ORDER BY active DESC, started_at DESC, rowid DESC LIMIT 1",
            [stream_id],
            |row| db::json_column(row, 0),
        )
        .optional()?;
    if let Some(run) = &mut run {
        if run.state() == StreamRunState::Ready {
            run.set_note(waiting_reason(conn, run)?);
        } else if let Some(reminder) = run.handoff_reminder() {
            run.set_note(Some(reminder));
        }
    }
    Ok(run)
}

/// Attaches a workflow to a stream that was just created, in Planning (or with
/// no cursor for a pure state-action workflow).
pub(super) fn attach_new(
    conn: &Connection,
    id: ActionId,
    stream: &Stream,
    workflow_id: WorkflowId,
    now: Timestamp,
) -> Result<(), CoreError> {
    // A paused or archived workflow can't be attached, even as the default.
    if store::require(conn, workflow_id)?.state != WorkflowState::Enabled {
        return Ok(());
    }
    let Some(approved) = approved(conn, workflow_id)? else {
        return Ok(());
    };
    let node = if has_flow(&approved.definition) {
        let Some(node) = starting_node(&approved.definition, WorkflowStage::Planning) else {
            return Ok(());
        };
        Some(node.to_owned())
    } else {
        None
    };
    let run = StreamRun::new(stream.id, approved, node.as_deref(), now);
    insert(conn, &run, Some(id), now)
}

/// After a stream moves to another repository (or out of any repository) before
/// any work, puts the new repository's default (`to_default`) in place of a
/// workflow that came with the old repository, or of one that's only for
/// another repository. When moving to no repository (`to_default` is `None`),
/// ends such a run instead, unless a person stopped it. A workflow a person
/// chose that still fits, or one that has started work, stays. A stop carries
/// over to the new run.
pub(super) fn follow_repository_default(
    conn: &Connection,
    id: ActionId,
    stream: &Stream,
    to_default: Option<WorkflowId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let Some(mut run) = active(conn, stream.id)? else {
        return match to_default {
            Some(workflow) => attach_new(conn, id, stream, workflow, now),
            None => Ok(()),
        };
    };
    if run.person_started() && run.state() == StreamRunState::Ready {
        return Err(CoreError::invalid(
            "A workflow step is waiting to start. Stop it before changing repositories.",
        ));
    }
    let untouched = run.state() != StreamRunState::Running
        && run.steps.is_empty()
        && run.planning_session_id.is_none()
        && run.switch_to().is_none();
    let replaceable = run.origin == RunOrigin::Default
        || !run.definition.matches_repository(stream.repository_id);
    if !untouched || !replaceable || to_default == Some(run.workflow_id) {
        return Ok(());
    }
    let Some(to_default) = to_default else {
        if run.held() {
            return Ok(());
        }
        run.replace("Moved out of its repository.".to_owned(), now);
        return save(conn, &run, Some(id), now);
    };
    // A paused or archived workflow can't be attached, even as the default.
    if store::require(conn, to_default)?.state != WorkflowState::Enabled {
        return Ok(());
    }
    let Some(next) = approved(conn, to_default)? else {
        return Ok(());
    };
    let node = if has_flow(&next.definition) {
        let stage = run.stage().unwrap_or(WorkflowStage::Planning);
        let node = starting_node(&next.definition, stage)
            .ok_or_else(|| CoreError::invalid(missing_stage(&next.definition, stage)))?;
        Some(node.to_owned())
    } else {
        None
    };
    let _fresh = replace_at(conn, &mut run, next, node.as_deref(), Some(id), now)?;
    Ok(())
}

/// Attaches the repository's default workflow to a pull request stream that
/// doesn't have an active run yet (own PR → own-stream default at `PullRequest`;
/// teammate PR → teammate-PR default). After a run that a Closed port
/// ended, a pull request that `just_opened` (reopened, or newly attached to
/// the stream) brings back that run's workflow, or the default if that
/// workflow is off or no longer fits. Returns whether it did, attached
/// again or not, so the caller brings back the stream that run may have
/// archived. An open pull request refreshed later attaches nothing to such a
/// stream, so a stream archived since then gets no run behind its back.
pub(crate) fn attach_for_pull_request(
    conn: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    pull: &PullRequestSnapshot,
    just_opened: bool,
    now: Timestamp,
) -> Result<bool, CoreError> {
    if stream.repository_id.is_none() || pull.state != PullRequestState::Open {
        return Ok(false);
    }
    let existing = active(conn, stream.id)?;
    let after_closed_exit = existing.is_none()
        && last_run(conn, stream.id)?.is_some_and(|last| last.ended_at_closed_exit());
    if after_closed_exit && !just_opened {
        return Ok(false);
    }
    if after_closed_exit && resume_last(conn, action_id, stream, true, now)? {
        return Ok(true);
    }
    attach_default_for_pull_request(conn, action_id, stream, pull, existing, now)?;
    Ok(after_closed_exit)
}

fn attach_default_for_pull_request(
    conn: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    pull: &PullRequestSnapshot,
    existing: Option<StreamRun>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let workflow_id = if pull.is_yours() {
        if existing.is_some() {
            return Ok(());
        }
        super::attached_view::default_workflow(conn, stream.repository_id)?
    } else {
        let should_switch = existing.as_ref().is_some_and(|run| {
            run.steps.is_empty()
                && run.state() == StreamRunState::NeedsYou
                && run.stage() == Some(WorkflowStage::Planning)
        });
        if existing.is_some() && !should_switch {
            return Ok(());
        }
        super::attached_view::default_review_workflow(conn, stream.repository_id)?
    };
    if store::require(conn, workflow_id)?.state != WorkflowState::Enabled {
        return Ok(());
    }
    let Some(approved) = approved(conn, workflow_id)? else {
        return Ok(());
    };
    let node = if has_flow(&approved.definition) {
        let Some(node) = starting_node(&approved.definition, WorkflowStage::PullRequest) else {
            return Ok(());
        };
        Some(node.to_owned())
    } else {
        None
    };
    if let Some(mut previous) = existing {
        if previous.workflow_id == workflow_id {
            return Ok(());
        }
        let _fresh = replace_at(
            conn,
            &mut previous,
            approved,
            node.as_deref(),
            action_id,
            now,
        )?;
        return Ok(());
    }
    let run = StreamRun::new(stream.id, approved, node.as_deref(), now);
    insert(conn, &run, action_id, now)
}

/// What each stream's run is doing, for readiness. Waiting at a step that's
/// normally a person's isn't a reason of its own: the stream's other facts
/// already say what to do there.
pub(crate) fn activity(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<std::collections::HashMap<StreamId, RunActivity>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    // Skip deserializing full workflow definitions for runs calmly waiting at `needs_you`.
    // The last branch matches the manual builds that `StreamRun` recognizes.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT run_json FROM stream_runs
         WHERE active = 1 {filter}
           AND (
             json_extract(run_json, '$.state') IN ('ready', 'running')
             OR (
               json_extract(run_json, '$.state') = 'needs_you'
               AND (
                 json_extract(run_json, '$.detail') IS NOT NULL
                 OR (
                   json_extract(run_json, '$.activeStateAction') IS NULL
                   AND json_extract(run_json, '$.steps[#-1].status') = 'succeeded'
                   AND json_extract(run_json, '$.steps[#-1].sessionId') IS NOT NULL
                   AND json_extract(run_json, '$.steps[#-1].nodeId') = json_extract(run_json, '$.cursor')
                   AND json_extract(run_json, '$.steps[#-1].visit') = json_extract(run_json, '$.visit')
                 )
               )
             )
           )
         ORDER BY started_at, id"
    ))?;
    let mut activity = std::collections::HashMap::new();
    for run in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        db::json_column::<StreamRun>(row, 0)
    })? {
        let run = run?;
        let step = || -> Result<String, CoreError> {
            Ok(run
                .active_node()?
                .map_or_else(|| run.definition.name.clone(), |node| node.label.clone()))
        };
        let doing = match (run.state(), run.detail()) {
            (StreamRunState::Ready | StreamRunState::Running, _) => RunActivity::Busy(step()?),
            (StreamRunState::NeedsYou, Some(reason)) => RunActivity::Stopped(reason.to_owned()),
            (StreamRunState::NeedsYou, None) if run.is_manual_build() => RunActivity::ManualBuild {
                run_id: run.id,
                visit: run.visit,
                step: step()?,
                review: next_review(&run),
            },
            _ => continue,
        };
        let _previous = activity.insert(run.stream_id, doing);
    }
    Ok(activity)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunActivity {
    /// Running this step, or about to.
    Busy(String),
    /// Stopped for this reason, and needs a person.
    Stopped(String),
    /// A manual session moved this run into Build; the person says when it's ready.
    ManualBuild {
        run_id: StreamRunId,
        visit: u32,
        /// The step's label, as an agent working in it shows.
        step: String,
        /// The agent review that comes next, if one does.
        review: Option<NextReview>,
    },
}

/// The agent review step that follows Build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NextReview {
    /// It starts on its own once the run gets there.
    pub automatic: bool,
    /// Its own agent, if it names one.
    pub provider: Option<SessionProvider>,
}

/// The agent review the run goes to next from where it is, if it does.
pub(crate) fn next_review(run: &StreamRun) -> Option<NextReview> {
    let next = run.target("next")?;
    let node = run.definition.nodes.iter().find(|node| node.id == next)?;
    let NodeBody::AgentTask {
        purpose: Some(AgentTaskKind::LocalReview),
        provider,
        ..
    } = &node.body
    else {
        return None;
    };
    Some(NextReview {
        automatic: place(&run.definition, &next).is_some_and(|place| place.automatic),
        provider: *provider,
    })
}

/// How a person moves on from a Build they did in a session. Without a GitHub
/// remote, it's named for the agent review that follows, and starts it.
pub(crate) fn ready_for_review(
    (run_id, visit): (StreamRunId, u32),
    review: Option<NextReview>,
    local_only: bool,
    default_agent: SessionProvider,
) -> (String, Action) {
    let review = review.filter(|_| local_only);
    let agent = review
        .filter(|review| !review.automatic)
        .map(|review| StepAgent {
            provider: review.provider.unwrap_or(default_agent),
            ..StepAgent::default()
        });
    let name = if review.is_some() {
        "Agent review"
    } else {
        "Ready for review"
    };
    (
        name.to_owned(),
        Action::ContinueStreamRun {
            run_id,
            visit,
            choice: StreamRunChoice::Follow {
                port: "next".to_owned(),
                agent,
            },
        },
    )
}

/// Outcome of advancing an attached workflow from a completed build classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutoAdvance {
    Unchanged,
    Waiting,
    Ready,
}

/// Whether `session_id` is Plan's: one Plan started, with or without a run,
/// or one it continued for the stream's current run.
pub(crate) fn is_planning_session(
    conn: &Connection,
    stream_id: StreamId,
    session_id: SessionId,
) -> Result<bool, CoreError> {
    Ok(
        crate::sessions::store::is_planning_session(conn, session_id)?
            || active(conn, stream_id)?
                .is_some_and(|run| run.planning_session_id == Some(session_id)),
    )
}

/// Ends Planning the first time a session changes code, as if it had called
/// `start_building`. A local review's or Plan's own session never does.
pub(crate) fn observe_session_code_change(
    conn: &Connection,
    session_id: SessionId,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let session = crate::sessions::store::require_session(conn, session_id)?;
    if matches!(session.task, Some(AgentTask::LocalReview { .. })) {
        return Ok(false);
    }
    start_building(conn, session.stream_id, session_id, None, now)
}

/// The person updated the pull request: a run waiting for that moves on now
/// instead of on the runner's next pass.
pub(crate) fn leave_update_step(
    conn: &Connection,
    action_id: ActionId,
    stream_id: StreamId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let Some(mut run) = active(conn, stream_id)? else {
        return Ok(());
    };
    let waiting = run.state() == StreamRunState::NeedsYou
        && !run.asked_about_close()
        && run.active_state_action().is_none()
        && run.cursor_node().is_some_and(|node| {
            matches!(
                node.body,
                NodeBody::YourTurn {
                    task: PersonTask::UpdatePullRequest
                }
            )
        });
    let Some(next) = run.target("next").filter(|_| waiting) else {
        return Ok(());
    };
    // The pull request was updated, which is where the person checks
    // automatic fixes.
    run.unchecked_fixes = None;
    run.enter(&next);
    settle(conn, &mut run, Some(action_id), now)
}

/// A session in the stream is building: the stream leaves Planning, and an
/// attached run waiting at Planning moves to Build with this session on it.
/// Plan's own session, an Issue stream, and a stream with a pull request
/// change nothing. Returns whether anything moved.
pub(crate) fn start_building(
    conn: &Connection,
    stream_id: StreamId,
    session_id: SessionId,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    if db::require_stream(conn, stream_id)?.kind == crate::domain::StreamKind::Issue
        || is_planning_session(conn, stream_id, session_id)?
        || crate::pulls::store::for_stream(conn, stream_id)?.is_some()
    {
        return Ok(false);
    }
    let run = active(conn, stream_id)?;
    let moved_run = match run {
        Some(run) => enter_build_from_planning(conn, run, session_id, action_id, now)?,
        None => false,
    };
    let was_planning = crate::stream_workflow::is_planning(conn, stream_id)?;
    crate::stream_workflow::observe_build_started(conn, stream_id, action_id, now)?;
    Ok(moved_run || was_planning)
}

/// A stream that became an Issue plans again: its run goes back to the
/// workflow's Planning step, unless a step is running. Returns whether it
/// moved.
pub(crate) fn return_to_planning(
    conn: &Connection,
    stream_id: StreamId,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let Some(mut run) = active(conn, stream_id)? else {
        return Ok(false);
    };
    if run.state() != StreamRunState::NeedsYou
        || run
            .cursor_node()
            .is_some_and(|node| matches!(node.body, NodeBody::Planning))
    {
        return Ok(false);
    }
    let Some(planning) = starting_node(&run.definition, WorkflowStage::Planning).map(str::to_owned)
    else {
        return Ok(false);
    };
    run.move_to(&planning, None, false)?;
    save(conn, &run, action_id, now)?;
    Ok(true)
}

/// Moves a run waiting at Planning into its Build step, recording `session_id`
/// on Build. It stays in Build until the person marks it ready for review (or
/// workflow suggestions advance it).
fn enter_build_from_planning(
    conn: &Connection,
    mut run: StreamRun,
    session_id: SessionId,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    if run.state() != StreamRunState::NeedsYou
        || run.held()
        || !run
            .cursor_node()
            .is_some_and(|node| matches!(node.body, NodeBody::Planning))
    {
        return Ok(false);
    }
    let Some(build_id) = run.target("build") else {
        return Ok(false);
    };
    if place(&run.definition, &build_id).is_none_or(|p| p.stage != WorkflowStage::Build) {
        return Ok(false);
    }
    run.enter_manual_build(session_id, now)?;
    save(conn, &run, action_id, now)?;
    Ok(true)
}

/// Automatically moves a Planning or manually-entered Build run into Agent review
/// once Workflow suggestions observes a completed build. An Issue stays at
/// Planning whatever its sessions do.
pub(crate) fn advance_from_completed_build(
    conn: &Connection,
    stream_id: StreamId,
    session_id: SessionId,
    now: Timestamp,
) -> Result<AutoAdvance, CoreError> {
    let Some(mut run) = active(conn, stream_id)? else {
        return Ok(AutoAdvance::Unchanged);
    };
    if run.state() != StreamRunState::NeedsYou
        || run.held()
        || db::require_stream(conn, stream_id)?.kind == crate::domain::StreamKind::Issue
    {
        return Ok(AutoAdvance::Unchanged);
    }
    let working: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND state IN {SESSION_WORKING_STATES})"
        ),
        [stream_id],
        |row| row.get(0),
    )?;
    if working || crate::pulls::store::for_stream(conn, stream_id)?.is_some() {
        return Ok(AutoAdvance::Unchanged);
    }
    if run.is_manual_build() {
        let next_is_review = run.target("next").filter(|target| {
            place(&run.definition, target).is_some_and(|p| p.stage == WorkflowStage::LocalReview)
        });
        let Some(review_node) = next_is_review.or_else(|| local_review_node(&run)) else {
            return Ok(AutoAdvance::Unchanged);
        };
        run.leave_for("next", &review_node);
    } else if run
        .cursor_node()
        .is_some_and(|node| matches!(node.body, NodeBody::Planning))
    {
        // Plan's own session wrote a plan, not a build.
        if run.planning_session_id == Some(session_id) {
            return Ok(AutoAdvance::Unchanged);
        }
        let Some(review_node) = local_review_node(&run) else {
            return Ok(AutoAdvance::Unchanged);
        };
        let builds = run.target("build").is_some_and(|target| {
            target != review_node
                && place(&run.definition, &target).is_some_and(|p| p.stage == WorkflowStage::Build)
        });
        if builds {
            run.enter_manual_build(session_id, now)?;
            run.leave_for("next", &review_node);
        } else {
            run.record_planned(now);
            run.leave_for("build", &review_node);
        }
        crate::stream_workflow::observe_build_started(conn, stream_id, None, now)?;
    } else {
        return Ok(AutoAdvance::Unchanged);
    }
    save(conn, &run, None, now)?;
    Ok(if run.state() == StreamRunState::Ready {
        AutoAdvance::Ready
    } else {
        AutoAdvance::Waiting
    })
}

fn resumes_implementation(conn: &Connection, run: &StreamRun) -> Result<bool, CoreError> {
    Ok(matches!(
        run.stage(),
        Some(WorkflowStage::Build | WorkflowStage::LocalReview)
    ) && crate::stream_workflow::stored_decision(conn, run.stream_id)?
        == Some(StreamWorkflowStage::Findings))
}

fn local_review_node(run: &StreamRun) -> Option<String> {
    let node_id = starting_node(&run.definition, WorkflowStage::LocalReview)?;
    let node = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == node_id)?;
    matches!(
        node.body,
        NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::LocalReview),
            ..
        }
    )
    .then(|| node_id.to_owned())
}

fn all_active(conn: &Connection) -> Result<Vec<StreamRun>, CoreError> {
    let mut statement =
        conn.prepare("SELECT run_json FROM stream_runs WHERE active = 1 ORDER BY started_at, id")?;
    Ok(statement
        .query_map([], |row| db::json_column(row, 0))?
        .collect::<Result<_, _>>()?)
}

/// Minimal view of an active saved run for the runner's read-only pass, skipping
/// workflow node definitions, prompts, and edges so idle passes don't allocate them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveRunProbe {
    id: StreamRunId,
    stream_id: StreamId,
    definition: ProbeDefinition,
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    active_state_action: Option<String>,
    #[serde(default)]
    state_action_fingerprints: BTreeMap<String, String>,
    state: StreamRunState,
    #[serde(default)]
    detail: Option<String>,
    held: bool,
    asked_about_close: bool,
    #[serde(default)]
    steps: Vec<ProbeStep>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeDefinition {
    #[serde(default)]
    attached: Option<ProbeAttached>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeAttached {
    #[serde(default)]
    nodes: BTreeMap<String, ProbeAttachedNode>,
    #[serde(default)]
    state_actions: Vec<ProbeStateActionRule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeAttachedNode {
    stage: WorkflowStage,
    #[serde(default)]
    starts_stage: bool,
    #[serde(default)]
    while_changed: bool,
    #[serde(default)]
    time_limit_minutes: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeStateActionRule {
    id: String,
    state: crate::readiness::RuleId,
    automatic: bool,
    #[serde(default)]
    time_limit_minutes: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProbeStep {
    status: StreamStepStatus,
    automatic: bool,
    started_at: Timestamp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunAction {
    AdvanceNow,
    CheckOutsideLock,
}

impl ActiveRunProbe {
    const fn is_active(&self) -> bool {
        matches!(
            self.state,
            StreamRunState::Ready | StreamRunState::Running | StreamRunState::NeedsYou
        )
    }

    fn place(&self) -> Option<&ProbeAttachedNode> {
        let cursor = self.cursor.as_deref()?;
        self.definition.attached.as_ref()?.nodes.get(cursor)
    }

    fn has_automatic_state_action(&self) -> bool {
        self.definition
            .attached
            .as_ref()
            .is_some_and(|attached| attached.state_actions.iter().any(|rule| rule.automatic))
    }

    fn is_running_automatic_step(&self) -> bool {
        self.state == StreamRunState::Running
            && self.steps.last().is_some_and(|step| step.automatic)
    }

    /// Whether code changes after a clean review could return this run to its
    /// review check. A cheap stand-in for [`StreamRun::review_check_for_rework`];
    /// the full graph and git checks run outside the lock.
    fn may_need_rework(&self) -> bool {
        self.state == StreamRunState::NeedsYou
            && !self.held
            && !self.asked_about_close
            && self.detail.is_none()
            && self.active_state_action.is_none()
            && self.place().is_some_and(|place| {
                (place.stage == WorkflowStage::LocalReview && !place.starts_stage)
                    || (place.stage == WorkflowStage::PullRequest && place.while_changed)
            })
    }

    fn needs_workflow_tracking(&self) -> bool {
        let waits_for_update = self.state == StreamRunState::NeedsYou
            && self.place().is_some_and(|place| place.while_changed);
        self.state != StreamRunState::Running
            && self.active_state_action.is_none()
            && (self.place().is_some_and(|place| {
                !matches!(
                    place.stage,
                    WorkflowStage::PullRequest | WorkflowStage::Done
                )
            }) || waits_for_update)
    }

    fn pr_transition_action(&self, pull: Option<PullRequestState>) -> Option<RunAction> {
        match pull {
            Some(PullRequestState::Merged) => Some(RunAction::AdvanceNow),
            Some(PullRequestState::Closed) if !self.asked_about_close => {
                Some(RunAction::AdvanceNow)
            }
            Some(PullRequestState::Open) if self.needs_workflow_tracking() => {
                Some(RunAction::CheckOutsideLock)
            }
            Some(PullRequestState::Open) if self.asked_about_close => Some(RunAction::AdvanceNow),
            Some(PullRequestState::Closed | PullRequestState::Open) | None => None,
        }
    }

    fn maybe_timed_out(&self, now: Timestamp) -> bool {
        if self.state != StreamRunState::Running {
            return false;
        }
        let Some(step) = self
            .steps
            .last()
            .filter(|step| step.status == StreamStepStatus::Running && step.automatic)
        else {
            return false;
        };
        let minutes = self
            .active_state_action
            .as_deref()
            .and_then(|rule_id| {
                self.definition
                    .attached
                    .as_ref()?
                    .state_actions
                    .iter()
                    .find(|rule| rule.id == rule_id)
                    .and_then(|rule| rule.time_limit_minutes)
            })
            .or_else(|| self.place().and_then(|place| place.time_limit_minutes))
            .unwrap_or(super::stream_run::DEFAULT_TIME_LIMIT_MINUTES);
        let deadline = step.started_at.plus_millis(i64::from(minutes) * 60_000);
        now >= deadline
    }
}

fn all_active_probes(
    conn: &Connection,
) -> Result<Vec<(ActiveRunProbe, Option<PullRequestState>)>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT sr.run_json, pr.state
         FROM stream_runs sr
         LEFT JOIN pull_requests pr ON pr.stream_id = sr.stream_id
         WHERE sr.active = 1
         ORDER BY sr.started_at, sr.id",
    )?;
    Ok(statement
        .query_map([], |row| Ok((db::json_column(row, 0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

fn eligible_automatic_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<HashSet<StreamId>, CoreError> {
    if stream_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids_json = serde_json::to_string(stream_ids)?;
    let mut statement = conn.prepare_cached(&format!(
        "SELECT s.id
         FROM streams s
         WHERE s.id IN (SELECT value FROM json_each(?1))
           AND s.kind != 'issue'
           AND s.attention != 'done'
           AND NOT EXISTS (
               SELECT 1 FROM environments e WHERE e.stream_id = s.id AND e.state = 'retired'
           )
           AND NOT EXISTS (
               SELECT 1 FROM sessions sess
               WHERE sess.stream_id = s.id AND sess.ended_at IS NULL
                 AND sess.state IN {SESSION_WORKING_STATES}
           )
           AND NOT EXISTS (
               SELECT 1 FROM workflow_runs wr
               WHERE wr.stream_id = s.id
                 AND wr.status IN {WORKFLOW_EXECUTING_STATUSES}
           )"
    ))?;
    Ok(statement
        .query_map([ids_json], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn rearm_probe_fingerprints(
    conn: &Connection,
    probe: &mut ActiveRunProbe,
    context: &crate::queries::StreamRuleContext,
    now: Timestamp,
    errors: &mut Vec<String>,
) {
    let Some(attached) = probe.definition.attached.as_ref() else {
        return;
    };
    let mut cleared = Vec::new();
    for rule_id in probe.state_action_fingerprints.keys() {
        let holds = match attached
            .state_actions
            .iter()
            .find(|rule| &rule.id == rule_id)
            .map(|rule| context.automatic_rule_holds(conn, rule.state))
            .transpose()
        {
            Ok(Some(holds)) => holds,
            Ok(None) => false,
            Err(error) => {
                errors.push(error.to_string());
                return;
            }
        };
        if !holds {
            cleared.push(rule_id.clone());
        }
    }
    if cleared.is_empty() {
        return;
    }
    match load(conn, probe.id).and_then(|mut run| {
        if run.is_active() {
            for rule_id in &cleared {
                let _removed = run.state_action_fingerprints.remove(rule_id);
            }
            save(conn, &run, None, now)?;
        }
        Ok(())
    }) {
        Ok(()) => {
            for rule_id in &cleared {
                let _removed = probe.state_action_fingerprints.remove(rule_id);
            }
        }
        Err(error) => errors.push(error.to_string()),
    }
}

fn probe_has_matching_state_action(
    conn: &Connection,
    probe: &ActiveRunProbe,
    context: &crate::queries::StreamRuleContext,
) -> Result<bool, CoreError> {
    if context.summary().effective_attention != Attention::Active {
        return Ok(false);
    }
    let Some(attached) = probe.definition.attached.as_ref() else {
        return Ok(false);
    };
    for rule in &attached.state_actions {
        if !rule.automatic {
            continue;
        }
        if !context.automatic_rule_holds(conn, rule.state)? {
            continue;
        }
        let fingerprint =
            state_action_fingerprint_with_pull(conn, probe.stream_id, rule.state, context.pull())?;
        if probe.state_action_fingerprints.get(&rule.id) == Some(&fingerprint) {
            continue;
        }
        return Ok(true);
    }
    Ok(false)
}

/// Streams calmly parked after a completed review, with no active session or
/// workflow run, so the runner only probes git where rework can actually move
/// the run.
fn rework_eligible_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<HashSet<StreamId>, CoreError> {
    if stream_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids_json = serde_json::to_string(stream_ids)?;
    let mut statement = conn.prepare_cached(&format!(
        "SELECT s.id
         FROM streams s
         WHERE s.id IN (SELECT value FROM json_each(?1))
           AND s.kind != 'issue'
           AND s.attention != 'done'
           AND EXISTS (
               SELECT 1 FROM environments e WHERE e.stream_id = s.id AND e.state != 'retired'
           )
           AND NOT EXISTS (
               SELECT 1 FROM sessions sess
               WHERE sess.stream_id = s.id AND sess.ended_at IS NULL
                 AND sess.state IN {SESSION_WORKING_STATES}
           )
           AND NOT EXISTS (
               SELECT 1 FROM workflow_runs wr
               WHERE wr.stream_id = s.id
                 AND wr.status IN {WORKFLOW_EXECUTING_STATUSES}
           )
           AND (
               SELECT cr.status FROM code_reviews cr
               WHERE cr.stream_id = s.id
                 AND cr.kind = 'review'
                 AND cr.comments_cleared_at IS NULL
               ORDER BY cr.created_at DESC, cr.rowid DESC
               LIMIT 1
           ) = 'completed'"
    ))?;
    Ok(statement
        .query_map([ids_json], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Streams the runner pass found eligible for a closer look.
struct ProbeStreams {
    /// Waiting runs whose automatic state actions may start.
    auto_eligible: HashSet<StreamId>,
    /// Waiting runs, with no pull request, whose stream was merged locally.
    merged_locally: HashSet<StreamId>,
    /// Waiting runs, with no pull request, parked after a completed review.
    rework_eligible: HashSet<StreamId>,
}

fn classify_probe_action(
    conn: &Connection,
    probe: &ActiveRunProbe,
    pull_state: Option<PullRequestState>,
    streams: &ProbeStreams,
    contexts: &std::collections::HashMap<StreamId, crate::queries::StreamRuleContext>,
    now: Timestamp,
    errors: &mut Vec<String>,
) -> Option<RunAction> {
    if let Some(transition) = probe.pr_transition_action(pull_state) {
        return Some(transition);
    }
    // Without a pull request, a local merge finishes the run and code changes
    // after a clean review return it to its review check. Both need git, so
    // they're checked outside the lock.
    if pull_state.is_none()
        && probe.state == StreamRunState::NeedsYou
        && (streams.merged_locally.contains(&probe.stream_id)
            || streams.rework_eligible.contains(&probe.stream_id))
    {
        return Some(RunAction::CheckOutsideLock);
    }
    match probe.state {
        StreamRunState::Ready => Some(RunAction::CheckOutsideLock),
        StreamRunState::Running => probe
            .maybe_timed_out(now)
            .then_some(RunAction::CheckOutsideLock),
        StreamRunState::NeedsYou if streams.auto_eligible.contains(&probe.stream_id) => {
            let Some(context) = contexts.get(&probe.stream_id) else {
                errors.push(CoreError::not_found("Stream", &probe.stream_id).to_string());
                return None;
            };
            match probe_has_matching_state_action(conn, probe, context) {
                Ok(true) => Some(RunAction::AdvanceNow),
                Ok(false) => None,
                Err(error) => {
                    errors.push(error.to_string());
                    None
                }
            }
        }
        StreamRunState::NeedsYou | StreamRunState::Finished | StreamRunState::Replaced => None,
    }
}

pub(crate) fn approved(
    conn: &Connection,
    id: WorkflowId,
) -> Result<Option<ApprovedWorkflow>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT revision, definition_json FROM workflow_approvals WHERE workflow_id = ?1",
            [id],
            |row| {
                Ok(ApprovedWorkflow {
                    revision: row.get(0)?,
                    definition: db::json_column(row, 1)?,
                })
            },
        )
        .optional()?)
}

fn record(
    conn: &Connection,
    run: &StreamRun,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let repository_id = db::require_stream(conn, run.stream_id)?.repository_id;
    db::insert_event(
        conn,
        &Event {
            id: EventId::generate(),
            stream_id: Some(run.stream_id),
            repository_id,
            action_id,
            payload: EventPayload::StreamRunChanged {
                workflow_id: run.workflow_id,
                run_id: run.id,
                state: run.state(),
                node_id: run.step_id(),
            },
            occurred_at: now,
        },
    )
}

fn insert(
    conn: &Connection,
    run: &StreamRun,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO stream_runs (id, stream_id, workflow_id, active, started_at, run_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            run.id,
            run.stream_id,
            run.workflow_id,
            run.is_active(),
            run.started_at,
            serde_json::to_string(run)?
        ],
    )?;
    record(conn, run, action_id, now)
}

fn save(
    conn: &Connection,
    run: &StreamRun,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let previous = load(conn, run.id)?;
    let session = run
        .steps
        .last()
        .filter(|step| step.status == StreamStepStatus::Running)
        .and_then(|step| step.session_id);
    let _rows = conn.execute(
        "UPDATE stream_runs SET active = ?2, session_id = ?3, run_json = ?4 WHERE id = ?1",
        params![
            run.id,
            run.is_active(),
            session,
            serde_json::to_string(run)?
        ],
    )?;
    if previous.state() != run.state() || previous.visit != run.visit {
        record(conn, run, action_id, now)?;
    }
    Ok(())
}

/// Ends the run in favor of `next`, starting at `node`. The old run stays as
/// history, and the new one counts its loops from nothing.
fn replace_at(
    conn: &Connection,
    run: &mut StreamRun,
    next: ApprovedWorkflow,
    node: Option<&str>,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<StreamRun, CoreError> {
    run.replace(format!("Switched to “{}”.", next.definition.name), now);
    save(conn, run, action_id, now)?;
    let mut fresh = StreamRun::new(run.stream_id, next, node, now);
    // The edits are still in the worktree, unchecked, whatever runs next.
    fresh.unchecked_fixes = run.unchecked_fixes;
    if run.held() {
        fresh.hold(STOPPED);
    }
    insert(conn, &fresh, action_id, now)?;
    Ok(fresh)
}

/// Where a newly chosen workflow starts, from the stream's tracked stage.
fn attach_stage(previous: Option<&StreamRun>, tracking: Tracking) -> WorkflowStage {
    let stage = match previous {
        _ if tracking.pull == Some(PullRequestState::Open) => tracking.stage,
        Some(run) => run.stage(),
        // Nothing decided, or still planning. Code changes alone don't end
        // Planning.
        None if tracking
            .decision
            .is_none_or(|decision| decision == StreamWorkflowStage::Planning) =>
        {
            Some(WorkflowStage::Planning)
        }
        None => tracking.stage,
    }
    .unwrap_or(WorkflowStage::Planning);
    if tracking.merged_locally {
        return WorkflowStage::Done;
    }
    // Done without a pull request means it was never built (the old Findings
    // only), so it's planned again rather than starting at "Merged".
    if stage == WorkflowStage::Done && tracking.pull.is_none() {
        WorkflowStage::Planning
    } else {
        stage
    }
}

/// The stage decision a handoff to a chosen step at `stage` records, if the
/// stored `decision` doesn't already match it.
fn handoff_decision(
    stage: WorkflowStage,
    decision: Option<StreamWorkflowStage>,
) -> Option<StreamWorkflowStage> {
    if stage == WorkflowStage::Planning {
        (decision != Some(StreamWorkflowStage::Planning)).then_some(StreamWorkflowStage::Planning)
    } else {
        decision
            .is_none_or(|decision| {
                matches!(
                    decision,
                    StreamWorkflowStage::Planning | StreamWorkflowStage::Findings
                )
            })
            .then_some(StreamWorkflowStage::Implement)
    }
}

/// Saves a run whose step just ended, making the switch that waited for it.
fn settle(
    conn: &Connection,
    run: &mut StreamRun,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    if let Some(QueuedSwitch {
        workflow: next,
        node: switch_node,
        launch_access: switch_launch_access,
    }) = run.take_switch()
    {
        let stage = run.stage();
        let explicit = switch_node.is_some();
        let target_node = if has_flow(&next.definition) {
            match switch_node {
                Some(node_id) if check_handoff_node(&next.definition, &node_id).is_ok() => {
                    Some(Some(node_id))
                }
                Some(_) => None,
                None => stage
                    .and_then(|stage| starting_node(&next.definition, stage))
                    .or_else(|| next.definition.attached.as_ref()?.start.as_deref())
                    .map(|node| Some(node.to_owned())),
            }
        } else {
            Some(None)
        };
        if let Some(node) = target_node {
            // A handoff to a chosen step records its stage now, against the
            // decision stored at this point rather than when it was asked for.
            let node_stage = node
                .as_deref()
                .and_then(|id| place(&next.definition, id))
                .map(|place| place.stage);
            if explicit && let Some(node_stage) = node_stage {
                let stored = crate::stream_workflow::stored_decision(conn, run.stream_id)?;
                if let Some(decision) = handoff_decision(node_stage, stored) {
                    let stream = db::require_stream(conn, run.stream_id)?;
                    write_workflow_decision(conn, action_id, &stream, decision, now)?;
                }
            }
            // The new workflow's step could repeat work this one may have
            // done, so it waits for the person too.
            let unfinished = run.steps.last().is_some_and(|step| {
                matches!(
                    step.status,
                    StreamStepStatus::Interrupted | StreamStepStatus::Failed
                )
            });
            if unfinished && !run.held() {
                let mut fresh = replace_at(conn, run, *next, node.as_deref(), action_id, now)?;
                fresh.launch_access = switch_launch_access;
                fresh.hold(
                    "The last step in the previous workflow didn't finish. Check what it did before you continue.",
                );
                return save(conn, &fresh, action_id, now);
            }
            let mut fresh = replace_at(conn, run, *next, node.as_deref(), action_id, now)?;
            if switch_launch_access.forbids_full_access() {
                fresh.launch_access = switch_launch_access;
                return save(conn, &fresh, action_id, now);
            }
            return Ok(());
        }
        // The step led somewhere the chosen workflow doesn't go. The person
        // wanted to leave this workflow, so it doesn't carry on by itself.
        run.hold(format!(
            "Didn't switch. {}",
            stage.map_or_else(
                || format!(
                    "“{}” has no compatible starting step.",
                    next.definition.name
                ),
                |stage| missing_stage(&next.definition, stage),
            )
        ));
    }
    // A run that closed its own stream carries on with its automatic steps,
    // but nothing waits for a person on a closed stream.
    if run.state() == StreamRunState::NeedsYou
        && db::require_stream(conn, run.stream_id)?.attention == Attention::Done
    {
        return end_closed(conn, action_id, run, now);
    }
    save(conn, run, action_id, now)
}

/// Links a session to the step whose action started it. A step stopped while
/// its session was starting keeps the link, so the session can be stopped too.
/// A session started outside the workflow supersedes any earlier stopped error
/// on the stream's run.
pub(crate) fn link_session(
    conn: &Connection,
    action: ActionId,
    session: &Session,
) -> Result<(), CoreError> {
    let run: Option<StreamRun> = conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE action_id = ?1",
            [action],
            |row| db::json_column(row, 0),
        )
        .optional()?;
    if let Some(mut run) = run
        && let Some(step) = run.steps.last_mut()
    {
        step.previous_turn_id = crate::sessions::store::latest_turn(conn, session.id)?;
        step.session_id = Some(session.id);
        let now = step.started_at;
        return save(conn, &run, None, now);
    }
    clear_stopped_detail(conn, session.stream_id, session.updated_at)
}

/// Resuming or starting an agent in the stream supersedes a previous step's
/// stopped error detail, while keeping any closed-PR gate intact.
pub(crate) fn clear_stopped_detail(
    conn: &Connection,
    stream_id: StreamId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let Some(mut run) = active(conn, stream_id)? else {
        return Ok(());
    };
    if run.clear_stopped() {
        save(conn, &run, None, now)?;
    }
    Ok(())
}

/// Observes the session doing a run's current step. Later turns in that
/// session, once the step has ended, belong to the person.
pub(crate) fn settle_for_session(
    conn: &Connection,
    session_id: SessionId,
    state: SessionState,
    detail: Option<&str>,
    now: Timestamp,
) -> Result<(), CoreError> {
    if state.is_active() {
        return Ok(());
    }
    let run: Option<StreamRun> = conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE session_id = ?1 AND active = 1",
            [session_id],
            |row| db::json_column(row, 0),
        )
        .optional()?;
    let Some(mut run) = run else {
        return Ok(());
    };
    // A review or fix that stopped short isn't finished, even if its agent is.
    let checks_review = run.node().is_ok_and(|node| {
        matches!(
            node.body,
            NodeBody::AgentTask {
                purpose: Some(AgentTaskKind::LocalReview | AgentTaskKind::AddressComments),
                ..
            }
        )
    });
    let review: Option<(ReviewStatus, Option<String>)> = if checks_review {
        conn.query_row(
            "SELECT status, detail FROM code_reviews WHERE session_id = ?1
             ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
    } else {
        None
    };
    let checks_result = run.node().is_ok_and(|node| {
        matches!(
            node.body,
            NodeBody::AgentTask {
                result_schema: Some(_),
                ..
            } | NodeBody::AgentTask {
                purpose: Some(AgentTaskKind::PreparePullRequest),
                ..
            }
        )
    });
    let task_result = if checks_result {
        crate::sessions::results::load(conn, session_id)?
    } else {
        None
    };
    let turn_id = crate::sessions::store::latest_turn(conn, session_id)?;
    let started = run.running_step().is_none_or(|step| {
        step.previous_turn_id.is_none() || (turn_id.is_some() && turn_id != step.previous_turn_id)
    });
    let unfinished = review.filter(|(status, _)| *status != ReviewStatus::Completed);
    let invalid_result: Option<Option<String>> =
        if checks_result && state == SessionState::Idle && started {
            match task_result {
                Some(result)
                    if result.status == crate::sessions::TaskResultStatus::Valid
                        && result.turn_id.is_some()
                        && result.turn_id == turn_id =>
                {
                    None
                }
                Some(result) => Some(result.error),
                None => Some(Some(
                    "The task turn produced no structured result.".to_owned(),
                )),
            }
        } else {
            None
        };
    if state == SessionState::Idle
        && started
        && unfinished.is_none()
        && invalid_result.is_none()
        && let Some(node) = run.active_node()?
        && let Some(provider) = unchecked_fix_provider(conn, session_id, turn_id.as_deref(), node)?
    {
        run.unchecked_fixes = Some(provider);
    }
    let detail = detail
        .map(ToOwned::to_owned)
        .or_else(|| unfinished.as_ref().and_then(|(_, detail)| detail.clone()))
        .or_else(|| invalid_result.as_ref().and_then(Clone::clone));
    let status = match state {
        SessionState::Idle if !started || unfinished.is_some() || invalid_result.is_some() => {
            StreamStepStatus::Failed
        }
        SessionState::Idle => StreamStepStatus::Succeeded,
        SessionState::Interrupted => StreamStepStatus::Interrupted,
        SessionState::Starting
        | SessionState::Working
        | SessionState::WaitingForApproval
        | SessionState::WaitingForInput
        | SessionState::Failed => StreamStepStatus::Failed,
    };
    run.complete(status, detail, now)?;
    settle(conn, &mut run, None, now)
}

/// The agent of an automatic Claude Code or Pi fix step whose last turn
/// doesn't show the repository's checks passing on what it left behind: they
/// failed, never ran, or couldn't (no command sandbox on this computer). The
/// run then reminds the person before the pull request.
fn unchecked_fix_provider(
    conn: &Connection,
    session_id: SessionId,
    turn_id: Option<&str>,
    node: &WorkflowNode,
) -> Result<Option<SessionProvider>, CoreError> {
    if !matches!(
        node.body,
        NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::AddressComments),
            ..
        }
    ) {
        return Ok(None);
    }
    let session = crate::sessions::store::require_session(conn, session_id)?;
    if !crate::sessions::policy::sandboxes_commands(&session.execution_policy, session.provider) {
        return Ok(None);
    }
    let items = crate::sessions::store::items_for_session(conn, session_id)?;
    let turn = items
        .iter()
        .filter(|record| Some(record.turn_id.as_str()) == turn_id)
        .map(|record| &record.item);
    Ok((!crate::sessions::checks::passed(turn)).then_some(session.provider))
}

/// Ends the stream's run when the stream closes (Done, cancelled or
/// archived), so nothing waits on a stream nobody is working on. A step still
/// running is interrupted: it may have done some of its work. A run whose own
/// step is closing the stream (Mark done, or an end step that resolves it) is
/// left to record that step's outcome and carry on.
pub(crate) fn end_for_closed_stream(
    conn: &Connection,
    action_id: Option<ActionId>,
    stream_id: StreamId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let Some(mut run) = active(conn, stream_id)? else {
        return Ok(());
    };
    if run.state() == StreamRunState::Running && closes_own_stream(&run) {
        return Ok(());
    }
    end_closed(conn, action_id, &mut run, now)
}

fn end_closed(
    conn: &Connection,
    action_id: Option<ActionId>,
    run: &mut StreamRun,
    now: Timestamp,
) -> Result<(), CoreError> {
    run.close(now);
    save(conn, run, action_id, now)
}

/// Whether the run's current step is the one that marks its stream Done.
fn closes_own_stream(run: &StreamRun) -> bool {
    run.active_node().ok().flatten().is_some_and(|node| {
        matches!(
            node.body,
            NodeBody::DirectAction {
                action: super::DirectActionKind::MarkStreamDone
            } | NodeBody::End {
                resolve_stream: true,
                ..
            }
        )
    })
}

/// When a stream reopens, attaches the workflow its closing ended again, at
/// the step it was on (or the start of that step's stage), from the
/// workflow's approved version. It waits for a person: the stream was closed
/// in between. Nothing is attached if the workflow is off or no longer fits.
pub(crate) fn resume_after_reopen(
    conn: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _resumed = resume_last(conn, action_id, stream, false, now)?;
    Ok(())
}

/// Attaches the workflow of the stream's last run again, if that run ended
/// with the stream (unless `closed_exit_only`) or at a Closed port whose pull
/// request is open again. The second goes back to the start of the Pull
/// request stage; while the pull request is closed it stays finished, as
/// after a merge. Returns whether it attached one.
fn resume_last(
    conn: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    closed_exit_only: bool,
    now: Timestamp,
) -> Result<bool, CoreError> {
    if active(conn, stream.id)?.is_some() {
        return Ok(false);
    }
    let Some(last) = last_run(conn, stream.id)? else {
        return Ok(false);
    };
    let reopened_pull = last.ended_at_closed_exit()
        && crate::pulls::store::state_for_stream(conn, stream.id)? == Some(PullRequestState::Open);
    if !reopened_pull && (closed_exit_only || !last.ended_with_stream()) {
        return Ok(false);
    }
    if store::require(conn, last.workflow_id)?.state != WorkflowState::Enabled {
        return Ok(false);
    }
    let Some(approved) = approved(conn, last.workflow_id)?
        .filter(|approved| approved.definition.matches_repository(stream.repository_id))
    else {
        return Ok(false);
    };
    let node = if has_flow(&approved.definition) {
        let same = last
            .cursor
            .as_deref()
            .filter(|cursor| !reopened_pull && place(&approved.definition, cursor).is_some());
        let stage = if reopened_pull {
            WorkflowStage::PullRequest
        } else {
            last.stage().unwrap_or(WorkflowStage::Planning)
        };
        let Some(node) = same.or_else(|| starting_node(&approved.definition, stage)) else {
            return Ok(false);
        };
        Some(node.to_owned())
    } else {
        None
    };
    let mut fresh = StreamRun::new(stream.id, approved, node.as_deref(), now);
    fresh.rest(last.held());
    fresh.origin = last.origin;
    fresh.unchecked_fixes = last.unchecked_fixes;
    fresh.planning_session_id = last.planning_session_id;
    insert(conn, &fresh, action_id, now)?;
    Ok(true)
}

/// The stream's most recent run, active or ended.
fn last_run(conn: &Connection, stream_id: StreamId) -> Result<Option<StreamRun>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE stream_id = ?1
             ORDER BY started_at DESC, rowid DESC LIMIT 1",
            [stream_id],
            |row| db::json_column::<StreamRun>(row, 0),
        )
        .optional()?)
}

/// After a restart, a step that was running may have done its work, so it's
/// never started again without a person. Everything else picks up in place.
/// Runs left on closed streams by earlier versions end now.
pub(crate) fn recover(conn: &mut Connection, now: Timestamp) -> Result<(), CoreError> {
    let transaction = conn.transaction()?;
    for mut run in all_active(&transaction)? {
        if db::require_stream(&transaction, run.stream_id)?.attention == Attention::Done {
            end_closed(&transaction, None, &mut run, now)?;
            continue;
        }
        if run.state() != StreamRunState::Running {
            continue;
        }
        let label = run
            .active_node()?
            .map_or_else(|| run.definition.name.clone(), |node| node.label.clone());
        let detail =
            format!("MergeTray stopped during “{label}”. Check what it did, then run it again.");
        run.complete(StreamStepStatus::Interrupted, Some(detail), now)?;
        settle(&transaction, &mut run, None, now)?;
    }
    transaction.commit()?;
    Ok(())
}

/// Why a step that's ready can't start yet.
fn waiting_reason(conn: &Connection, run: &StreamRun) -> Result<Option<String>, CoreError> {
    let busy: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL
                AND state IN {SESSION_WORKING_STATES})
             OR EXISTS(SELECT 1 FROM workflow_runs WHERE stream_id = ?1
                AND status IN {WORKFLOW_EXECUTING_STATUSES})"
        ),
        [run.stream_id],
        |row| row.get(0),
    )?;
    if busy {
        return Ok(Some(
            "Waiting for the agent working in this stream.".to_owned(),
        ));
    }
    if run.person_started()
        || !run
            .active_node()?
            .is_some_and(|node| matches!(node.body, NodeBody::AgentTask { .. }))
    {
        return Ok(None);
    }
    Ok(super::limit::reached(conn)?.map(|running| {
        let steps = if running == 1 { "step is" } else { "steps are" };
        format!("Waiting: {running} automatic {steps} already running.")
    }))
}

#[derive(Clone, Copy)]
struct AttachTarget<'a> {
    workflow_id: WorkflowId,
    start_node: Option<&'a str>,
}

fn updated(run: StreamRun) -> ActionOutcome {
    ActionOutcome::StreamRunUpdated { run: Box::new(run) }
}

/// Records the workflow's current definition as its approved snapshot.
pub(super) fn save_approval(
    conn: &Connection,
    workflow: &super::Workflow,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO workflow_approvals (workflow_id, revision, definition_json, approved_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(workflow_id) DO UPDATE SET revision = excluded.revision,
            definition_json = excluded.definition_json, approved_at = excluded.approved_at",
        params![
            workflow.definition.id,
            workflow.revision,
            serde_json::to_string(&workflow.definition)?,
            now
        ],
    )?;
    Ok(())
}

/// What following the tracked facts leaves to do once the run is saved.
#[derive(Default)]
struct Advanced {
    /// The session of a step the facts interrupted, to stop.
    stopped: Option<SessionId>,
    /// The pull request merged or closed, and the run ended at an end step
    /// that marks the stream Done.
    resolve_stream: bool,
}

/// Whether the run ended at an end step that marks the stream Done.
fn ends_resolving(run: &StreamRun) -> bool {
    run.cursor_node().is_some_and(|node| {
        matches!(
            node.body,
            NodeBody::End {
                resolve_stream: true,
                ..
            }
        )
    })
}

/// What `advance_stream_run` saw before its transaction.
#[derive(Clone, Copy)]
struct AdvanceObserved<'a> {
    visit: u32,
    tracking: Tracking,
    check_wait: Option<&'a str>,
    /// The last push to the stream's pull request, while it's remembered.
    push: Option<&'a crate::pulls::PushedHead>,
    observation: Option<&'a crate::stream_code::CachedGitObservation>,
}

fn apply_advance_destination(
    tx: &rusqlite::Transaction<'_>,
    id: ActionId,
    run: &mut StreamRun,
    observed: AdvanceObserved<'_>,
    now: Timestamp,
) -> Result<Advanced, CoreError> {
    let AdvanceObserved {
        visit: observed_visit,
        tracking,
        check_wait,
        push,
        observation,
    } = observed;
    let session = run.running_step().and_then(|step| step.session_id);
    let mut stopped = None;
    let mut resolve_stream = false;
    match run.destination(tracking, now)? {
        Destination::Move(node) => {
            // The pull request was opened or updated, which is where
            // the person checks automatic fixes.
            run.unchecked_fixes = None;
            run.enter(&node);
        }
        Destination::Finish => {
            run.merged(
                if tracking.merged_locally {
                    "It was merged into the main branch."
                } else {
                    "The pull request merged."
                },
                now,
            );
            resolve_stream = ends_resolving(run);
            stopped = session;
        }
        Destination::LeaveClosed(end) => {
            run.leave_closed(&end, now);
            resolve_stream = ends_resolving(run);
            stopped = session;
        }
        Destination::AskAboutClose => {
            run.ask_about_close(now);
            stopped = session;
        }
        Destination::Reopened => run.reopened()?,
        Destination::ReturnToReview(node) => run.enter(&node),
        Destination::TimedOut(minutes) => {
            run.time_out(minutes, now);
            stopped = session;
        }
        Destination::Stay => {
            if run.state() == StreamRunState::NeedsYou && run.visit == observed_visit {
                if let Some((rule_id, fingerprint)) =
                    next_automatic_state_action(tx, run, now, push, observation)?
                {
                    run.claim_state_action(rule_id, fingerprint, now);
                    let _rows = tx.execute(
                        "UPDATE stream_runs SET action_id = ?2 WHERE id = ?1",
                        params![run.id, id],
                    )?;
                } else {
                    return Err(CoreError::invalid("This workflow has nothing to start."));
                }
            } else if run.state() == StreamRunState::Ready && run.visit == observed_visit {
                if let Some(reason) = waiting_reason(tx, run)? {
                    return Err(CoreError::invalid(reason));
                }
                if let Some(reason) = check_wait {
                    return Err(CoreError::invalid(reason));
                }
                run.claim(now)?;
                let _rows = tx.execute(
                    "UPDATE stream_runs SET action_id = ?2 WHERE id = ?1",
                    params![run.id, id],
                )?;
            } else {
                return Err(CoreError::invalid("This workflow has nothing to start."));
            }
        }
    }
    Ok(Advanced {
        stopped,
        resolve_stream,
    })
}

impl Core {
    /// A stream's runs, newest first. The first is its current one.
    pub fn stream_runs(&self, stream_id: StreamId) -> Result<Vec<StreamRun>, CoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT run_json FROM stream_runs WHERE stream_id = ?1
             ORDER BY active DESC, started_at DESC, rowid DESC",
        )?;
        let mut runs = statement
            .query_map([stream_id], |row| db::json_column::<StreamRun>(row, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        for run in &mut runs {
            if run.state() == StreamRunState::Ready {
                run.set_note(waiting_reason(&conn, run)?);
            }
        }
        drop(statement);
        drop(conn);
        for run in &mut runs {
            self.describe_check_wait(run);
        }
        Ok(runs)
    }

    /// Adds the live PR check detail after the query releases its database lock.
    pub(crate) fn describe_check_wait(&self, run: &mut StreamRun) {
        self.describe_check_wait_with_head(run, None, None, true);
    }

    pub(crate) fn describe_check_wait_with_head(
        &self,
        run: &mut StreamRun,
        checkout: Option<&crate::domain::Environment>,
        head: Option<&str>,
        allow_git: bool,
    ) {
        if run.state() == StreamRunState::Ready && run.detail().is_none() {
            let note = match run.active_node().and_then(|node| match node {
                Some(node) => {
                    self.check_pull_with_head(run.stream_id, &node.body, checkout, head, allow_git)
                }
                None => Ok((None, None)),
            }) {
                Ok((_, waiting)) => waiting.map(str::to_owned),
                Err(error) => Some(error.to_string()),
            };
            run.set_note(note);
        }
    }

    /// The tracked facts that could move this run. Only an open pull request
    /// while no step or state action is running can move a run based on stage,
    /// so otherwise a lightweight PR state lookup suffices.
    fn run_tracking(&self, run: &StreamRun) -> Result<Tracking, CoreError> {
        let pull = crate::pulls::store::state_for_stream(&*self.lock()?, run.stream_id)?;
        let waits_for_update = run.state() == StreamRunState::NeedsYou
            && run
                .cursor
                .as_deref()
                .and_then(|cursor| place(&run.definition, cursor))
                .is_some_and(|place| place.while_changed);
        if pull == Some(PullRequestState::Open)
            && run.state() != StreamRunState::Running
            && run.active_state_action().is_none()
            && (run.stage().is_some_and(|stage| {
                !matches!(stage, WorkflowStage::PullRequest | WorkflowStage::Done)
            }) || waits_for_update)
        {
            let mut tracking = self.workflow_tracking(run.stream_id)?;
            if tracking.detailed == Some(StreamWorkflowStage::Revise) {
                tracking.reworked = self.reworked_since_review(run)?;
            }
            return Ok(tracking);
        }
        Ok(Tracking {
            stage: None,
            detailed: None,
            decision: None,
            pull,
            merged_locally: self.current_local_merge(run.stream_id)?.is_some(),
            reworked: pull.is_none() && self.reworked_since_review(run)?,
        })
    }

    /// Whether code files changed after the run's last clean review: new
    /// commits, merges, or edits from another session or by hand. Non-code and
    /// repository-excluded files alone do not re-trigger the loop.
    fn reworked_since_review(&self, run: &StreamRun) -> Result<bool, CoreError> {
        if run.review_check_for_rework().is_none() {
            return Ok(false);
        }
        let now = self.now();
        let (snapshot, excluded_files) = {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, run.stream_id)?;
            if stream.kind == crate::domain::StreamKind::Issue {
                return Ok(false);
            }
            let snoozes = crate::snooze::load_tree(&conn, now, run.stream_id)?;
            if crate::snooze::effective_attention(&stream, snoozes.get(&run.stream_id))
                != Attention::Active
            {
                return Ok(false);
            }
            let busy: bool = conn.query_row(
                &format!(
                    "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL
                        AND state IN {SESSION_WORKING_STATES})
                     OR EXISTS(SELECT 1 FROM workflow_runs WHERE stream_id = ?1
                        AND status IN {WORKFLOW_EXECUTING_STATUSES})"
                ),
                [run.stream_id],
                |row| row.get(0),
            )?;
            if busy {
                return Ok(false);
            }
            // Don't start an automatic review over work an interrupted or
            // failed session left half-finished.
            let latest_session_state: Option<SessionState> = conn
                .query_row(
                    "SELECT state FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL
                     ORDER BY updated_at DESC, id DESC LIMIT 1",
                    [run.stream_id],
                    |row| row.get(0),
                )
                .optional()?;
            if matches!(
                latest_session_state,
                Some(SessionState::Interrupted | SessionState::Failed)
            ) {
                return Ok(false);
            }
            let Some(review) = crate::stream_code::latest_review(&conn, run.stream_id)?
                .filter(|review| review.status == ReviewStatus::Completed)
            else {
                return Ok(false);
            };
            let Some(snapshot) = review.snapshot else {
                return Ok(false);
            };
            let excluded = match stream.repository_id {
                Some(id) => {
                    db::load_repository(&conn, id)?.map_or_default(|repo| repo.excluded_files)
                }
                None => Vec::new(),
            };
            (snapshot, excluded)
        };
        let Ok(probe) = self.local_change_probe(run.stream_id, false) else {
            return Ok(false);
        };
        if probe.active_session {
            return Ok(false);
        }
        let Some(code) = probe.facts else {
            return Ok(false);
        };
        if code.review != crate::readiness::LocalReviewState::Outdated
            || (!code.has_commits && !code.dirty)
        {
            return Ok(false);
        }
        let after_tree = if code.dirty {
            probe.dirty_tree.as_deref()
        } else {
            probe.head_tree.as_deref()
        };
        if let (Some(environment), Some(after)) = (probe.environment.as_ref(), after_tree)
            && let Ok(has_code) = self.has_code_changes_since_tree(
                std::path::Path::new(&environment.path),
                &snapshot,
                after,
                &excluded_files,
            )
        {
            return Ok(has_code);
        }
        Ok(true)
    }

    pub(crate) fn approve_workflow(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
        revision: u32,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut workflow = store::require(tx, workflow_id)?;
            if workflow.state == WorkflowState::Archived {
                return Err(CoreError::invalid("This workflow is archived."));
            }
            if workflow.definition.attached.is_none() {
                return Err(CoreError::invalid(
                    "Only workflows you attach to a stream are turned on this way.",
                ));
            }
            if workflow.revision != revision {
                return Err(CoreError::invalid(
                    "This workflow changed since you opened it. Review it again before turning it on.",
                ));
            }
            super::shared_nodes::check_links(tx, &mut workflow.definition)?;
            super::actions::runnable(tx, &workflow.definition)?;
            save_approval(tx, &workflow, self.now())?;
            self.change_workflow_state(tx, id, workflow, WorkflowState::Enabled)
        })
    }

    /// Attaches a workflow, or switches to it. While a step is running, the
    /// switch waits for it and keeps the version the person chose.
    pub(crate) fn attach_workflow(
        &self,
        id: ActionId,
        stream_id: StreamId,
        workflow_id: WorkflowId,
        forbid_full_access: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let tracking = self.workflow_tracking(stream_id)?;
        let now = self.now();
        let target = AttachTarget {
            workflow_id,
            start_node: None,
        };
        self.commit(id, |tx| {
            let mut run = self.attach_workflow_tx(tx, id, stream_id, target, tracking, now)?;
            let mut changed = false;
            let access = LaunchAccess::from_forbid(forbid_full_access);
            if let Some(switch) = run.switch_to_mut(workflow_id) {
                if switch.launch_access != access {
                    switch.launch_access = access;
                    changed = true;
                }
            } else {
                if run.launch_access != access {
                    run.launch_access = access;
                    changed = true;
                }
                // A switch that waits for a running step comes after work started,
                // when moving the stream no longer changes its workflow.
                if run.workflow_id == workflow_id
                    && run.switch_to().is_none()
                    && run.origin != RunOrigin::Person
                {
                    run.origin = RunOrigin::Person;
                    changed = true;
                }
            }
            if changed {
                save(tx, &run, Some(id), now)?;
            }
            Ok(updated(run))
        })
    }

    /// Hands a routine's stream off to a stream workflow at the routine's end.
    pub(super) fn handoff_workflow(
        &self,
        id: ActionId,
        stream_id: StreamId,
        handoff: &super::WorkflowHandoff,
        forbid_full_access: bool,
    ) -> Result<(), CoreError> {
        let tracking = self.workflow_tracking(stream_id)?;
        let now = self.now();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let stream = db::require_stream(&tx, stream_id)?;
        if stream.repository_id.is_none() {
            return Err(CoreError::invalid(
                "A stream needs a repository to hand off to a workflow.",
            ));
        }
        let target = match handoff {
            super::WorkflowHandoff::RepositoryDefault => AttachTarget {
                workflow_id: super::attached_view::default_workflow(&tx, stream.repository_id)?,
                start_node: None,
            },
            super::WorkflowHandoff::Workflow {
                workflow_id,
                node_id,
            } => AttachTarget {
                workflow_id: *workflow_id,
                start_node: node_id.as_deref(),
            },
        };
        let target_workflow_id = target.workflow_id;
        let mut run = self.attach_workflow_tx(&tx, id, stream_id, target, tracking, now)?;
        if forbid_full_access {
            if let Some(switch) = run.switch_to_mut(target_workflow_id) {
                switch.launch_access = LaunchAccess::ForbidFullAccess;
            } else {
                run.launch_access = LaunchAccess::ForbidFullAccess;
            }
            save(&tx, &run, Some(id), now)?;
        }
        tx.commit()?;
        self.runner_signal.notify();
        Ok(())
    }

    fn attach_workflow_tx(
        &self,
        tx: &Connection,
        id: ActionId,
        stream_id: StreamId,
        target: AttachTarget<'_>,
        tracking: Tracking,
        now: Timestamp,
    ) -> Result<StreamRun, CoreError> {
        let AttachTarget {
            workflow_id,
            start_node,
        } = target;
        let stream = db::require_stream(tx, stream_id)?;
        let next = approved(tx, workflow_id)?
            .filter(|_| {
                store::require(tx, workflow_id)
                    .is_ok_and(|workflow| workflow.state == WorkflowState::Enabled)
            })
            .ok_or_else(|| CoreError::invalid("Turn this workflow on before using it."))?;
        if !next.definition.matches_repository(stream.repository_id) {
            return Err(CoreError::invalid(
                "This workflow is for another repository.",
            ));
        }
        if tracking.pull == Some(PullRequestState::Merged) {
            return Err(CoreError::invalid(
                "This stream's pull request has already merged.",
            ));
        }
        let previous = active(tx, stream_id)?;
        let (node, stage) = if !has_flow(&next.definition) {
            if start_node.is_some() {
                return Err(CoreError::invalid(
                    "This workflow has no flow steps to start at.",
                ));
            }
            (None, None)
        } else if let Some(target_node) = start_node {
            let _node = check_handoff_node(&next.definition, target_node)?;
            let stage = place(&next.definition, target_node)
                .map(|place| place.stage)
                .ok_or_else(|| CoreError::invalid("The chosen handoff step has no stage."))?;
            (Some(target_node.to_owned()), Some(stage))
        } else {
            let stage = attach_stage(previous.as_ref(), tracking);
            let node = starting_node(&next.definition, stage)
                .ok_or_else(|| CoreError::invalid(missing_stage(&next.definition, stage)))?
                .to_owned();
            (Some(node), Some(stage))
        };
        if start_node.is_some() && tracking.pull == Some(PullRequestState::Open) {
            let candidate = StreamRun::new(stream_id, next.clone(), node.as_deref(), now);
            if candidate.destination(tracking, now)? != Destination::Stay {
                return Err(CoreError::invalid(
                    "That step isn't available at the pull request's current stage.",
                ));
            }
        }
        // Back at Planning from a decision past it, such as Findings.
        let replan = start_node.is_none()
            && stage == Some(WorkflowStage::Planning)
            && tracking
                .decision
                .is_some_and(|decision| decision != StreamWorkflowStage::Planning);
        let Some(mut run) = previous else {
            if replan {
                self.record_workflow_decision(tx, id, &stream, StreamWorkflowStage::Planning)?;
            } else if let Some(stage) = stage
                && let Some(decision) = start_node
                    .and_then(|_| handoff_decision(stage, tracking.decision))
                    .or_else(|| {
                        (stage == WorkflowStage::Planning && tracking.decision.is_none())
                            .then_some(StreamWorkflowStage::Planning)
                    })
            {
                self.record_workflow_decision(tx, id, &stream, decision)?;
            }
            let run = StreamRun::new(stream_id, next, node.as_deref(), now);
            insert(tx, &run, Some(id), now)?;
            return Ok(run);
        };
        if run.state() == StreamRunState::Running {
            // `settle` records the stage decision once the step ends and the
            // switch happens.
            run.queue_switch(next, start_node.map(str::to_owned));
            save(tx, &run, Some(id), now)?;
            return Ok(run);
        }
        let decision = if replan {
            Some(StreamWorkflowStage::Planning)
        } else {
            stage.and_then(|stage| {
                start_node.and_then(|_| handoff_decision(stage, tracking.decision))
            })
        };
        if let Some(decision) = decision {
            self.record_workflow_decision(tx, id, &stream, decision)?;
        }
        replace_at(tx, &mut run, next, node.as_deref(), Some(id), now)
    }

    fn apply_move_choice(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        run: &mut StreamRun,
        move_choice: (&str, Option<StepAgent>, bool),
        tracking: Tracking,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let (node_id, agent, start) = move_choice;
        let moving_from_planning = run
            .cursor_node()
            .is_some_and(|node| matches!(node.body, NodeBody::Planning));
        run.move_to(node_id, agent, start)?;
        if run.destination(tracking, now)? != Destination::Stay {
            return Err(CoreError::invalid(
                "That step isn't available at the pull request's current stage.",
            ));
        }
        let planning = run
            .cursor_node()
            .is_some_and(|node| matches!(node.body, NodeBody::Planning));
        if planning || moving_from_planning || resumes_implementation(tx, run)? {
            let stage = if planning {
                StreamWorkflowStage::Planning
            } else {
                StreamWorkflowStage::Implement
            };
            let stream = db::require_stream(tx, run.stream_id)?;
            self.record_workflow_decision(tx, id, &stream, stage)?;
        }
        Ok(())
    }

    pub(crate) fn continue_stream_run(
        &self,
        id: ActionId,
        run_id: StreamRunId,
        visit: u32,
        choice: StreamRunChoice,
        forbid_full_access: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let observed = load(&*self.lock()?, run_id)?;
        let mut tracking = self.run_tracking(&observed)?;
        if matches!(choice, StreamRunChoice::Move { .. })
            && tracking.pull == Some(PullRequestState::Open)
            && tracking.stage.is_none()
        {
            tracking = self.workflow_tracking(observed.stream_id)?;
        }
        // A person's explicit click shouldn't be refused because local edits
        // haven't been returned to review by the runner yet.
        tracking.reworked = false;
        let now = self.now();
        self.commit(id, |tx| {
            let mut run = load(tx, run_id)?;
            if run.state() != StreamRunState::NeedsYou || run.visit != visit {
                return Err(CoreError::invalid(
                    "This workflow has moved on. Check where it is, then try again.",
                ));
            }
            if tracking.pull == Some(PullRequestState::Closed) {
                return Err(CoreError::invalid(
                    "This stream's pull request is closed. Reopen it to continue.",
                ));
            }
            if run.destination(tracking, now)? != Destination::Stay {
                return Err(CoreError::invalid(
                    "This stream's pull request changed. Check where it is, then try again.",
                ));
            }
            // An Issue never builds, so its run waits at Planning. From
            // anywhere else, the only way on is back to Planning.
            if !matches!(&choice, StreamRunChoice::Move { node_id, .. }
            if run.definition.nodes.iter().any(|node| {
                node.id == *node_id && matches!(node.body, NodeBody::Planning)
            })) {
                crate::stream_workflow::refuse_building_an_issue(
                    &db::require_stream(tx, run.stream_id)?,
                    StreamWorkflowStage::Implement,
                )?;
            }
            run.release();
            run.launch_access = LaunchAccess::from_forbid(forbid_full_access);
            match choice {
                StreamRunChoice::StartStateAction {
                    rule_id,
                    agent,
                    comment_ids,
                } => {
                    let rule = state_action_rule(&run.definition, &rule_id).ok_or_else(|| {
                        CoreError::invalid("That state action doesn't exist in this workflow.")
                    })?;
                    let selected_comments = comment_ids.unwrap_or_default();
                    if !selected_comments.is_empty() {
                        let _checked = crate::review_comments::selected(
                            tx,
                            run.stream_id,
                            &selected_comments,
                        )?;
                    }
                    if !matches!(rule.node.body, NodeBody::AgentTask { .. }) {
                        return Err(CoreError::invalid("This state action isn't an agent task."));
                    }
                    run.start_state_action_by_person(rule_id, selected_comments, agent);
                }
                StreamRunChoice::Move {
                    node_id,
                    agent,
                    start,
                } => {
                    self.apply_move_choice(
                        tx,
                        id,
                        &mut run,
                        (&node_id, agent, start),
                        tracking,
                        now,
                    )?;
                }
                StreamRunChoice::Start { agent } => {
                    let node = run.node()?.clone();
                    if matches!(node.body, NodeBody::Planning) {
                        return Err(CoreError::invalid("Choose Build it to leave Planning."));
                    }
                    if matches!(node.body, NodeBody::YourTurn { .. }) {
                        return Err(CoreError::invalid("This step is yours to do."));
                    }
                    run.restart_by_person(agent);
                }
                StreamRunChoice::Follow { port, agent } => {
                    self.apply_follow_choice(tx, id, &mut run, visit, &port, agent, now)?;
                }
            }
            save(tx, &run, Some(id), now)?;
            Ok(updated(run))
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors apply_move_choice for the follow branch of continue_stream_run"
    )]
    fn apply_follow_choice(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        run: &mut StreamRun,
        visit: u32,
        port: &str,
        agent: Option<StepAgent>,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let node = run.node()?.clone();
        let planning = matches!(node.body, NodeBody::Planning);
        check_followable(&node.body, port)?;
        if planning {
            let stream = db::require_stream(tx, run.stream_id)?;
            self.record_workflow_decision(tx, id, &stream, StreamWorkflowStage::Implement)?;
        }
        // Moving on from a step that ended partway keeps its
        // record. Otherwise, this visit needs one.
        if planning {
            run.record_planned(now);
        } else if run.steps.last().is_none_or(|step| step.visit != visit) {
            run.record_skipped(now);
        }
        run.follow(port)?;
        if agent.is_some() && matches!(run.node()?.body, NodeBody::AgentTask { .. }) {
            run.start_by_person(agent);
        }
        Ok(())
    }

    pub(crate) fn stop_stream_run(
        &self,
        id: ActionId,
        run_id: StreamRunId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let session = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut run = load(&tx, run_id)?;
            if !run.is_active() {
                return Err(CoreError::invalid("This workflow has already ended."));
            }
            let session = run.running_step().and_then(|step| step.session_id);
            run.stop(now);
            settle(&tx, &mut run, Some(id), now)?;
            tx.commit()?;
            session
        };
        if let Some(session_id) = session {
            self.stop_run_session(session_id)?;
        }
        self.commit(id, |tx| Ok(updated(load(tx, run_id)?)))
    }

    /// Moves every active run that can move, one action at a time.
    pub(super) fn advance_stream_runs(
        &self,
        pass: &mut super::runner::RunnerPass,
        errors: &mut Vec<String>,
    ) -> Result<(), CoreError> {
        let now = self.now();
        let pushes = self.recorded_pushes()?;
        let pending = self.plan_advance_stream_runs(now, &pushes, errors)?;
        for (run_id, action) in pending {
            // A run can pass through several steps that need no agent. Each
            // turn moves it, so this ends; the bound guards against surprises.
            for step in 0..16 {
                if self.is_stopping() {
                    return Ok(());
                }
                let should_advance =
                    if step == 0 && action == RunAction::AdvanceNow && pass.started == 0 {
                        true
                    } else {
                        match self.can_advance(run_id) {
                            Ok(true) => true,
                            Ok(false) => false,
                            Err(error) => {
                                errors.push(error.to_string());
                                false
                            }
                        }
                    };
                if !should_advance {
                    break;
                }
                match self.dispatch(Actor::Automation, Action::AdvanceStreamRun { run_id }) {
                    Ok(_) => pass.started = pass.started.saturating_add(1),
                    Err(error) => {
                        errors.push(error.to_string());
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn plan_advance_stream_runs(
        &self,
        now: Timestamp,
        pushes: &std::collections::HashMap<StreamId, crate::pulls::PushedHead>,
        errors: &mut Vec<String>,
    ) -> Result<Vec<(StreamRunId, RunAction)>, CoreError> {
        let observations = self.cached_git_observations();
        let conn = self.lock()?;
        let mut probes = all_active_probes(&conn)?;
        if probes.is_empty() {
            return Ok(Vec::new());
        }
        let running_automatic = u32::try_from(
            probes
                .iter()
                .filter(|(probe, _)| probe.is_running_automatic_step())
                .count(),
        )
        .unwrap_or(u32::MAX);
        let mut rearm_streams = Vec::new();
        let mut auto_candidates = Vec::new();
        for (probe, pull_state) in &probes {
            if !probe.is_active() {
                continue;
            }
            if !probe.state_action_fingerprints.is_empty() && probe.definition.attached.is_some() {
                rearm_streams.push(probe.stream_id);
            }
            if probe.pr_transition_action(*pull_state).is_none()
                && probe.state == StreamRunState::NeedsYou
                && !probe.held
                && probe.has_automatic_state_action()
            {
                auto_candidates.push(probe.stream_id);
            }
        }
        let auto_eligible = if auto_candidates.is_empty()
            || super::limit::reached_with_stream_running(&conn, running_automatic)?.is_some()
        {
            HashSet::new()
        } else {
            eligible_automatic_streams(&conn, &auto_candidates)?
        };
        let local_candidates: Vec<StreamId> = probes
            .iter()
            .filter(|(probe, pull_state)| {
                probe.is_active() && pull_state.is_none() && probe.state == StreamRunState::NeedsYou
            })
            .map(|(probe, _)| probe.stream_id)
            .collect();
        let merged_locally: HashSet<StreamId> = if local_candidates.is_empty() {
            HashSet::new()
        } else {
            crate::local_merge::merged_by_stream(&conn, Some(&local_candidates))?
                .into_keys()
                .collect()
        };
        let rework_candidates: Vec<StreamId> = probes
            .iter()
            .filter(|(probe, pull_state)| {
                probe.is_active() && pull_state.is_none() && probe.may_need_rework()
            })
            .map(|(probe, _)| probe.stream_id)
            .collect();
        let rework_eligible = rework_eligible_streams(&conn, &rework_candidates)?;
        let mut context_set: HashSet<StreamId> = rearm_streams.into_iter().collect();
        context_set.extend(auto_eligible.iter().copied());
        let streams = ProbeStreams {
            auto_eligible,
            merged_locally,
            rework_eligible,
        };
        let context_streams: Vec<StreamId> = context_set.into_iter().collect();
        let contexts = if context_streams.is_empty() {
            std::collections::HashMap::new()
        } else {
            crate::queries::StreamRuleContext::load_batch(
                &conn,
                &context_streams,
                now,
                pushes,
                &observations,
            )?
        };
        let mut pending = Vec::new();
        for (probe, pull_state) in &mut probes {
            if !probe.is_active() {
                continue;
            }
            // Clear fingerprints for state-action rules whose condition cleared,
            // so they re-arm before we decide whether anything can advance.
            if !probe.state_action_fingerprints.is_empty() && probe.definition.attached.is_some() {
                if let Some(context) = contexts.get(&probe.stream_id) {
                    rearm_probe_fingerprints(&conn, probe, context, now, errors);
                } else {
                    errors.push(CoreError::not_found("Stream", &probe.stream_id).to_string());
                }
            }
            if let Some(action) =
                classify_probe_action(&conn, probe, *pull_state, &streams, &contexts, now, errors)
            {
                pending.push((probe.id, action));
            }
        }
        Ok(pending)
    }

    fn can_advance(&self, run_id: StreamRunId) -> Result<bool, CoreError> {
        let run = load(&*self.lock()?, run_id)?;
        let now = self.now();
        if run.destination(self.run_tracking(&run)?, now)? != Destination::Stay {
            return Ok(true);
        }
        if run.state() == StreamRunState::NeedsYou {
            if !run.is_active()
                || run.held()
                || !run.definition.attached.as_ref().is_some_and(|attached| {
                    attached.state_actions.iter().any(|rule| rule.automatic)
                })
            {
                return Ok(false);
            }
            let push = self.recorded_push(run.stream_id)?;
            let observation = self.cached_git_observation(run.stream_id);
            let conn = self.lock()?;
            return Ok(next_automatic_state_action(
                &conn,
                &run,
                now,
                push.as_ref(),
                observation.as_ref(),
            )?
            .is_some());
        }
        if run.state() != StreamRunState::Ready {
            return Ok(false);
        }
        if waiting_reason(&*self.lock()?, &run)?.is_some() {
            self.end_waiting_on_closed_stream(&run)?;
            return Ok(false);
        }
        let Some(node) = run.active_node()? else {
            return Ok(false);
        };
        let (_, waiting) = self.check_pull(run.stream_id, &node.body)?;
        if waiting.is_some() {
            self.end_waiting_on_closed_stream(&run)?;
            return Ok(false);
        }
        Ok(true)
    }

    /// A run that closed its own stream carries on with its automatic steps,
    /// but one that would have to wait ends: nothing waits on a closed stream.
    fn end_waiting_on_closed_stream(&self, observed: &StreamRun) -> Result<(), CoreError> {
        let now = self.now();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run = load(&tx, observed.id)?;
        if run.state() == StreamRunState::Ready
            && run.visit == observed.visit
            && db::require_stream(&tx, run.stream_id)?.attention == Attention::Done
        {
            end_closed(&tx, None, &mut run, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Follows the tracked facts or, if they haven't changed, claims the
    /// current step before doing any of its work.
    pub(crate) fn advance_stream_run(
        &self,
        id: ActionId,
        run_id: StreamRunId,
    ) -> Result<ActionOutcome, CoreError> {
        let observed = load(&*self.lock()?, run_id)?;
        let tracking = self.run_tracking(&observed)?;
        let now = self.now();
        let push = self.recorded_push(observed.stream_id)?;
        let observation = self.cached_git_observation(observed.stream_id);
        let (pull, check_wait) = if observed.state() == StreamRunState::Ready
            && observed.destination(tracking, now)? == Destination::Stay
            && let Some(node) = observed.active_node()?
        {
            self.check_pull(observed.stream_id, &node.body)?
        } else {
            (None, None)
        };
        let (run, advanced) = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut run = load(&tx, run_id)?;
            let advanced = apply_advance_destination(
                &tx,
                id,
                &mut run,
                AdvanceObserved {
                    visit: observed.visit,
                    tracking,
                    check_wait,
                    push: push.as_ref(),
                    observation: observation.as_ref(),
                },
                now,
            )?;
            settle_unless_running(&tx, &mut run, id, now)?;
            tx.commit()?;
            (run, advanced)
        };
        let stop_result = advanced
            .stopped
            .map(|session_id| self.stop_run_session(session_id));
        // The run has ended either way. A stream that can't close yet (a
        // required sub-stream still open) stays open for the person, and the
        // refusal stays in the action log.
        if advanced.resolve_stream {
            let stopped_session = advanced
                .stopped
                .filter(|_| matches!(stop_result, Some(Ok(()))));
            if let Err(error) = self.resolve_finished_stream(run.stream_id, stopped_session) {
                tracing::info!(stream_id = %run.stream_id, %error, "finished stream left open");
            }
        }
        if let Some(result) = stop_result {
            result?;
        }
        if run.state() != StreamRunState::Running {
            return self.commit(id, |tx| Ok(updated(load(tx, run_id)?)));
        }
        let result = self.execute_stream_step(id, &run, pull);
        if let Err(error) = &result {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut current = load(&tx, run_id)?;
            if is_same_step(&mut current, run.visit) {
                current.complete(
                    StreamStepStatus::Failed,
                    Some(error.to_string()),
                    self.now(),
                )?;
                settle(&tx, &mut current, Some(id), self.now())?;
            }
            tx.commit()?;
        }
        result
    }

    /// Marks a stream whose pull request merged or closed Done. The step
    /// session that just stopped may still be ending its turn: it doesn't hold
    /// the stream open, and the worktree is retired once it has ended.
    fn resolve_finished_stream(
        &self,
        stream_id: StreamId,
        stopped: Option<SessionId>,
    ) -> Result<ActionOutcome, CoreError> {
        if let Some(session_id) = stopped {
            let _previous = self
                .closing_past
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?
                .insert(stream_id, session_id);
        }
        let result = self.dispatch(
            Actor::Automation,
            Action::SetAttention {
                stream_id,
                change: AttentionChange::Done,
            },
        );
        if let Some(session_id) = stopped {
            if let Ok(mut closing) = self.closing_past.lock() {
                let _removed = closing.remove(&stream_id);
            }
            if result.is_ok() {
                self.defer_retirement(stream_id, session_id);
            }
        }
        result
    }

    fn execute_stream_step(
        &self,
        id: ActionId,
        run: &StreamRun,
        pull: Option<PullRequestSnapshot>,
    ) -> Result<ActionOutcome, CoreError> {
        let node = run.node()?;
        let done = || Action::SetAttention {
            stream_id: run.stream_id,
            change: AttentionChange::Done,
        };
        match &node.body {
            NodeBody::AgentTask { .. } => {
                return self.launch_stream_step(id, run, |tx, _session, _created| {
                    Ok(updated(load(tx, run.id)?))
                });
            }
            NodeBody::Check { .. } => return self.run_check(id, run, node, pull),
            NodeBody::DirectAction { action } => {
                let action = match action {
                    super::DirectActionKind::MarkStreamDone => Some(done()),
                    super::DirectActionKind::RetireWorktree => Some(Action::RetireEnvironment {
                        stream_id: run.stream_id,
                        force: false,
                    }),
                    super::DirectActionKind::CommentOnPullRequest
                    | super::DirectActionKind::RequestReview => {
                        return Err(CoreError::invalid(
                            "Workflows attached to a stream can't do this yet.",
                        ));
                    }
                };
                if let Some(action) = action {
                    let _outcome = self.dispatch(Actor::Automation, action)?;
                }
            }
            NodeBody::End { resolve_stream, .. } => {
                if *resolve_stream {
                    let _outcome = self.dispatch(Actor::Automation, done())?;
                }
            }
            NodeBody::Trigger { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::YourTurn { .. } => {
                return Err(CoreError::invalid(
                    "Workflows attached to a stream can't run this step.",
                ));
            }
        }
        let ends = matches!(node.body, NodeBody::End { .. });
        let visit = run.visit;
        self.commit(id, |tx| {
            let mut current = load(tx, run.id)?;
            if is_same_step(&mut current, visit) {
                if ends {
                    current.finish(self.now());
                } else {
                    current.complete(StreamStepStatus::Succeeded, None, self.now())?;
                }
                settle(tx, &mut current, Some(id), self.now())?;
            }
            Ok(updated(load(tx, run.id)?))
        })
    }

    /// Follows the most urgent fact that holds. At a loop limit, takes the
    /// configured stop step or asks a person. A refused blocking finding always asks.
    fn run_check(
        &self,
        id: ActionId,
        run: &StreamRun,
        node: &WorkflowNode,
        pull: Option<PullRequestSnapshot>,
    ) -> Result<ActionOutcome, CoreError> {
        let facts = self.review_facts(run.stream_id, pull)?;
        let now = self.now();
        self.commit(id, |tx| {
            let mut current = load(tx, run.id)?;
            if is_same_step(&mut current, run.visit) {
                let port = chosen_port(&node.body, &facts)
                    .ok_or_else(|| CoreError::invalid("This step doesn't check anything."))?;
                let earlier = current
                    .steps
                    .split_last()
                    .map_or(&[][..], |(_, earlier)| earlier);
                let limited = current
                    .definition
                    .edges
                    .iter()
                    .find(|edge| edge.from == node.id && edge.port == port)
                    // The person has seen why it stopped, and wants to go on.
                    .filter(|_| !current.person_started())
                    .and_then(|edge| {
                        let reason = loop_stop(&current, earlier, edge, &facts.open)?;
                        let attached = current.definition.attached.as_ref()?;
                        Some((reason, attached.loops.get(&edge.id)?.on_stop.clone()))
                    });
                // Only a person can accept a finding an agent won't fix.
                let stop = if facts.refused {
                    Some((REFUSED.to_owned(), None))
                } else {
                    limited
                }
                .map(|(reason, next)| {
                    match current.unchecked_reminder("you continue") {
                        Some(reminder) => (format!("{reason} {reminder}"), next),
                        None => (reason, next),
                    }
                });
                if let Some(step) = current.running_step() {
                    step.findings.clone_from(&facts.open);
                }
                // A clean review of nothing doesn't ask for a pull request.
                let rebuild = if stop.is_none() && facts.no_changes {
                    current
                        .target(port)
                        .filter(|target| {
                            current.definition.nodes.iter().any(|node| {
                                node.id == *target
                                    && matches!(
                                        node.body,
                                        NodeBody::YourTurn {
                                            task: PersonTask::OpenPullRequest
                                        } | NodeBody::AgentTask {
                                            purpose: Some(AgentTaskKind::PreparePullRequest),
                                            ..
                                        }
                                    )
                            })
                        })
                        .and_then(|_| starting_node(&current.definition, WorkflowStage::Build))
                        .map(str::to_owned)
                } else {
                    None
                };
                match stop {
                    None if rebuild.is_some() => {
                        current.end_step(
                            StreamStepStatus::Succeeded,
                            Some(NO_CHANGES.to_owned()),
                            now,
                        );
                        if let Some(build) = rebuild.as_deref() {
                            current.enter(build);
                        }
                        current.needs_you(NO_CHANGES);
                    }
                    Some((reason, Some(next))) => {
                        if let Some(step) = current.running_step() {
                            step.port = Some(port.to_owned());
                        }
                        current.end_step(StreamStepStatus::Succeeded, Some(reason), now);
                        current.enter(&next);
                    }
                    Some((reason, None)) => {
                        current.end_step(StreamStepStatus::Interrupted, Some(reason.clone()), now);
                        current.needs_you(reason);
                    }
                    None => {
                        current.end_step(StreamStepStatus::Succeeded, None, now);
                        current.follow(port)?;
                    }
                }
                settle(tx, &mut current, Some(id), now)?;
            }
            Ok(updated(load(tx, run.id)?))
        })
    }

    /// Remembers the session started from Planning so later steps that reuse
    /// Planning's session never pick an unrelated chat. A session Plan only
    /// continued is Plan's for this run alone; one it created is marked for
    /// good when it's recorded, so it's known even without a run.
    pub(crate) fn record_planning_session(
        &self,
        id: ActionId,
        stream_id: StreamId,
        session_id: SessionId,
    ) -> Result<(), CoreError> {
        let conn = self.lock()?;
        let Some(mut run) = active(&conn, stream_id)? else {
            return Ok(());
        };
        run.planning_session_id = Some(session_id);
        save(&conn, &run, Some(id), self.now())
    }

    /// The stream's agent for the workflow's build step, if it's at Planning.
    /// Returns `None` without one, so Build it works as it does elsewhere.
    pub(crate) fn start_build_step(
        &self,
        id: ActionId,
        stream_id: StreamId,
        agent: StepAgent,
        human_started: bool,
    ) -> Result<Option<ActionOutcome>, CoreError> {
        let now = self.now();
        let (before, run) = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let Some(before) = active(&tx, stream_id)? else {
                return Ok(None);
            };
            if !before
                .cursor_node()
                .is_some_and(|node| matches!(node.body, NodeBody::Planning))
            {
                return Ok(None);
            }
            // The Type may have changed since the caller checked it.
            crate::stream_workflow::refuse_building_an_issue(
                &db::require_stream(&tx, stream_id)?,
                StreamWorkflowStage::Implement,
            )?;
            let mut run = before.clone();
            run.release();
            if human_started {
                run.launch_access = LaunchAccess::Standard;
            }
            run.record_planned(now);
            run.follow("build")?;
            if !matches!(run.node()?.body, NodeBody::AgentTask { .. }) {
                return Err(CoreError::invalid(
                    "This workflow doesn't start with an agent. Choose Build in the Workflow tab.",
                ));
            }
            run.start_by_person(Some(agent));
            if let Some(reason) = waiting_reason(&tx, &run)? {
                return Err(CoreError::invalid(reason));
            }
            run.claim(now)?;
            save(&tx, &run, Some(id), now)?;
            let _rows = tx.execute(
                "UPDATE stream_runs SET action_id = ?2 WHERE id = ?1",
                params![run.id, id],
            )?;
            tx.commit()?;
            (before, run)
        };
        let started = self.launch_stream_step(id, &run, |tx, session, created| {
            Ok(ActionOutcome::SessionStarted {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
                environment_created: created,
            })
        });
        match started {
            Ok(outcome) => {
                self.end_planning_after_start(id, stream_id);
                Ok(Some(outcome))
            }
            Err(error) => {
                // Nothing was built, so the stream is still being planned.
                save(&*self.lock()?, &before, Some(id), self.now())?;
                Err(error)
            }
        }
    }

    /// An agent step's instructions, with the stream's values filled in.
    fn step_instructions(
        &self,
        stream_id: StreamId,
        node: &WorkflowNode,
    ) -> Result<String, CoreError> {
        let NodeBody::AgentTask {
            instructions,
            prompt,
            execution_policy,
            ..
        } = &node.body
        else {
            return Err(CoreError::invalid("This step is not an agent task."));
        };
        let Some(prompt) = prompt.as_ref().filter(|prompt| !prompt.plain_text) else {
            return Ok(instructions.clone());
        };
        let task = prompt.snapshot_definition(&node.label, instructions, execution_policy);
        let conn = self.lock()?;
        let stream = db::require_stream(&conn, stream_id)?;
        let pull = crate::pulls::store::for_stream(&conn, stream_id)?;
        crate::tasks::resolve(&task, &stream, pull.as_ref().map(|pull| &pull.snapshot))
    }

    fn resolve_step_agent(
        &self,
        run: &StreamRun,
        provider: Option<SessionProvider>,
        model: Option<&str>,
        effort: Option<&str>,
        approval_level: Option<crate::sessions::ApprovalLevel>,
    ) -> Result<StepAgent, CoreError> {
        if let Some(agent) = run.agent() {
            let mut resolved = agent.clone();
            if resolved.approval_level.is_none() && provider == Some(resolved.provider) {
                resolved.approval_level = approval_level;
            }
            return Ok(resolved);
        }
        let provider = match provider {
            Some(provider) => provider,
            None => crate::settings::default_agent(&*self.lock()?)?,
        };
        Ok(StepAgent {
            provider,
            model: model.map(ToOwned::to_owned),
            effort: effort.map(ToOwned::to_owned),
            approval_level,
        })
    }

    fn launch_stream_step<F>(
        &self,
        id: ActionId,
        run: &StreamRun,
        outcome: F,
    ) -> Result<ActionOutcome, CoreError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>, Session, bool) -> Result<ActionOutcome, CoreError>,
    {
        let node = run.node()?;
        let NodeBody::AgentTask {
            provider,
            execution_policy,
            approval_level,
            model,
            effort,
            purpose,
            session_from,
            ..
        } = &node.body
        else {
            return Err(CoreError::invalid("This step is not an agent task."));
        };
        let execution_policy = if run.person_started() || run.active_state_action().is_some() {
            execution_policy
        } else {
            &ExecutionPolicy::WorktreeOnly
        };
        let agent = self.resolve_step_agent(
            run,
            *provider,
            model.as_deref(),
            effort.as_deref(),
            *approval_level,
        )?;
        crate::sessions::policy::validate(execution_policy, agent.provider)?;
        let (default_approval, allow_automatic_full_access) = {
            let conn = self.lock()?;
            (
                crate::settings::default_approval_level(&conn, agent.provider)?,
                crate::settings::allow_automatic_full_access(&conn)?,
            )
        };
        let resolved_approval = crate::sessions::ApprovalLevel::resolve_for_step(
            agent.approval_level,
            default_approval,
            agent.provider,
            execution_policy,
            allow_automatic_full_access,
        );
        run.launch_access.check(resolved_approval)?;
        if db::environment_for_stream(&*self.lock()?, run.stream_id)?
            .is_some_and(|env| env.state == crate::domain::EnvironmentState::Retired)
        {
            let _recreated = self.dispatch(
                Actor::Automation,
                Action::RecreateEnvironment {
                    stream_id: run.stream_id,
                },
            )?;
        }
        if *purpose == Some(AgentTaskKind::ReviewPullRequest) {
            let pull = crate::pulls::store::for_stream(&*self.lock()?, run.stream_id)?
                .ok_or_else(|| CoreError::invalid("This review needs a pull request."))?;
            self.prepare_pr_review(id, run.stream_id, &pull.snapshot)?;
        }
        let prepared = self.build_step_prompt_and_task(run, node, *purpose, execution_policy)?;
        let launch = SessionLaunch {
            provider: agent.provider,
            execution_policy: execution_policy.clone(),
            stream_id: run.stream_id,
            prompt: &prepared.prompt,
            files: &[],
            model: agent.model.as_deref(),
            effort: agent.effort.as_deref(),
            approval_level: resolved_approval,
            task: Some(prepared.task),
            preview_setup: false,
            workflow_memory: false,
            purpose: crate::sessions::LaunchPurpose::Chat,
            spoken: false,
        };
        let reusable = match session_from.as_deref() {
            Some(source_id) => session_for_source_node(&*self.lock()?, run, source_id, &launch)?,
            None => None,
        };
        let outcome = if let Some(session) = reusable {
            run.launch_access
                .check(launch.approval_level.or(session.approval_level))?;
            self.follow_up_stream_step(id, &launch, &session, outcome)?
        } else {
            self.launch_session(id, &launch, |tx, session, _turn, created| {
                outcome(tx, session, created)
            })?
        };
        self.take_agent_reviews(id, prepared.reviews)?;
        // Stopped while its session was starting, when there was nothing to stop.
        let step_id = run.active_state_action().unwrap_or(&node.id);
        self.stop_if_step_interrupted(run.id, run.visit, step_id)?;
        Ok(outcome)
    }

    fn build_step_prompt_and_task(
        &self,
        run: &StreamRun,
        node: &WorkflowNode,
        purpose: Option<AgentTaskKind>,
        execution_policy: &ExecutionPolicy,
    ) -> Result<PreparedStep, CoreError> {
        let instructions = self.step_instructions(run.stream_id, node)?;
        let mut prompt = instructions.clone();
        let mut previous_review_id = None;
        let mut comment_ids = Vec::new();
        if purpose == Some(AgentTaskKind::LocalReview) {
            previous_review_id =
                crate::code_reviews::review_context(&*self.lock()?, run.stream_id, &mut prompt)?;
        } else if purpose == Some(AgentTaskKind::AddressComments) {
            let selected = if run.comment_ids().is_empty() {
                // No selection: address every open comment, nits included, so none are left behind.
                serde_json::Value::Array(Vec::new())
            } else {
                serde_json::to_value(run.comment_ids())?
            };
            comment_ids = crate::review_comments::address_context(
                &*self.lock()?,
                run.stream_id,
                Some(&selected),
                &mut prompt,
            )?;
        } else if purpose == Some(AgentTaskKind::AddressReview) {
            let conn = self.lock()?;
            let comments = if run.comment_ids().is_empty() {
                crate::review_comments::open_by_github_threads(&conn, run.stream_id, &[])?
            } else {
                crate::review_comments::selected(&conn, run.stream_id, run.comment_ids())?
            };
            comment_ids =
                crate::review_comments::append_address_instructions(&comments, &mut prompt)?;
        }
        let result_schema = if let NodeBody::AgentTask {
            result_schema,
            purpose: node_purpose,
            ..
        } = &node.body
        {
            if let Some(raw) = result_schema {
                Some(
                    serde_json::from_str::<serde_json::Value>(raw).map_err(|error| {
                        CoreError::invalid(format!("Invalid result schema: {error}"))
                    })?,
                )
            } else if *node_purpose == Some(AgentTaskKind::PreparePullRequest) {
                Some(crate::pulls::prepare_pull_request_schema())
            } else {
                None
            }
        } else {
            None
        };
        let snapshot = Box::new(TaskSnapshot {
            definition: TaskDefinition {
                id: crate::ids::TaskDefinitionId::generate(),
                revision: 1,
                name: node.label.clone(),
                template: instructions,
                plain_text: true,
                parameters: Vec::new(),
                execution_policy: execution_policy.clone(),
                result_schema,
            },
            prompt: prompt.clone(),
        });
        let pull = crate::pulls::store::for_stream(&*self.lock()?, run.stream_id)?;
        let mut task = match (purpose, pull.as_ref()) {
            (Some(AgentTaskKind::LocalReview), _) => AgentTask::LocalReview {
                snapshot,
                previous_review_id,
            },
            (Some(AgentTaskKind::PreparePullRequest), _) => {
                AgentTask::PreparePullRequest { snapshot }
            }
            (Some(AgentTaskKind::AddressComments), _) => AgentTask::AddressComments {
                snapshot,
                comment_ids,
            },
            (Some(purpose), Some(pull)) => AgentTask::Definition {
                number: pull.snapshot.number,
                definition_id: snapshot.definition.id,
                purpose,
                snapshot: Some(snapshot),
                comment_ids,
            },
            (Some(_) | None, None) | (None, Some(_)) => AgentTask::AutomationTask {
                snapshot,
                person_started_build: purpose.is_none()
                    && run.person_started()
                    && run.stage() == Some(WorkflowStage::Build),
            },
        };
        let reviews = self.agent_review_context(run.stream_id, &task, &mut prompt)?;
        if !reviews.is_empty()
            && let Some(snapshot) = task.snapshot_mut()
        {
            snapshot.prompt.clone_from(&prompt);
        }
        Ok(PreparedStep {
            prompt,
            task,
            reviews,
        })
    }

    fn stop_if_step_interrupted(
        &self,
        run_id: StreamRunId,
        visit: u32,
        node_id: &str,
    ) -> Result<(), CoreError> {
        let current = load(&*self.lock()?, run_id)?;
        let stopped = current
            .steps
            .iter()
            .find(|step| step.visit == visit && step.node_id == node_id)
            .filter(|step| step.status == StreamStepStatus::Interrupted)
            .and_then(|step| step.session_id);
        if let Some(session_id) = stopped {
            self.stop_run_session(session_id)?;
        }
        Ok(())
    }

    fn follow_up_stream_step<F>(
        &self,
        id: ActionId,
        launch: &SessionLaunch<'_>,
        session: &Session,
        outcome: F,
    ) -> Result<ActionOutcome, CoreError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>, Session, bool) -> Result<ActionOutcome, CoreError>,
    {
        crate::sessions::approval_level::validate(
            launch.approval_level,
            session.provider,
            &session.execution_policy,
        )?;
        {
            let conn = self.lock()?;
            link_session(&conn, id, session)?;
            let _updated = conn.execute(
                "UPDATE sessions SET task = ?2 WHERE id = ?1",
                params![session.id, serde_json::to_string(&launch.task)?],
            )?;
        }
        let (model, effort) =
            if session.provider == SessionProvider::Codex && session.provider == launch.provider {
                (launch.model, launch.effort)
            } else {
                (None, None)
            };
        let _sent = self.send_follow_up(
            id,
            session.id,
            launch.prompt,
            launch.files,
            crate::sessions::TurnOptions {
                approval_level: launch.approval_level,
                model,
                effort,
                purpose: crate::sessions::TurnPurpose::Task,
                spoken: false,
            },
        )?;
        self.commit(id, |tx| {
            let session = crate::sessions::store::require_session(tx, session.id)?;
            settle_for_session(
                tx,
                session.id,
                session.state,
                session.state_detail.as_deref(),
                self.now(),
            )?;
            outcome(tx, session, false)
        })
    }
}

struct PreparedStep {
    prompt: String,
    task: AgentTask,
    reviews: Vec<(SessionId, String)>,
}

fn session_for_source_node(
    conn: &Connection,
    run: &StreamRun,
    source_id: &str,
    launch: &SessionLaunch<'_>,
) -> Result<Option<Session>, CoreError> {
    let Some(source) = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == source_id)
    else {
        return Ok(None);
    };
    let target_id = run
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == source_id && step.session_id.is_some())
        .and_then(|step| step.session_id)
        .or_else(|| {
            matches!(source.body, NodeBody::Planning)
                .then_some(run.planning_session_id)
                .flatten()
        });
    let Some(session_id) = target_id else {
        return Ok(None);
    };
    let Some(session) = crate::sessions::store::sessions_for_stream(conn, run.stream_id, u32::MAX)?
        .into_iter()
        .find(|session| session.id == session_id)
    else {
        return Ok(None);
    };
    let environment = db::environment_for_stream(conn, run.stream_id)?;
    let usable = session.ended_at.is_none()
        && environment
            .as_ref()
            .is_some_and(|env| env.id == session.environment_id)
        && session.execution_policy == launch.execution_policy
        && session.provider == launch.provider;
    Ok(usable.then_some(session))
}

const NO_CHANGES: &str = "The build left no changes, so there's no pull request to open. Build again, or mark the stream Done.";

const REFUSED: &str =
    "An agent marked a blocking finding as won't fix. Resolve or reopen it, then continue.";

/// Whether the step claimed at `visit` is still running.
fn is_same_step(run: &mut StreamRun, visit: u32) -> bool {
    run.is_active() && run.running_step().is_some_and(|step| step.visit == visit)
}

/// A step that just started keeps its pending switch until it ends.
fn settle_unless_running(
    conn: &Connection,
    run: &mut StreamRun,
    id: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    if run.state() == StreamRunState::Running {
        save(conn, run, Some(id), now)
    } else {
        settle(conn, run, Some(id), now)
    }
}

/// Stable occurrence fingerprint for an automatic State → Action rule so it
/// runs once per occurrence and re-arms once the condition clears or changes.
fn state_action_fingerprint_with_pull(
    conn: &Connection,
    stream_id: StreamId,
    rule: crate::readiness::RuleId,
    pull: Option<&crate::pulls::PullRequest>,
) -> Result<String, CoreError> {
    use crate::readiness::RuleId;
    if let Some(pull) = pull
        && crate::readiness::PR_CONDITIONS.contains(&rule)
    {
        return super::helpers::condition_key(conn, pull, rule);
    }
    match (rule, pull) {
        (RuleId::PrReviewCommentsOpen, Some(pull)) => {
            let mut threads: Vec<_> = pull
                .snapshot
                .review_threads
                .iter()
                .map(|thread| (&thread.id, &thread.created_at))
                .collect();
            threads.sort();
            Ok(serde_json::to_string(&serde_json::json!({
                "condition": rule,
                "pullRequest": pull.snapshot.url,
                "head": pull.snapshot.head_sha,
                "unresolved": pull.snapshot.unresolved_threads,
                "threads": threads,
            }))?)
        }
        (
            RuleId::PrMergeQueueRejected
            | RuleId::PrAgentReviewNeeded
            | RuleId::PrAgentReReviewNeeded
            | RuleId::PrBranchUpdateAvailable
            | RuleId::PrReviewAvailable
            | RuleId::PrReReviewAvailable,
            Some(pull),
        ) => Ok(serde_json::to_string(&serde_json::json!({
            "condition": rule,
            "pullRequest": pull.snapshot.url,
            "head": pull.snapshot.head_sha,
            "base": pull.snapshot.base_branch,
            "mergeState": pull.snapshot.merge_state,
        }))?),
        (RuleId::LocalCommentsOpen, _) => {
            let mut ids: Vec<_> = crate::review_comments::stream_comments(conn, stream_id)?
                .into_iter()
                .filter(|comment| comment.status == crate::review_comments::CommentStatus::Open)
                .map(|comment| comment.id)
                .collect();
            ids.sort();
            Ok(serde_json::to_string(&serde_json::json!({
                "condition": rule,
                "openComments": ids,
            }))?)
        }
        _ => {
            let latest_review = crate::code_reviews::list(conn, stream_id)?
                .into_iter()
                .last()
                .map(|review| review.id);
            Ok(serde_json::to_string(&serde_json::json!({
                "condition": rule,
                "latestReview": latest_review,
            }))?)
        }
    }
}

/// Finds the first matching automatic State → Action rule (by workflow list
/// order) whose current occurrence has not yet been consumed.
fn next_automatic_state_action(
    conn: &Connection,
    run: &StreamRun,
    now: Timestamp,
    push: Option<&crate::pulls::PushedHead>,
    observation: Option<&crate::stream_code::CachedGitObservation>,
) -> Result<Option<(String, String)>, CoreError> {
    if !run.is_active() || run.state() != StreamRunState::NeedsYou || run.held() {
        return Ok(None);
    }
    let Some(attached) = run.definition.attached.as_ref() else {
        return Ok(None);
    };
    if !attached.state_actions.iter().any(|rule| rule.automatic) {
        return Ok(None);
    }
    let stream = db::require_stream(conn, run.stream_id)?;
    // An Issue only plans: nothing builds, reviews or ships it on its own.
    if stream.kind == crate::domain::StreamKind::Issue {
        return Ok(None);
    }
    let snoozes = crate::snooze::load_tree(conn, now, run.stream_id)?;
    let attention = crate::snooze::effective_attention(&stream, snoozes.get(&run.stream_id));
    if attention != Attention::Active {
        return Ok(None);
    }
    if let Some(environment) = db::environment_for_stream(conn, run.stream_id)?
        && environment.state == crate::domain::EnvironmentState::Retired
    {
        return Ok(None);
    }
    if waiting_reason_busy_or_limited(conn, run.stream_id)? {
        return Ok(None);
    }
    let context =
        crate::queries::StreamRuleContext::load(conn, run.stream_id, now, push, observation)?;
    for rule in &attached.state_actions {
        if !rule.automatic {
            continue;
        }
        if !context.automatic_rule_holds(conn, rule.state)? {
            continue;
        }
        let fingerprint =
            state_action_fingerprint_with_pull(conn, run.stream_id, rule.state, context.pull())?;
        if run.state_action_fingerprints.get(&rule.id) == Some(&fingerprint) {
            continue;
        }
        return Ok(Some((rule.id.clone(), fingerprint)));
    }
    Ok(None)
}

fn waiting_reason_busy_or_limited(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<bool, CoreError> {
    let busy: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL
                AND state IN {SESSION_WORKING_STATES})
             OR EXISTS(SELECT 1 FROM workflow_runs WHERE stream_id = ?1
                AND status IN {WORKFLOW_EXECUTING_STATUSES})"
        ),
        [stream_id],
        |row| row.get(0),
    )?;
    Ok(busy || super::limit::reached(conn)?.is_some())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::tools::env::ToolPaths;

    #[test]
    fn advance_stream_runs_evaluates_stream_once_across_state_action_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let run_id = StreamRunId::generate();
        {
            let conn = core.lock().unwrap();
            // Seed 800 unrelated streams so repeated tree_summaries calls show up clearly.
            conn.execute_batch(
                r"
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 800)
                INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                SELECT printf('00000000-0000-7000-8000-%012d', i), 'Other ' || i, '', 'user', 'active', i, i
                FROM n;
                ",
            )
            .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, 'Target', 'Intent', 'user', 'active', 900, 900)",
                    params![stream_id],
                )
                .unwrap();
            // Load the seeded Semi-automatic workflow and mark all its state-action
            // rules automatic so we exercise multi-rule evaluation on one stream.
            let mut workflow = store::require(
                &conn,
                WorkflowId::parse("00000000-0000-7002-8000-000000000002").unwrap(),
            )
            .unwrap();
            for rule in &mut workflow.definition.attached.as_mut().unwrap().state_actions {
                rule.automatic = true;
            }
            let auto_rules: Vec<String> = workflow
                .definition
                .attached
                .as_ref()
                .unwrap()
                .state_actions
                .iter()
                .filter(|rule| rule.automatic)
                .map(|rule| rule.id.clone())
                .collect();
            assert!(
                auto_rules.len() >= 3,
                "expected Semi-automatic workflow to have >= 3 state-action rules"
            );
            let mut fingerprints = BTreeMap::new();
            for rule_id in auto_rules.iter().take(3) {
                let _previous = fingerprints.insert(rule_id.clone(), "stale-fp".to_owned());
            }
            let mut run = StreamRun::new(
                stream_id,
                ApprovedWorkflow {
                    revision: workflow.revision,
                    definition: workflow.definition,
                },
                Some("pull_request"),
                Timestamp::from_millis(900),
            );
            run.id = run_id;
            run.rest(false);
            run.state_action_fingerprints = fingerprints;
            insert(&conn, &run, None, Timestamp::from_millis(900)).unwrap();
        }

        let steps = Arc::new(AtomicU64::new(0));
        {
            let mut conn = core.lock().unwrap();
            let counter = Arc::clone(&steps);
            conn.progress_handler(
                1000,
                Some(move || {
                    let _previous = counter.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        }
        let mut pass = super::super::runner::RunnerPass::default();
        let mut errors = Vec::new();
        core.advance_stream_runs(&mut pass, &mut errors).unwrap();
        {
            let mut conn = core.lock().unwrap();
            conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        }
        assert!(errors.is_empty(), "{errors:?}");
        // Stale fingerprints should have been cleared.
        let reloaded = load(&core.lock().unwrap(), run_id).unwrap();
        assert!(reloaded.state_action_fingerprints.is_empty());

        let taken = steps.load(Ordering::Relaxed);
        assert!(
            taken < 40,
            "advance_stream_runs took {taken}k VM steps for 1 active run with multiple state-action rules"
        );
    }

    fn count_vm_steps<T>(core: &Core, run: impl FnOnce() -> T) -> (T, u64) {
        let steps = Arc::new(AtomicU64::new(0));
        {
            let mut conn = core.lock().unwrap();
            let counter = Arc::clone(&steps);
            conn.progress_handler(
                1000,
                Some(move || {
                    let _previous = counter.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        }
        let value = run();
        {
            let mut conn = core.lock().unwrap();
            conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        }
        (value, steps.load(Ordering::Relaxed))
    }

    fn seed_many_active_runs(
        core: &Core,
        auto_state_actions: bool,
        stale_fingerprints_for: u32,
    ) -> Vec<(StreamId, StreamRunId)> {
        let conn = core.lock().unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"
            INSERT INTO repositories (id, clone_path, default_branch, github_owner, github_name, created_at)
            VALUES ('00000000-0000-7000-7000-000000000001', '/tmp/widgets', 'main', 'acme', 'widgets', 1);

            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
            INSERT INTO streams (id, repository_id, parent_id, title, intent, origin, attention, created_at, updated_at)
            SELECT printf('00000000-0000-7000-8000-%012d', i),
                '00000000-0000-7000-7000-000000000001',
                CASE WHEN i % 10 = 1 THEN NULL ELSE printf('00000000-0000-7000-8000-%012d', i - (i - 1) % 10) END,
                'Stream ' || i, 'Intent ' || i, 'user',
                CASE WHEN i <= 40 THEN 'active' ELSE 'done' END,
                i * 1000, i * 1000 + 500
            FROM n;

            INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
            SELECT replace(id, '-8000-', '-c000-'), id, 'acme', 'widgets',
                CAST(substr(id, 25) AS INTEGER),
                CASE WHEN attention = 'active' THEN 'open' ELSE 'merged' END,
                json_set('{"title":"PR","url":"https://github.com/acme/widgets/pull/1","isDraft":false,"viewerIsAuthor":true,"reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],"reviewRequestedFrom":["alice"],"checks":{"state":"passing","passed":3,"failed":0,"pending":0,"failing":[]},"mergeable":"mergeable","mergeState":"CLEAN","autoMerge":false,"additions":10,"deletions":2,"changedFiles":1,"updatedAt":"","reviewThreads":[]}',
                    '$.number', CAST(substr(id, 25) AS INTEGER),
                    '$.state', CASE WHEN attention = 'active' THEN 'open' ELSE 'merged' END,
                    '$.headBranch', 'branch-' || CAST(substr(id, 25) AS INTEGER),
                    '$.baseBranch', 'main',
                    '$.headSha', 'sha-' || CAST(substr(id, 25) AS INTEGER)),
                updated_at, created_at
            FROM streams;

            INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at, ended_at)
            SELECT replace(id, '-8000-', '-a000-'), id, replace(id, '-8000-', '-e000-'),
                'codex', 'thread-' || id, 'Session', '', 'idle',
                created_at, updated_at, CASE WHEN attention = 'active' THEN NULL ELSE updated_at END
            FROM streams;
            "#,
        )
        .unwrap();

        let mut workflow = store::require(
            &conn,
            WorkflowId::parse("00000000-0000-7002-8000-000000000002").unwrap(),
        )
        .unwrap();
        if auto_state_actions {
            for rule in &mut workflow.definition.attached.as_mut().unwrap().state_actions {
                if matches!(
                    rule.id.as_str(),
                    "pr-conflicts"
                        | "pr-failing-checks"
                        | "pr-changes-requested"
                        | "pr-review-comments"
                ) {
                    rule.automatic = true;
                }
            }
        }
        let mut created = Vec::new();
        for i in 1..=40_u32 {
            let sid = StreamId::parse(&format!("00000000-0000-7000-8000-{i:012}")).unwrap();
            let rid = StreamRunId::parse(&format!("00000000-0000-7000-f000-{i:012}")).unwrap();
            let mut run = StreamRun::new(
                sid,
                ApprovedWorkflow {
                    revision: workflow.revision,
                    definition: workflow.definition.clone(),
                },
                Some("respond"),
                Timestamp::from_millis(50_000),
            );
            run.id = rid;
            run.rest(false);
            if i <= stale_fingerprints_for {
                let _previous = run
                    .state_action_fingerprints
                    .insert("pr-failing-checks".to_owned(), "stale-fp".to_owned());
                let _previous = run
                    .state_action_fingerprints
                    .insert("pr-conflicts".to_owned(), "stale-fp-2".to_owned());
            }
            insert(&conn, &run, None, Timestamp::from_millis(50_000)).unwrap();
            created.push((sid, rid));
        }
        created
    }

    #[test]
    fn advance_stream_runs_batches_context_and_limits_across_many_active_runs() {
        let dir = tempfile::tempdir().unwrap();
        let tools = ToolPaths::from_path_env("", crate::tools::env::PathSource::Fallback, None);
        let mut deps = crate::CoreDeps::system(tools, dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let runs = seed_many_active_runs(&core, true, 5);

        // First pass clears stale fingerprints on runs 1..=5 and evaluates all 40 active runs.
        let mut pass = super::super::runner::RunnerPass::default();
        let mut errors = Vec::new();
        let (result, first_steps) =
            count_vm_steps(&core, || core.advance_stream_runs(&mut pass, &mut errors));
        result.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(pass.started, 0);
        for (_, rid) in runs.iter().take(5) {
            let reloaded = load(&core.lock().unwrap(), *rid).unwrap();
            assert!(
                reloaded.state_action_fingerprints.is_empty(),
                "stale fingerprint should have cleared for {rid}"
            );
        }

        // Second (steady-state idle) pass evaluates all 40 active runs in one batched pass.
        let (result, idle_steps) =
            count_vm_steps(&core, || core.advance_stream_runs(&mut pass, &mut errors));
        result.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(pass.started, 0);
        assert!(
            first_steps < 120,
            "first advance_stream_runs pass took {first_steps}k VM steps for 40 active runs"
        );
        assert!(
            idle_steps < 100,
            "idle advance_stream_runs pass took {idle_steps}k VM steps for 40 active runs"
        );
    }

    #[test]
    fn advance_stream_runs_avoids_per_run_reloads_for_manual_idle_runs() {
        let dir = tempfile::tempdir().unwrap();
        let tools = ToolPaths::from_path_env("", crate::tools::env::PathSource::Fallback, None);
        let mut deps = crate::CoreDeps::system(tools, dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let _runs = seed_many_active_runs(&core, false, 0);

        let mut pass = super::super::runner::RunnerPass::default();
        let mut errors = Vec::new();
        let (result, idle_steps) =
            count_vm_steps(&core, || core.advance_stream_runs(&mut pass, &mut errors));
        result.unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(pass.started, 0);
        assert!(
            idle_steps < 5,
            "manual idle advance_stream_runs pass took {idle_steps}k VM steps for 40 active runs"
        );
    }

    #[test]
    fn advance_stream_runs_preserves_snooze_rearm_and_pr_transitions_in_batch() {
        let dir = tempfile::tempdir().unwrap();
        let tools = ToolPaths::from_path_env("", crate::tools::env::PathSource::Fallback, None);
        let mut deps = crate::CoreDeps::system(tools, dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let runs = seed_many_active_runs(&core, true, 2);
        let (snoozed_stream, snoozed_run) = runs[0];
        let (merged_stream, merged_run) = runs[1];
        let (closed_stream, closed_run) = runs[2];
        let (failing_snoozed_stream, failing_snoozed_run) = runs[3];
        {
            let conn = core.lock().unwrap();
            // Snooze stream 1 (with stale fingerprint) and stream 4 (with failing checks).
            let future = core.now().plus_millis(86_400_000);
            let _rows = conn
                .execute(
                    "UPDATE streams SET attention = 'snoozed', snoozed_until = ?1, snoozed_at = 1, snooze_scope = 'stream'
                     WHERE id IN (?2, ?3)",
                    params![future, snoozed_stream, failing_snoozed_stream],
                )
                .unwrap();
            // Stream 4 has failing checks, but because it's snoozed it must not fire.
            let _rows = conn
                .execute(
                    "UPDATE pull_requests SET snapshot_json = json_set(snapshot_json, '$.checks.state', 'failing', '$.checks.failed', 1)
                     WHERE stream_id = ?1",
                    [failing_snoozed_stream],
                )
                .unwrap();
            // Stream 2's PR merged -> run should finish.
            let _rows = conn
                .execute(
                    "UPDATE pull_requests SET state = 'merged', snapshot_json = json_set(snapshot_json, '$.state', 'merged')
                     WHERE stream_id = ?1",
                    [merged_stream],
                )
                .unwrap();
            // Stream 3's PR closed -> run should ask about close.
            let _rows = conn
                .execute(
                    "UPDATE pull_requests SET state = 'closed', snapshot_json = json_set(snapshot_json, '$.state', 'closed')
                     WHERE stream_id = ?1",
                    [closed_stream],
                )
                .unwrap();
        }

        let mut pass = super::super::runner::RunnerPass::default();
        let mut errors = Vec::new();
        core.advance_stream_runs(&mut pass, &mut errors).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert!(pass.started >= 2);

        let conn = core.lock().unwrap();
        // Snoozed stream 1 still had its stale fingerprints cleared.
        assert!(
            load(&conn, snoozed_run)
                .unwrap()
                .state_action_fingerprints
                .is_empty()
        );
        // Snoozed stream 4 with failing checks did NOT start a state action.
        let snoozed_failing = load(&conn, failing_snoozed_run).unwrap();
        assert_eq!(snoozed_failing.state(), StreamRunState::NeedsYou);
        assert!(snoozed_failing.active_state_action().is_none());
        // Merged PR finished its run.
        assert_eq!(
            load(&conn, merged_run).unwrap().state(),
            StreamRunState::Finished
        );
        // Closed PR asked about close.
        let closed = load(&conn, closed_run).unwrap();
        assert_eq!(closed.state(), StreamRunState::NeedsYou);
        assert!(closed.asked_about_close());
    }
}
