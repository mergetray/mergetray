//! A stream's chosen workflow and human checkpoints. Operational progress is
//! projected from the same PR, worktree, and review records as the other tabs.

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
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
}

use StreamWorkflowStage as Stage;
use StreamWorkflowTemplate as Template;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamWorkflowInstance {
    pub template: Template,
    pub stage: Stage,
}

#[derive(Debug, Clone, Serialize, TS)]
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

/// Saves the stage an attached workflow is at, where the Workflow tab keeps
/// its own. Steps that settle without a person's action pass no action.
pub(crate) fn write_workflow_decision(
    tx: &Connection,
    action_id: Option<ActionId>,
    stream: &Stream,
    stage: Stage,
    now: Timestamp,
) -> Result<(), CoreError> {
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

fn has_active_pr_fix_session(sessions: &[SessionSummary]) -> bool {
    sessions.iter().any(|summary| {
        summary.session.state.is_active()
            && summary.session.task.as_ref().is_some_and(|task| {
                matches!(
                    task.kind(),
                    AgentTaskKind::AddressReview
                        | AgentTaskKind::FixFailingChecks
                        | AgentTaskKind::ResolveMergeConflicts
                        | AgentTaskKind::AddressComments
                        | AgentTaskKind::MergeBaseBranch
                        | AgentTaskKind::RebaseBranch
                )
            })
    })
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
            || pending(RuleId::PrReadyToCreate))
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

impl Core {
    /// The same answer the Workflow tab shows.
    pub(crate) fn workflow_tracking(&self, stream_id: StreamId) -> Result<Tracking, CoreError> {
        let detail = self.stream_detail(stream_id)?;
        let decision = stored_decision(&*self.lock()?, stream_id)?;
        Ok(Tracking {
            stage: detail.stream_workflow.current.map(Stage::broad),
            detailed: detail.stream_workflow.current,
            decision,
            pull: detail.pull_request.map(|pull| pull.snapshot.state),
        })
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
