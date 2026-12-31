//! A stream's chosen workflow and human checkpoints. Operational progress is
//! projected from the same PR, worktree, and review records as the other tabs.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::code_reviews::{self, ReviewKind, ReviewStatus};
use crate::domain::{Stream, text_enum};
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, EventId, StreamId};
use crate::prompts::AgentTaskKind;
use crate::pulls::{PullRequest, PullRequestSnapshot, PullRequestState, ReviewState};
use crate::queries::{SessionSummary, StreamSummary};
use crate::readiness::{LocalChangesFact, LocalReviewState, RuleId};
use crate::time::Timestamp;
use crate::{Core, db, error::CoreError};

mod classifier;
pub use classifier::WorkflowSessionActivity;
pub(crate) use classifier::WorkflowSessionObservations;

text_enum!(
    StreamWorkflowTemplate {
        Deliver => "deliver",
        Review => "review",
    }
);

text_enum!(
    StreamWorkflowStage {
        Planning => "planning",
        Implement => "implement",
        LocalReview => "local_review",
        CreatePullRequest => "create_pull_request",
        PullRequest => "pull_request",
        Revise => "revise",
        Merge => "merge",
        Findings => "findings",
        Checkout => "checkout",
        Review => "review",
        Share => "share",
        EditBranch => "edit_branch",
        WaitingForAuthor => "waiting_for_author",
        Finished => "finished",
    }
);

text_enum!(
    /// The overall phase a tracked stage belongs to.
    #[derive(PartialOrd, Ord)]
    WorkflowStage {
        Planning => "planning",
        Build => "build",
        LocalReview => "local_review",
        PullRequest => "pull_request",
        Review => "review",
        Done => "done",
    }
);

impl WorkflowStage {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Planning => "Planning",
            Self::Build => "Build",
            Self::LocalReview => "Local review",
            Self::PullRequest => "Pull request",
            Self::Review => "Review",
            Self::Done => "Done",
        }
    }
}

impl StreamWorkflowStage {
    /// `Merge` also covers a merged pull request, so whether it has merged
    /// comes from the pull request itself.
    pub const fn broad(self) -> WorkflowStage {
        match self {
            Self::Planning => WorkflowStage::Planning,
            Self::Implement => WorkflowStage::Build,
            Self::LocalReview | Self::CreatePullRequest => WorkflowStage::LocalReview,
            Self::PullRequest | Self::Revise | Self::Merge => WorkflowStage::PullRequest,
            Self::Checkout
            | Self::Review
            | Self::Share
            | Self::EditBranch
            | Self::WaitingForAuthor => WorkflowStage::Review,
            Self::Findings | Self::Finished => WorkflowStage::Done,
        }
    }
}

/// Where the Workflow tab says a stream is, for its attached workflow's run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tracking {
    pub stage: Option<WorkflowStage>,
    pub detailed: Option<StreamWorkflowStage>,
    /// The person's saved decision, if they've made one.
    pub decision: Option<StreamWorkflowStage>,
    pub pull: Option<PullRequestState>,
    /// A person merged the stream into the main branch locally.
    pub merged_locally: bool,
    /// Without a GitHub remote, the code changed after the run's agent
    /// review, so that work goes back through review, commit and merge.
    pub reworked: bool,
}

use StreamWorkflowStage as Stage;
use StreamWorkflowTemplate as Template;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamWorkflowInstance {
    pub template: Template,
    pub stage: Stage,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamWorkflowView {
    pub instance: Option<StreamWorkflowInstance>,
    pub current: Option<Stage>,
    pub suggested_template: Template,
    /// Offered starts, with the recommended one first.
    pub deliver_starts: Vec<Stage>,
    pub review_starts: Vec<Stage>,
    pub decisions: Vec<Stage>,
    pub session_activity: Option<WorkflowSessionActivity>,
    pub session_activity_error: Option<String>,
}

fn stored(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<(StreamWorkflowInstance, Option<String>)>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT template, stage, head FROM stream_workflows WHERE stream_id = ?1",
            [stream_id],
            |row| {
                Ok((
                    StreamWorkflowInstance {
                        template: row.get(0)?,
                        stage: row.get(1)?,
                    },
                    row.get(2)?,
                ))
            },
        )
        .optional()?)
}

pub(crate) fn stored_decision(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<Stage>, CoreError> {
    Ok(stored(conn, stream_id)?.map(|(instance, _)| instance.stage))
}

/// Why nothing builds an Issue stream.
pub(crate) const ISSUES_PLAN: &str = "Issue streams plan; create a Delivery sub-stream to build";

/// Refuses to move an Issue stream out of Planning: it never builds.
pub(crate) fn refuse_building_an_issue(stream: &Stream, stage: Stage) -> Result<(), CoreError> {
    if stream.kind == crate::domain::StreamKind::Issue && stage != Stage::Planning {
        return Err(CoreError::invalid(ISSUES_PLAN));
    }
    Ok(())
}

/// Saves the stage an attached workflow is at, where the Workflow tab keeps
/// its own. Steps that settle without a person's action pass no action.
pub(crate) fn write_workflow_decision(
    tx: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    stage: Stage,
    now: Timestamp,
) -> Result<(), CoreError> {
    refuse_building_an_issue(stream, stage)?;
    let attached = stored(tx, stream.id)?.is_none();
    let _rows = tx.execute(
        "INSERT INTO stream_workflows (stream_id, template, stage, head) VALUES (?1, ?2, ?3, NULL)
         ON CONFLICT(stream_id) DO UPDATE SET template = excluded.template, stage = excluded.stage, head = NULL",
        params![stream.id, Template::Deliver, stage],
    )?;
    db::insert_event(
        tx,
        &Event {
            id: EventId::generate(),
            stream_id: Some(stream.id),
            repository_id: stream.repository_id,
            action_id,
            payload: EventPayload::StreamWorkflowChanged {
                template: Template::Deliver,
                stage,
                attached,
            },
            occurred_at: now,
        },
    )
}

pub(crate) fn is_planning(conn: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
    Ok(stored_decision(conn, stream_id)? == Some(Stage::Planning))
}

/// Every stream (or only `scope`) whose Workflow is at Planning, for readiness.
pub(crate) fn planning(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<std::collections::HashSet<StreamId>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?2))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id FROM stream_workflows WHERE stage = ?1 {filter}"
    ))?;
    let rows = if let Some(scope) = scope {
        statement
            .query_map(params![Stage::Planning, scope], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    } else {
        statement
            .query_map([Stage::Planning], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    Ok(rows)
}

/// Whether the stream's latest local review is still running.
fn local_review_running(conn: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
    Ok(code_reviews::list(conn, stream_id)?
        .into_iter()
        .rev()
        .find(|review| review.kind == ReviewKind::Review)
        .is_some_and(|review| review.status == ReviewStatus::Running))
}

/// Starts a new stream in Planning. Its creation event already records that
/// it began, so this adds no event of its own.
pub(crate) fn start_in_planning(conn: &Connection, stream_id: StreamId) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO stream_workflows (stream_id, template, stage, head) VALUES (?1, ?2, ?3, NULL)",
        params![stream_id, Template::Deliver, Stage::Planning],
    )?;
    Ok(())
}

/// Leaves Planning when an agent starts building, or a session is observed
/// changing code or completing a build. `action_id` is the agent's request.
pub(crate) fn observe_build_started(
    conn: &Connection,
    stream_id: StreamId,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    if !is_planning(conn, stream_id)? {
        return Ok(());
    }
    let stream = db::require_stream(conn, stream_id)?;
    // An Issue stays in Planning whatever its sessions do.
    if stream.kind == crate::domain::StreamKind::Issue {
        return Ok(());
    }
    let _rows = conn.execute(
        "UPDATE stream_workflows SET template = ?2, stage = ?3, head = NULL
         WHERE stream_id = ?1",
        params![stream_id, Template::Deliver, Stage::Implement],
    )?;
    db::insert_event(
        conn,
        &Event {
            id: EventId::generate(),
            stream_id: Some(stream.id),
            repository_id: stream.repository_id,
            action_id,
            payload: EventPayload::StreamWorkflowChanged {
                template: Template::Deliver,
                stage: Stage::Implement,
                attached: false,
            },
            occurred_at: now,
        },
    )
}

/// The saved decision that still applies, or what the facts suggest. Planning
/// ends with a pull request, whose author decides which stages follow.
fn effective_instance(
    saved: Option<(StreamWorkflowInstance, Option<String>)>,
    pr: Option<&PullRequestSnapshot>,
    checked_out: bool,
) -> (StreamWorkflowInstance, Option<String>) {
    saved
        .filter(|(instance, _)| instance.stage != Stage::Planning || pr.is_none())
        .unwrap_or_else(|| (inferred_instance(pr, checked_out), None))
}

fn has_open_local_comments(conn: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM review_comments WHERE stream_id = ?1 AND {})",
            crate::review_comments::OPEN_HERE
        ),
        [stream_id],
        |row| row.get(0),
    )?)
}

fn is_pr_fix_task(task: &crate::prompts::AgentTask) -> bool {
    matches!(
        task.kind(),
        AgentTaskKind::AddressReview
            | AgentTaskKind::FixFailingChecks
            | AgentTaskKind::ResolveMergeConflicts
            | AgentTaskKind::AddressComments
            | AgentTaskKind::MergeBaseBranch
            | AgentTaskKind::RebaseBranch
    )
}

fn has_active_pr_fix_session(sessions: &[SessionSummary]) -> bool {
    sessions.iter().any(|summary| {
        summary.session.state.is_active()
            && summary.session.task.as_ref().is_some_and(is_pr_fix_task)
    })
}

fn has_active_pr_fix_session_in_db(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<bool, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT task FROM sessions
         WHERE stream_id = ?1 AND state IN {} AND task IS NOT NULL",
        db::SESSION_WORKING_STATES
    ))?;
    let rows = statement.query_map([stream_id], |row| {
        db::optional_json_column::<crate::prompts::AgentTask>(row, 0)
    })?;
    for row in rows {
        if row?.as_ref().is_some_and(is_pr_fix_task) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn inferred_instance(
    pr: Option<&PullRequestSnapshot>,
    checked_out: bool,
) -> StreamWorkflowInstance {
    if let Some(pr) = pr.filter(|pr| !pr.viewer_is_author) {
        let stage = if pr.state != PullRequestState::Open {
            Stage::Finished
        } else if waiting_for_author(pr) {
            Stage::WaitingForAuthor
        } else if checked_out {
            Stage::Review
        } else {
            Stage::Checkout
        };
        StreamWorkflowInstance {
            template: Template::Review,
            stage,
        }
    } else {
        StreamWorkflowInstance {
            template: Template::Deliver,
            stage: if pr.is_some() {
                Stage::PullRequest
            } else {
                Stage::Implement
            },
        }
    }
}

pub(crate) struct ProjectionInput<'a> {
    pub summary: &'a StreamSummary,
    pub pr: Option<&'a PullRequest>,
    pub checked_out: bool,
    /// Whether the checkout is on the pull request's head branch, so its
    /// local edits are edits to the pull request.
    pub on_pr_branch: bool,
    pub local_changes: Option<LocalChangesFact>,
    pub sessions: &'a [SessionSummary],
}

fn waiting_for_author(pr: &PullRequestSnapshot) -> bool {
    pr.viewer_review == Some(ReviewState::ChangesRequested)
        && !pr.changed_since_your_review()
        && !pr.review_requested_from_viewer
}

fn starting_stages(
    template: Template,
    pr: Option<&PullRequestSnapshot>,
    checked_out: bool,
) -> Vec<Stage> {
    match (template, pr) {
        (Template::Deliver, Some(pr)) if pr.viewer_is_author => vec![Stage::PullRequest],
        (Template::Deliver, None) => vec![Stage::Planning, Stage::Implement],
        (Template::Review, None) => vec![Stage::Checkout],
        (Template::Review, Some(pr))
            if !pr.viewer_is_author && pr.state == PullRequestState::Open =>
        {
            if waiting_for_author(pr) {
                vec![Stage::WaitingForAuthor]
            } else if checked_out {
                vec![Stage::Review, Stage::Share]
            } else {
                vec![Stage::Checkout]
            }
        }
        _ => Vec::new(),
    }
}

fn decision_stages(
    instance: StreamWorkflowInstance,
    pr: Option<&PullRequestSnapshot>,
    checked_out: bool,
) -> Vec<Stage> {
    match (instance.template, instance.stage, pr) {
        // A person can build it themselves at any time. Planning has no other
        // way out: Plan keeps it at Planning, and Done or Snooze drop it.
        (Template::Deliver, Stage::Planning, None) => vec![Stage::Implement],
        (Template::Review, stage, Some(pr))
            if stage != Stage::Finished
                && !pr.viewer_is_author
                && pr.state == PullRequestState::Open =>
        {
            let mut stages = Vec::new();
            if checked_out && !waiting_for_author(pr) {
                stages.push(Stage::Share);
            }
            stages.push(Stage::Finished);
            stages
        }
        _ => Vec::new(),
    }
}

pub(crate) fn view(
    conn: &Connection,
    input: &ProjectionInput<'_>,
) -> Result<StreamWorkflowView, CoreError> {
    let summary = input.summary;
    let id = summary.stream.id;
    let stored = stored(conn, id)?;
    let pr = input.pr.map(|pr| &pr.snapshot);
    let checked_out = input.checked_out;
    // Edits on another branch aren't work on the pull request.
    let local_changes = input
        .local_changes
        .filter(|_| pr.is_none() || input.on_pr_branch);
    let suggested_template = if pr.is_some_and(|pr| !pr.viewer_is_author) {
        Template::Review
    } else {
        Template::Deliver
    };
    let mut deliver_starts = starting_stages(Template::Deliver, pr, checked_out);
    let review_starts = starting_stages(Template::Review, pr, checked_out);
    let pending = |rule| {
        summary
            .status
            .pending_actions
            .iter()
            .any(|item| item.rule == rule)
    };
    let has_code_changes = local_changes.is_some_and(|code| code.has_commits || code.dirty);
    if pr.is_none()
        && (has_code_changes
            || pending(RuleId::LocalReviewAvailable)
            || pending(RuleId::LocalReReviewAvailable)
            || pending(RuleId::LocalCommentsOpen)
            || pending(RuleId::PrReadyToCreate)
            || pending(RuleId::LocalReadyToCommit)
            || pending(RuleId::LocalReadyToMerge))
    {
        deliver_starts.reverse();
    }
    let (instance, head) = effective_instance(stored, pr, checked_out);
    let active_pr_fix = has_active_pr_fix_session(input.sessions);
    let current = match instance.template {
        Template::Deliver => deliver_stage(
            conn,
            id,
            instance,
            pr,
            local_changes,
            active_pr_fix,
            &pending,
        )?,
        Template::Review => reviewer_stage(
            conn,
            id,
            instance,
            head.as_deref(),
            pr,
            checked_out,
            local_changes,
        )?,
    };
    let mut decisions = decision_stages(instance, pr, checked_out);
    decisions.retain(|stage| {
        *stage != current && (*stage != Stage::Implement || current == Stage::Planning)
    });
    Ok(StreamWorkflowView {
        instance: Some(instance),
        current: Some(current),
        suggested_template,
        deliver_starts,
        review_starts,
        decisions,
        session_activity: None,
        session_activity_error: None,
    })
}

fn deliver_stage(
    conn: &Connection,
    id: StreamId,
    instance: StreamWorkflowInstance,
    pr: Option<&PullRequestSnapshot>,
    local_changes: Option<LocalChangesFact>,
    active_pr_fix: bool,
    pending: &dyn Fn(RuleId) -> bool,
) -> Result<Stage, CoreError> {
    if let Some(pr) = pr {
        return Ok(if pr.state == PullRequestState::Merged {
            Stage::Merge
        } else if pr.state == PullRequestState::Open {
            let has_local_edits = local_changes.is_some_and(|code| code.dirty || code.unpushed);
            if has_local_edits || active_pr_fix {
                Stage::Revise
            } else if !pending(RuleId::PrMergeQueueRejected)
                && (pending(RuleId::PrReadyToMerge)
                    || pending(RuleId::PrAutoMerge)
                    || pending(RuleId::PrMergeQueued))
            {
                Stage::Merge
            } else {
                Stage::PullRequest
            }
        } else {
            Stage::PullRequest
        });
    }
    // Merged locally, its work is done, unless there's new work to merge
    // (the probe reports no changes while the merge still covers them).
    if crate::local_merge::merged_into(conn, id)?.is_some()
        && !local_changes.is_some_and(|code| code.has_commits || code.dirty)
    {
        return Ok(Stage::Finished);
    }
    // A pull request moves a stream on from Findings; without one it stays.
    if instance.stage == Stage::Findings {
        return Ok(Stage::Findings);
    }
    // Only Build it or a pull request ends Planning. Changing code doesn't:
    // an agent may be trying something out.
    if instance.stage == Stage::Planning {
        return Ok(Stage::Planning);
    }
    if local_review_running(conn, id)? || has_open_local_comments(conn, id)? {
        return Ok(Stage::LocalReview);
    }
    if let Some(code) = local_changes {
        if code.review == LocalReviewState::Current || (code.has_commits && !code.dirty) {
            return Ok(Stage::CreatePullRequest);
        }
        return Ok(Stage::Implement);
    }
    if matches!(
        instance.stage,
        Stage::LocalReview | Stage::CreatePullRequest
    ) {
        return Ok(instance.stage);
    }
    Ok(Stage::Implement)
}

fn reviewer_stage(
    conn: &Connection,
    id: StreamId,
    instance: StreamWorkflowInstance,
    head: Option<&str>,
    pr: Option<&PullRequestSnapshot>,
    checked_out: bool,
    local_changes: Option<LocalChangesFact>,
) -> Result<Stage, CoreError> {
    if instance.stage == Stage::Finished {
        return Ok(Stage::Finished);
    }
    let Some(pr) = pr else {
        return Ok(Stage::Checkout);
    };
    if pr.state != PullRequestState::Open {
        return Ok(Stage::Finished);
    }
    let has_local_edits = local_changes.is_some_and(|code| code.dirty || code.unpushed);
    if checked_out && has_local_edits {
        return Ok(Stage::EditBranch);
    }
    if waiting_for_author(pr) {
        return Ok(Stage::WaitingForAuthor);
    }
    let reviewed_this_head_on_github = !pr.review_requested_from_viewer
        && pr.viewer_reviewed_commit.as_deref() == Some(&pr.head_sha);
    if reviewed_this_head_on_github && pr.viewer_review == Some(ReviewState::Approved) {
        return Ok(Stage::Finished);
    }
    if reviewed_this_head_on_github {
        return Ok(Stage::Share);
    }
    if checked_out {
        let reviewed_here = code_reviews::list(conn, id)?
            .into_iter()
            .rev()
            .find(|review| {
                review.kind == ReviewKind::Review && review.comments_cleared_at.is_none()
            })
            .is_some_and(|review| {
                review.head.as_deref() == Some(&pr.head_sha)
                    && review.status == ReviewStatus::Completed
            });
        if reviewed_here || head == Some(&pr.head_sha) {
            return Ok(Stage::Share);
        }
    }
    if checked_out || pr.changed_since_your_review() {
        Ok(Stage::Review)
    } else {
        Ok(Stage::Checkout)
    }
}

struct TrackingInputs {
    decision: Option<Stage>,
    pull: Option<PullRequest>,
    checked_out: bool,
    on_pr_branch: bool,
    instance: StreamWorkflowInstance,
    head: Option<String>,
    active_pr_fix: bool,
    /// The main branch a person merged the stream into locally.
    merged_locally: Option<String>,
}

fn load_tracking_inputs(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<TrackingInputs, CoreError> {
    let stream = db::require_stream(conn, stream_id)?;
    let stored_row = stored(conn, stream_id)?;
    let decision = stored_row.as_ref().map(|(instance, _)| instance.stage);
    let pull = crate::pulls::store::for_stream(conn, stream_id)?;
    let environment = db::environment_for_stream(conn, stream_id)?;
    let repository = stream
        .repository_id
        .map(|id| db::load_repository(conn, id))
        .transpose()?
        .flatten();
    let checked_out = environment.as_ref().is_some_and(|env| {
        crate::environments::quick_health(env, repository.as_ref())
            == crate::environments::EnvironmentHealth::Ready
    });
    let on_pr_branch = environment
        .as_ref()
        .zip(pull.as_ref())
        .is_some_and(|(env, pr)| env.branch == pr.snapshot.head_branch);
    let pr_ref = pull.as_ref().map(|pr| &pr.snapshot);
    let (instance, head) = effective_instance(stored_row, pr_ref, checked_out);
    let active_pr_fix = instance.template == Template::Deliver
        && pr_ref.is_some_and(|pr| pr.state == PullRequestState::Open)
        && has_active_pr_fix_session_in_db(conn, stream_id)?;
    Ok(TrackingInputs {
        merged_locally: crate::local_merge::merged_into(conn, stream_id)?,
        decision,
        pull,
        checked_out,
        on_pr_branch,
        instance,
        head,
        active_pr_fix,
    })
}

impl Core {
    /// Projects the stream's Workflow stage and PR state directly from DB state
    /// (plus a local-change probe only when uncommitted/unpushed edits can
    /// affect the stage), without loading full `StreamDetail` history.
    pub(crate) fn workflow_tracking(&self, stream_id: StreamId) -> Result<Tracking, CoreError> {
        let mut inputs = load_tracking_inputs(&*self.lock()?, stream_id)?;
        inputs.merged_locally =
            self.local_merge_still_current(stream_id, inputs.merged_locally.take())?;
        let pr = inputs.pull.as_ref().map(|pr| &pr.snapshot);
        let pull_state = pr.map(|pr| pr.state);
        let stage = match inputs.instance.template {
            Template::Deliver => self.deliver_tracking_stage(stream_id, &inputs, pr)?,
            Template::Review => self.reviewer_tracking_stage(stream_id, &inputs, pr)?,
        };
        Ok(Tracking {
            stage: Some(stage.broad()),
            detailed: Some(stage),
            decision: inputs.decision,
            pull: pull_state,
            merged_locally: inputs.merged_locally.is_some(),
            reworked: false,
        })
    }

    fn deliver_tracking_stage(
        &self,
        stream_id: StreamId,
        inputs: &TrackingInputs,
        pr: Option<&PullRequestSnapshot>,
    ) -> Result<Stage, CoreError> {
        if let Some(pr) = pr {
            return Ok(if pr.state == PullRequestState::Merged {
                Stage::Merge
            } else if pr.state == PullRequestState::Open {
                if inputs.active_pr_fix {
                    Stage::Revise
                } else if inputs.checked_out && inputs.on_pr_branch {
                    let local_changes = self
                        .local_change_probe(stream_id, false)
                        .ok()
                        .and_then(|probe| probe.facts);
                    if local_changes.is_some_and(|code| code.dirty || code.unpushed) {
                        Stage::Revise
                    } else {
                        // `Stage::Merge` and `Stage::PullRequest` share
                        // `WorkflowStage::PullRequest` and neither is `Revise`.
                        Stage::PullRequest
                    }
                } else {
                    Stage::PullRequest
                }
            } else {
                Stage::PullRequest
            });
        }
        if inputs.merged_locally.is_some() {
            return Ok(Stage::Finished);
        }
        if matches!(inputs.instance.stage, Stage::Findings | Stage::Planning) {
            return Ok(inputs.instance.stage);
        }
        let in_local_review = {
            let conn = self.lock()?;
            local_review_running(&conn, stream_id)? || has_open_local_comments(&conn, stream_id)?
        };
        if in_local_review {
            return Ok(Stage::LocalReview);
        }
        let local_changes = if inputs.checked_out {
            self.local_change_probe(stream_id, false)
                .ok()
                .and_then(|probe| probe.facts)
        } else {
            None
        };
        if let Some(code) = local_changes {
            Ok(
                if code.review == LocalReviewState::Current || (code.has_commits && !code.dirty) {
                    Stage::CreatePullRequest
                } else {
                    Stage::Implement
                },
            )
        } else if matches!(
            inputs.instance.stage,
            Stage::LocalReview | Stage::CreatePullRequest
        ) {
            Ok(inputs.instance.stage)
        } else {
            Ok(Stage::Implement)
        }
    }

    fn reviewer_tracking_stage(
        &self,
        stream_id: StreamId,
        inputs: &TrackingInputs,
        pr: Option<&PullRequestSnapshot>,
    ) -> Result<Stage, CoreError> {
        if inputs.instance.stage == Stage::Finished {
            return Ok(Stage::Finished);
        }
        if pr.is_none() {
            return Ok(Stage::Checkout);
        }
        if pr.is_some_and(|pr| pr.state != PullRequestState::Open) {
            return Ok(Stage::Finished);
        }
        let local_changes = if inputs.checked_out && inputs.on_pr_branch {
            self.local_change_probe(stream_id, false)
                .ok()
                .and_then(|probe| probe.facts)
        } else {
            None
        };
        let conn = self.lock()?;
        reviewer_stage(
            &conn,
            stream_id,
            inputs.instance,
            inputs.head.as_deref(),
            pr,
            inputs.checked_out,
            local_changes,
        )
    }

    /// Ends Planning once an agent has started building.
    pub(crate) fn end_planning(&self, id: ActionId, stream_id: StreamId) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        if is_planning(&tx, stream_id)? {
            let stream = db::require_stream(&tx, stream_id)?;
            self.record_workflow_decision(&tx, id, &stream, Stage::Implement)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// An agent says it's building: ends Planning and moves an attached run
    /// from Planning to Build. Outside Planning it changes nothing.
    pub(crate) fn start_building(
        &self,
        id: ActionId,
        session_id: crate::ids::SessionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            refuse_building_an_issue(&db::require_stream(tx, stream_id)?, Stage::Implement)?;
            let started = crate::workflows::attached::start_building(
                tx,
                stream_id,
                session_id,
                Some(id),
                now,
            )?;
            Ok(ActionOutcome::BuildingStarted {
                stream: db::require_stream(tx, stream_id)?,
                started,
            })
        })
    }

    /// Saves a choice a person made in their attached workflow, where the
    /// Workflow tab keeps its own.
    pub(crate) fn record_workflow_decision(
        &self,
        tx: &Connection,
        id: ActionId,
        stream: &Stream,
        stage: Stage,
    ) -> Result<(), CoreError> {
        write_workflow_decision(tx, Some(id), stream, stage, self.now())
    }

    pub(crate) fn set_stream_workflow(
        &self,
        id: ActionId,
        stream_id: StreamId,
        template: Template,
        stage: Stage,
        expected_stage: Option<Stage>,
        expected_head: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let has_code_changes = stage == Stage::Planning
            && self
                .local_change_facts_raw(stream_id)
                .ok()
                .and_then(|(facts, _)| facts)
                .is_some_and(|code| code.has_commits || code.dirty);
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            refuse_building_an_issue(&stream, stage)?;
            let previous = stored(tx, stream_id)?;
            let pull = crate::pulls::store::for_stream(tx, stream_id)?;
            let pr = pull.as_ref().map(|pull| &pull.snapshot);
            let repository = stream
                .repository_id
                .map(|repo_id| db::load_repository(tx, repo_id))
                .transpose()?
                .flatten();
            let environment = db::environment_for_stream(tx, stream_id)?;
            let checked_out = environment.as_ref().is_some_and(|env| {
                crate::environments::quick_health(env, repository.as_ref())
                    == crate::environments::EnvironmentHealth::Ready
            });
            let (current, _) = effective_instance(previous.clone(), pr, checked_out);
            if Some(current.stage) != expected_stage || current.template != template {
                return Err(CoreError::invalid(
                    "The stream workflow has changed. Try again.",
                ));
            }
            let switching_to_planning = current.template == Template::Deliver
                && current.stage == Stage::Implement && stage == Stage::Planning
                && pr.is_none()
                && !has_code_changes;
            let allowed = decision_stages(current, pr, checked_out);
            if !switching_to_planning && !allowed.contains(&stage) {
                return Err(CoreError::invalid(
                    "This stage is unavailable for the stream's current work.",
                ));
            }
            let head = pr
                .filter(|_| stage == Stage::Share)
                .map(|pr| pr.head_sha.as_str());
            if previous
                .as_ref()
                .is_some_and(|(instance, before)| instance.stage == stage && before.as_deref() == head)
            {
                return Err(CoreError::invalid("This stage is already confirmed."));
            }
            if head != expected_head {
                return Err(CoreError::invalid(
                    "The pull request revision has changed. Review the current revision.",
                ));
            }
            if stage == Stage::Share {
                let environment = environment.as_ref().ok_or_else(|| {
                    CoreError::invalid("Check out the pull request before confirming local testing.")
                })?;
                let pr = pr.ok_or_else(|| {
                    CoreError::invalid("Link a pull request before confirming local testing.")
                })?;
                self.validate_pr_review_checkout(std::path::Path::new(&environment.path), pr)?;
            }
            let _rows = tx.execute(
                "INSERT INTO stream_workflows (stream_id, template, stage, head) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(stream_id) DO UPDATE SET template = excluded.template,
                    stage = excluded.stage, head = excluded.head",
                params![stream_id, template, stage, head],
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::StreamWorkflowChanged {
                        template,
                        stage,
                        attached: previous.is_none(),
                    },
                ),
            )?;
            Ok(ActionOutcome::StreamWorkflowSet { stream })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::ids::SessionId;
    use crate::tools::env::ToolPaths;

    fn seed_stream_with_heavy_history(conn: &Connection, stream_id: StreamId, now: Timestamp) {
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES (?1, 'Feature', 'Build it', 'user', 'active', 100, 100)",
                params![stream_id],
            )
            .unwrap();
        let env_id = crate::ids::EnvironmentId::generate();
        let _rows = conn
            .execute(
                "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                 VALUES (?1, ?2, 'standalone', '/nonexistent/env', '', '', '', 'active', 100)",
                params![env_id, stream_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                            snapshot_json, fetched_at, created_at)
                 VALUES ('00000000-0000-7000-c000-000000000001', ?1, 'acme', 'widgets', 42, 'open',
                         '{\"number\":42,\"state\":\"open\",\"headBranch\":\"feat\",\"baseBranch\":\"main\",\"headSha\":\"abc\",
                           \"title\":\"PR\",\"url\":\"\",\"isDraft\":false,\"viewerIsAuthor\":true,
                           \"reviewRequestedFromViewer\":false,\"approvedBy\":[],\"changesRequestedBy\":[],
                           \"reviewRequestedFrom\":[],\"checks\":{\"state\":\"passing\",\"passed\":1,\"failed\":0,
                           \"pending\":0,\"failing\":[]},\"mergeable\":\"mergeable\",\"mergeState\":\"CLEAN\",
                           \"autoMerge\":false,\"additions\":1,\"deletions\":0,\"changedFiles\":1,\"updatedAt\":\"\"}',
                         100, 100)",
                params![stream_id],
            )
            .unwrap();
        conn.execute_batch(&format!(
            r#"
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
            INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
            SELECT printf('00000000-0000-7000-9000-%012d', i), '{stream_id}', 'pull_request_changed',
                   '{{"type":"pull_request_changed","pullRequestId":"00000000-0000-7000-c000-000000000001","number":42,"changes":[]}}',
                   i, i
            FROM n;
            "#
        ))
        .unwrap();
        for s in 0..10_u32 {
            let session_id = SessionId::generate();
            let _rows = conn
                .execute(
                    "INSERT INTO sessions (id, stream_id, environment_id, title, brief, provider, provider_thread_id, state, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'Session', '', 'codex', ?4, 'idle', ?5, ?5)",
                    params![session_id, stream_id, env_id, format!("t-{s}"), i64::from(s) + 1],
                )
                .unwrap();
            for i in 0..40_u32 {
                let _rows = conn
                    .execute(
                        "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                         VALUES (?1, ?2, 'turn-1', ?3, '{\"type\":\"agent_message\",\"text\":\"hello\",\"finalAnswer\":true}', ?4)",
                        params![session_id, format!("item-{i}"), i, now],
                    )
                    .unwrap();
            }
        }
    }

    #[test]
    fn workflow_tracking_avoids_stream_detail_and_matches_stage() {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let now = core.now();
        seed_stream_with_heavy_history(&core.lock().unwrap(), stream_id, now);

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
        let tracking = core.workflow_tracking(stream_id).unwrap();
        {
            let mut conn = core.lock().unwrap();
            conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        }

        let detail = core.stream_detail(stream_id).unwrap();
        assert_eq!(
            tracking.stage,
            detail.stream_workflow.current.map(Stage::broad)
        );
        assert_eq!(
            tracking.pull,
            detail.pull_request.map(|pull| pull.snapshot.state)
        );
        let taken = steps.load(Ordering::Relaxed);
        assert!(
            taken < 5,
            "workflow_tracking took {taken}k VM steps instead of skipping stream_detail queries"
        );
    }
}
