//! Durable workflow cursors, advanced by the automation runner and session observations.
use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::Value;

use super::{
    EndOutcome, NodeBody, Workflow, WorkflowRun, WorkflowRunStatus as Status, WorkflowStep,
    WorkflowStepStatus as StepStatus, WorkflowTarget, WorkflowTriggerSource, store,
};
use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
use crate::workflows::schedule::Calculator;
use crate::workflows::{RUN_DEADLINE_MILLIS, RunTrigger, StopRequest};

use crate::db::{
    self, SESSION_WORKING_STATES, WORKFLOW_EXECUTING_STATUSES, WORKFLOW_UNFINISHED_STATUSES,
    WORKFLOW_WAITING_STATUSES,
};
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, RepositoryId, SessionId, StreamId, WorkflowId, WorkflowRunId};
use crate::prompts::{AgentTask, AgentTaskKind};
use crate::service::Core;
use crate::sessions::{Session, SessionLaunch, SessionProvider, SessionState};
use crate::tasks::{TaskDefinition, TaskSnapshot};
use crate::time::Timestamp;

fn updated(run: WorkflowRun) -> ActionOutcome {
    ActionOutcome::WorkflowRunUpdated { run: Box::new(run) }
}

pub(crate) fn load(conn: &Connection, id: WorkflowRunId) -> Result<WorkflowRun, CoreError> {
    conn.query_row(
        "SELECT run_json FROM workflow_runs WHERE id = ?1",
        [id],
        |row| db::json_column(row, 0),
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Workflow run", &id))
}

pub(crate) fn list(conn: &Connection, id: WorkflowId) -> Result<Vec<WorkflowRun>, CoreError> {
    let mut statement = conn.prepare("SELECT run_json FROM workflow_runs WHERE workflow_id = ?1 AND (
        json_extract(run_json, '$.needsAttention') = 1 OR id IN (
            SELECT id FROM workflow_runs WHERE workflow_id = ?1 ORDER BY queued_at DESC, id DESC LIMIT 100))
        ORDER BY queued_at DESC, id DESC")?;
    Ok(statement
        .query_map([id], |row| db::json_column(row, 0))?
        .collect::<Result<_, _>>()?)
}

fn record(
    conn: &Connection,
    run: &WorkflowRun,
    action_id: Option<ActionId>,
) -> Result<(), CoreError> {
    db::insert_event(
        conn,
        &Event {
            id: crate::ids::EventId::generate(),
            stream_id: run.stream_id,
            repository_id: db::existing_repository_id(conn, run.repository())?,
            action_id,
            payload: EventPayload::WorkflowRunChanged {
                workflow_id: run.workflow_id,
                run_id: run.id,
                status: run.status,
                node_id: run.cursor.clone(),
            },
            occurred_at: run
                .finished_at
                .or_else(|| {
                    run.steps
                        .last()
                        .map(|step| step.finished_at.unwrap_or(step.started_at))
                })
                .unwrap_or(run.queued_at),
        },
    )
}

pub(super) fn save(
    conn: &Connection,
    run: &mut WorkflowRun,
    action_id: Option<ActionId>,
) -> Result<(), CoreError> {
    let previous = load(conn, run.id)?;
    if previous.finished_at.is_none() {
        finish_result(conn, run, action_id)?;
    }
    let session = run
        .steps
        .last()
        .filter(|step| step.status == StepStatus::Running)
        .and_then(|step| step.session_id);
    let _rows = conn.execute(
        "UPDATE workflow_runs SET status = ?2, session_id = ?3, run_json = ?4, stream_id = ?5 WHERE id = ?1",
        params![run.id, run.status, session, serde_json::to_string(run)?, run.stream_id],
    )?;
    if previous.status != run.status
        || previous.cursor != run.cursor
        || previous.finished_at != run.finished_at
    {
        record(conn, run, action_id)?;
        if previous.finished_at.is_none() && run.finished_at.is_some() {
            complete_bounded(conn, run, action_id)?;
            pause_after_failures(conn, run, action_id)?;
        }
    }
    Ok(())
}

fn complete_bounded(
    conn: &Connection,
    run: &WorkflowRun,
    action_id: Option<ActionId>,
) -> Result<(), CoreError> {
    if run.status != Status::Succeeded {
        return Ok(());
    }
    let mut workflow = store::require(conn, run.workflow_id)?;
    if workflow.definition.overall_duration_minutes.is_none()
        || workflow.started_at.is_none()
        || run.bound_started_at != workflow.started_at
        || workflow.state != super::WorkflowState::Enabled
    {
        return Ok(());
    }
    let unfinished: bool = conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id = ?1 AND status IN {WORKFLOW_UNFINISHED_STATUSES})"), [run.workflow_id], |row| row.get(0))?;
    if unfinished {
        return Ok(());
    }
    workflow.state = super::WorkflowState::Archived;
    workflow.state_reason = Some("Completed within the workflow's overall duration.".to_owned());
    workflow.updated_at = run.finished_at.unwrap_or(run.queued_at);
    store::update(conn, &workflow)?;
    let _rows = conn.execute(
        "UPDATE workflows SET next_due_at = NULL WHERE id = ?1",
        [run.workflow_id],
    )?;
    db::insert_event(
        conn,
        &Event {
            id: crate::ids::EventId::generate(),
            stream_id: run.stream_id,
            repository_id: workflow.definition.single_repository(),
            action_id,
            payload: EventPayload::WorkflowStateChanged {
                workflow_id: run.workflow_id,
                name: workflow.definition.name,
                state: workflow.state,
            },
            occurred_at: workflow.updated_at,
        },
    )?;
    Ok(())
}

fn finish_result(
    conn: &Connection,
    run: &mut WorkflowRun,
    action_id: Option<ActionId>,
) -> Result<(), CoreError> {
    let Some(finished_at) = run.finished_at else {
        return Ok(());
    };
    run.needs_attention = matches!(
        run.status,
        Status::Attention | Status::Failed | Status::Interrupted
    ) || (run.status == Status::Succeeded && run.definition.requires_review);
    run.result = result(conn, run)?;
    if run.needs_attention
        && let Some(stream) = run.stream_id
    {
        crate::snooze::wake_for_result(conn, stream, finished_at, action_id)?;
    }
    Ok(())
}

fn pause_after_failures(
    conn: &Connection,
    run: &WorkflowRun,
    action_id: Option<ActionId>,
) -> Result<(), CoreError> {
    let mut workflow = store::require(conn, run.workflow_id)?;
    if workflow.state != super::WorkflowState::Enabled
        || workflow.definition.person_started()
        || run.definition.person_started()
        || workflow.definition.failure_policy != super::WorkflowFailurePolicy::PauseAfterFailures
    {
        return Ok(());
    }
    let mut statement = conn.prepare("SELECT status FROM workflow_runs WHERE workflow_id = ?1 AND queued_at >= (SELECT coalesce(enabled_at, created_at) FROM workflows WHERE id = ?1) AND status IN ('succeeded', 'attention', 'failed', 'interrupted') ORDER BY json_extract(run_json, '$.finishedAt') DESC, id DESC LIMIT ?2")?;
    let recent = statement
        .query_map(
            params![
                run.workflow_id,
                i64::try_from(crate::workflows::FAILURES_BEFORE_PAUSE).unwrap_or(i64::MAX)
            ],
            |row| row.get::<_, Status>(0),
        )?
        .collect::<Result<Vec<_>, _>>()?;
    if recent.len() == crate::workflows::FAILURES_BEFORE_PAUSE
        && recent.iter().all(|status| *status != Status::Succeeded)
    {
        workflow.state = super::WorkflowState::Paused;
        workflow.state_reason = Some(format!(
            "Paused after {} runs in a row didn't finish. Check the latest run, then resume.",
            crate::workflows::FAILURES_BEFORE_PAUSE
        ));
        workflow.updated_at = run.finished_at.unwrap_or(run.queued_at);
        store::update(conn, &workflow)?;
        let _rows = conn.execute(
            "UPDATE workflows SET next_due_at = NULL WHERE id = ?1",
            [run.workflow_id],
        )?;
        db::insert_event(
            conn,
            &Event {
                id: crate::ids::EventId::generate(),
                stream_id: None,
                repository_id: workflow.definition.single_repository(),
                action_id,
                payload: EventPayload::WorkflowStateChanged {
                    workflow_id: run.workflow_id,
                    name: workflow.definition.name,
                    state: workflow.state,
                },
                occurred_at: workflow.updated_at,
            },
        )?;
    }
    Ok(())
}

pub(crate) fn source(workflow: &Workflow) -> Option<&WorkflowTriggerSource> {
    workflow
        .definition
        .nodes
        .iter()
        .find_map(|node| match &node.body {
            NodeBody::Trigger { source, .. } => Some(source),
            NodeBody::AgentTask { .. }
            | NodeBody::DirectAction { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::Check { .. }
            | NodeBody::YourTurn { .. }
            | NodeBody::End { .. } => None,
        })
}

/// Enabling or changing the trigger starts a fresh schedule and event cursor.
pub(crate) fn reset(
    conn: &Connection,
    workflow: &Workflow,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "DELETE FROM workflow_conditions WHERE workflow_id = ?1",
        [workflow.definition.id],
    )?;
    let next = if let Some(WorkflowTriggerSource::Schedule {
        schedule,
        time_zone,
    }) = source(workflow)
    {
        let next = Calculator::new(schedule, time_zone, now)?.next_after(now);
        if next.is_none() {
            return Err(CoreError::invalid(
                "That one-off schedule's time has passed.",
            ));
        }
        next
    } else {
        None
    };
    let _rows = conn.execute("UPDATE workflows SET anchor_at = ?2, next_due_at = ?3, event_cursor = (SELECT coalesce(max(recorded_sequence), 0) FROM events) WHERE id = ?1",
        params![workflow.definition.id, now, next])?;
    Ok(())
}

const MATCHING_TRIGGER: &str = "EXISTS (
    SELECT 1 FROM json_each(w.definition_json, '$.nodes') t
    WHERE json_extract(t.value, '$.body.kind') = 'trigger' AND (
      (json_extract(t.value, '$.body.source.kind') = 'webhook'
       AND e.kind = 'external_event_received'
       AND json_extract(e.payload_json, '$.matched') = 1
       AND json_extract(e.payload_json, '$.triggerId') = json_extract(t.value, '$.body.source.triggerId'))
      OR (json_extract(t.value, '$.body.source.kind') IN ('pull_request_merged', 'merge_queue_rejected')
       AND e.kind = 'pull_request_changed'
       AND (e.repository_id = json_extract(w.definition_json, '$.repositoryId')
         OR e.repository_id IN (SELECT value FROM json_each(w.definition_json, '$.repositoryIds')))
       AND (json_extract(w.definition_json, '$.target.kind') IN ('new_stream', 'trigger_stream')
         OR e.stream_id = json_extract(w.definition_json, '$.target.streamId'))
       AND EXISTS (SELECT 1 FROM json_each(e.payload_json, '$.changes') WHERE json_extract(value, '$.type') = CASE json_extract(t.value, '$.body.source.kind')
         WHEN 'pull_request_merged' THEN 'merged' ELSE 'merge_queue_rejected' END))))";

/// Unmatched recorded facts advance the observer cursor without an admission action.
pub(crate) fn observe_events(conn: &Connection) -> Result<(), CoreError> {
    let _rows = conn.execute(&format!("UPDATE workflows AS w SET event_cursor = coalesce((SELECT min(e.recorded_sequence) - 1 FROM events e WHERE e.recorded_sequence > w.event_cursor AND {MATCHING_TRIGGER}), (SELECT coalesce(max(recorded_sequence), 0) FROM events)) WHERE w.state = 'enabled' AND w.event_cursor < (SELECT coalesce(max(recorded_sequence), 0) FROM events)"), [])?;
    Ok(())
}

pub(crate) fn due(conn: &Connection, now: Timestamp) -> Result<Vec<WorkflowId>, CoreError> {
    let mut statement = conn.prepare(&format!("SELECT w.created_at, w.id FROM workflows w WHERE w.state = 'enabled' AND (w.next_due_at <= ?1 OR EXISTS (SELECT 1 FROM events e WHERE e.recorded_sequence > w.event_cursor AND {MATCHING_TRIGGER})) ORDER BY w.created_at, w.id"))?;
    let mut entries: Vec<(Timestamp, WorkflowId)> = statement
        .query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    entries.extend(super::conditions::observe_due(conn, now)?);
    entries.sort();
    entries.dedup_by_key(|(_, id)| *id);
    Ok(entries.into_iter().map(|(_, id)| id).collect())
}

fn pending_events(conn: &Connection, id: WorkflowId) -> Result<Vec<(Event, i64)>, CoreError> {
    let columns = db::EVENT_COLUMNS
        .split(", ")
        .map(|column| format!("e.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut statement = conn.prepare(&format!("SELECT {columns}, e.recorded_sequence FROM workflows w JOIN events e ON e.recorded_sequence > w.event_cursor WHERE w.id = ?1 AND {MATCHING_TRIGGER} ORDER BY e.recorded_sequence LIMIT 128"))?;
    Ok(statement
        .query_map([id], |row| {
            Ok((db::event_from_row(row)?, row.get("recorded_sequence")?))
        })?
        .collect::<Result<_, _>>()?)
}

/// Share the automation runner's slot budget. A bound busy stream stays queued.
/// While the automatic limit is reached, only a run a person started can start.
pub(crate) fn next_startable(
    conn: &Connection,
) -> Result<Option<(WorkflowRunId, Timestamp)>, CoreError> {
    let limited = super::limit::reached(conn)?.is_some();
    Ok(conn.query_row(&format!("SELECT q.id, q.queued_at FROM workflow_runs q JOIN workflows w ON w.id = q.workflow_id WHERE q.status = 'queued' AND w.state != 'paused'
        AND NOT EXISTS (SELECT 1 FROM workflow_runs busy WHERE busy.status IN {WORKFLOW_EXECUTING_STATUSES} AND
            (busy.stream_id = q.stream_id OR (busy.workflow_id = q.workflow_id AND NOT EXISTS
                (SELECT 1 FROM json_each(q.run_json, '$.definition.nodes') node WHERE json_extract(node.value, '$.body.source.kind') = 'person_started'))))
        AND NOT EXISTS (SELECT 1 FROM stream_runs r WHERE r.active = 1 AND r.stream_id = q.stream_id AND json_extract(r.run_json, '$.state') = 'running')
        AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.stream_id = q.stream_id AND s.ended_at IS NULL AND s.state IN {SESSION_WORKING_STATES})
        AND (NOT ?1 OR json_extract(q.run_json, '$.trigger') NOT IN ('scheduled', 'event'))
        ORDER BY q.queued_at, q.id LIMIT 1"), [limited], |row| Ok((row.get(0)?, row.get(1)?))).optional()?)
}

pub(crate) fn count(conn: &Connection, active: bool) -> Result<usize, CoreError> {
    let sql = if active {
        &format!("SELECT count(*) FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES}")
    } else {
        "SELECT count(*) FROM workflow_runs WHERE status = 'queued'"
    };
    let count: i64 = conn.query_row(sql, [], |row| row.get(0))?;
    Ok(usize::try_from(count).unwrap_or(usize::MAX))
}

fn event_variables(
    conn: &Connection,
    event: Option<&Event>,
) -> Result<BTreeMap<String, Value>, CoreError> {
    Ok(match event.map(|event| &event.payload) {
        Some(EventPayload::ExternalEventReceived { bindings, .. }) => bindings
            .iter()
            .map(|(name, value)| (name.clone(), Value::String(value.clone())))
            .collect(),
        Some(
            EventPayload::PullRequestChanged {
                pull_request_id,
                number,
                ..
            }
            | EventPayload::PullRequestAttached {
                pull_request_id,
                number,
                ..
            },
        ) => {
            let mut variables =
                BTreeMap::from([("pull_request_number".to_owned(), Value::from(*number))]);
            let pull = crate::pulls::store::load(conn, *pull_request_id)?
                .ok_or_else(|| CoreError::not_found("Pull request", pull_request_id))?;
            let _previous = variables.insert(
                "pull_request_url".to_owned(),
                Value::String(pull.snapshot.url),
            );
            let _previous =
                variables.insert("head_sha".to_owned(), Value::String(pull.snapshot.head_sha));
            if let Some(EventPayload::PullRequestChanged { changes, .. }) =
                event.map(|event| &event.payload)
                && let Some(reason) = changes.iter().find_map(|change| match change {
                    crate::pulls::PullRequestChange::MergeQueueRejected { reason } => Some(reason),
                    crate::pulls::PullRequestChange::Merged
                    | crate::pulls::PullRequestChange::Closed
                    | crate::pulls::PullRequestChange::Reopened
                    | crate::pulls::PullRequestChange::ReadyForReview
                    | crate::pulls::PullRequestChange::ConvertedToDraft
                    | crate::pulls::PullRequestChange::ReviewRequested { .. }
                    | crate::pulls::PullRequestChange::ViewerReviewRequested
                    | crate::pulls::PullRequestChange::ViewerMentioned
                    | crate::pulls::PullRequestChange::ReviewUpdated
                    | crate::pulls::PullRequestChange::Approved { .. }
                    | crate::pulls::PullRequestChange::ChangesRequested { .. }
                    | crate::pulls::PullRequestChange::ChecksFailed { .. }
                    | crate::pulls::PullRequestChange::ChecksPassed
                    | crate::pulls::PullRequestChange::ChecksSettled
                    | crate::pulls::PullRequestChange::ConflictsAppeared
                    | crate::pulls::PullRequestChange::ConflictsResolved
                    | crate::pulls::PullRequestChange::Pushed
                    | crate::pulls::PullRequestChange::Updated => None,
                })
            {
                let _previous =
                    variables.insert("merge_queue_reason".to_owned(), Value::from(reason.clone()));
            }
            variables
        }
        _ => BTreeMap::new(),
    })
}

fn bound_period(workflow: &Workflow, now: Timestamp) -> Option<Timestamp> {
    let _duration = workflow.definition.overall_duration_minutes?;
    match workflow.state {
        super::WorkflowState::Enabled => Some(workflow.started_at.unwrap_or(now)),
        super::WorkflowState::Paused => workflow.started_at,
        super::WorkflowState::Draft | super::WorkflowState::Archived => None,
    }
}

fn occurrence(run: &WorkflowRun) -> Option<Timestamp> {
    run.condition_key
        .as_ref()
        .map(|_| run.queued_at)
        .or(run.scheduled_for)
        .or_else(|| run.triggering_event.as_ref().map(|event| event.occurred_at))
}

fn stale(run: &WorkflowRun, now: Timestamp) -> bool {
    occurrence(run).is_some_and(|at| {
        now.as_millis().saturating_sub(at.as_millis()) > crate::workflows::CATCH_UP_WINDOW_MILLIS
    })
}

#[derive(Default)]
pub(super) struct Admission<'a> {
    pub(super) repository_id: Option<RepositoryId>,
    pub(super) scheduled_for: Option<Timestamp>,
    pub(super) event: Option<&'a Event>,
    pub(super) condition_key: Option<String>,
    pub(super) stream_id: Option<StreamId>,
}

pub(super) fn admit(
    conn: &Connection,
    workflow: &Workflow,
    admission: Admission<'_>,
    now: Timestamp,
) -> Result<WorkflowRun, CoreError> {
    let Admission {
        repository_id,
        scheduled_for,
        event,
        condition_key,
        stream_id,
    } = admission;
    let trigger = workflow
        .definition
        .nodes
        .iter()
        .find(|node| matches!(node.body, NodeBody::Trigger { .. }))
        .ok_or_else(|| CoreError::invalid("The workflow has no trigger."))?;
    let (variables, failure) = match event_variables(conn, event) {
        Ok(variables) => (variables, None),
        Err(error @ (CoreError::Invalid(_) | CoreError::NotFound { .. })) => {
            (BTreeMap::new(), Some(error.to_string()))
        }
        Err(error) => return Err(error),
    };
    let catalog = crate::tasks::load(conn)?;
    let tasks = catalog
        .definitions
        .into_iter()
        .filter(|task| workflow.definition.uses_task(task.id))
        .collect();
    let mut run = WorkflowRun {
        id: WorkflowRunId::generate(),
        workflow_id: workflow.definition.id,
        revision: workflow.revision,
        definition: workflow.definition.clone(),
        tasks,
        provider: crate::settings::default_agent(conn)?,
        status: if failure.is_some() {
            Status::Failed
        } else {
            Status::Queued
        },
        trigger: if event.is_some() {
            RunTrigger::Event
        } else if scheduled_for.is_some() {
            RunTrigger::Scheduled
        } else {
            RunTrigger::Manual
        },
        repository_id,
        retry_of: None,
        cursor: trigger.id.clone(),
        input_variables: None,
        variables,
        stream_id: match workflow.definition.target {
            WorkflowTarget::NewStream => None,
            WorkflowTarget::TriggerStream => {
                stream_id.or_else(|| event.as_ref().and_then(|event| event.stream_id))
            }
            WorkflowTarget::Stream { stream_id } => Some(stream_id),
        },
        triggering_event: event.cloned(),
        scheduled_for,
        queued_at: now,
        bound_started_at: bound_period(workflow, now),
        finished_at: failure.as_ref().map(|_| now),
        detail: failure,
        steps: Vec::new(),
        stop_requested: None,
        condition_key,
        wait_event_cursor: None,
        result: None,
        needs_attention: false,
        reviewed_at: None,
        forbid_full_access: false,
        started_by_stream_id: None,
        batch_run_ids: Vec::new(),
    };
    if run.definition.target == WorkflowTarget::TriggerStream
        && let Err(error) = super::conditions::event_stream(conn, &run)
    {
        run.status = Status::Failed;
        run.finished_at = Some(now);
        run.detail = Some(error.to_string());
        if let Some(stream_id) = run.stream_id
            && db::load_stream(conn, stream_id)?.is_none()
        {
            run.stream_id = None;
        }
    }
    if run.status == Status::Queued && stale(&run, now) {
        run.status = Status::Skipped;
        run.detail = Some("Skipped: this occurrence is more than 12 hours old.".to_owned());
        run.finished_at = Some(now);
    }
    if scheduled_for.is_some() && conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id = ?1 AND status IN {WORKFLOW_WAITING_STATUSES}
        AND coalesce(json_extract(run_json, '$.repositoryId'), json_extract(run_json, '$.definition.repositoryIds[0]'), json_extract(run_json, '$.definition.repositoryId')) IS ?2)"), params![workflow.definition.id, repository_id], |row| row.get::<_, bool>(0))? {
        run.status = Status::Skipped;
        run.finished_at = Some(now);
        run.detail = Some("Skipped: an earlier run is queued or parked.".to_owned());
    }
    Ok(run)
}

pub(super) fn insert(
    conn: &Connection,
    run: &mut WorkflowRun,
    request_id: Option<&str>,
    action_id: ActionId,
) -> Result<(), CoreError> {
    run.input_variables = Some(run.variables.clone());
    finish_result(conn, run, Some(action_id))?;
    let _rows = conn.execute("INSERT INTO workflow_runs (id, workflow_id, status, queued_at, run_json, stream_id, request_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![run.id, run.workflow_id, run.status, run.queued_at, serde_json::to_string(run)?, run.stream_id, request_id])?;
    let _rows = conn.execute(
        "UPDATE workflows SET started_at = coalesce(started_at, ?2) WHERE id = ?1 AND state = 'enabled' AND json_extract(definition_json, '$.overallDurationMinutes') IS NOT NULL",
        params![run.workflow_id, run.queued_at],
    )?;
    record(conn, run, Some(action_id))?;
    if run.finished_at.is_some() {
        pause_after_failures(conn, run, Some(action_id))?;
    }
    Ok(())
}

fn for_request(
    conn: &Connection,
    workflow_id: WorkflowId,
    request_id: &str,
) -> Result<Option<WorkflowRun>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT run_json FROM workflow_runs WHERE workflow_id = ?1 AND request_id = ?2",
            params![workflow_id, request_id],
            |row| db::json_column(row, 0),
        )
        .optional()?)
}

impl Core {
    pub(crate) fn start_workflow_in_stream(
        &self,
        id: ActionId,
        stream_id: StreamId,
        workflow_id: WorkflowId,
        provider: SessionProvider,
        comment_ids: &[crate::ids::ReviewCommentId],
        agent_stream: Option<StreamId>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let workflow = store::require(tx, workflow_id)?;
            let rule = match source(&workflow) {
                Some(WorkflowTriggerSource::PersonStarted { rule }) => Some(*rule),
                Some(WorkflowTriggerSource::Manual)
                    if workflow.definition.target == WorkflowTarget::TriggerStream =>
                {
                    None
                }
                _ => {
                    return Err(CoreError::invalid(
                        "This workflow cannot be started in a selected stream.",
                    ));
                }
            };
            let stream = db::require_stream(tx, stream_id)?;
            if workflow.state != super::WorkflowState::Enabled
                || !workflow.definition.matches_repository(stream.repository_id)
            {
                return Err(CoreError::invalid(
                    "This workflow is not available in this stream.",
                ));
            }
            super::actions::runnable(tx, &workflow.definition)?;
            if let Some(rule) = rule
                && !crate::queries::workflow_rule_holds(tx, stream_id, rule, self.now())?
            {
                return Err(CoreError::invalid(
                    "This workflow's readiness rule no longer holds.",
                ));
            }
            let mut run = admit(
                tx,
                &workflow,
                Admission {
                    repository_id: stream.repository_id,
                    stream_id: Some(stream_id),
                    ..Admission::default()
                },
                self.now(),
            )?;
            if rule == Some(crate::readiness::RuleId::LocalCommentsOpen) {
                let comments = crate::review_comments::selected(tx, stream_id, comment_ids)?;
                let _previous = run.variables.insert(
                    "local_comment_ids".to_owned(),
                    serde_json::to_value(
                        comments
                            .iter()
                            .map(|comment| comment.id)
                            .collect::<Vec<_>>(),
                    )?,
                );
            } else if !comment_ids.is_empty() {
                return Err(CoreError::invalid(
                    "Comment selection needs a local comments workflow.",
                ));
            }
            run.provider = provider;
            run.forbid_full_access = agent_stream.is_some();
            run.started_by_stream_id = agent_stream;
            insert(tx, &mut run, None, id)?;
            Ok(updated(run))
        })
    }

    pub(crate) fn run_workflow_now(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
        request_id: &str,
        agent_stream: Option<StreamId>,
    ) -> Result<ActionOutcome, CoreError> {
        let request_id = crate::workflows::helpers::check_request_id(request_id)?;
        self.commit(id, |tx| {
            let workflow = store::require(tx, workflow_id)?;
            if let Some(existing) = for_request(tx, workflow_id, request_id)? {
                if existing.trigger != RunTrigger::Manual || existing.retry_of.is_some() {
                    return Err(CoreError::invalid(
                        "This requestId was already used for a different workflow operation.",
                    ));
                }
                return Ok(updated(existing));
            }
            if !matches!(
                workflow.state,
                super::WorkflowState::Enabled | super::WorkflowState::Draft
            ) {
                return Err(CoreError::invalid(
                    "Run now needs an enabled or draft workflow.",
                ));
            }
            if super::control::expired(&workflow, self.now()) {
                return Err(CoreError::invalid(
                    "This workflow reached its overall deadline.",
                ));
            }
            super::actions::runnable(tx, &workflow.definition)?;
            if workflow.definition.target == WorkflowTarget::TriggerStream {
                return Err(CoreError::invalid(
                    "This workflow runs in the stream its trigger came from, so it can't be run by hand.",
                ));
            }
            let now = self.now();
            let mut queued = Vec::with_capacity(workflow.definition.repository_ids.len());
            for &repository_id in &workflow.definition.repository_ids {
                let mut run = admit(
                    tx,
                    &workflow,
                    Admission {
                        repository_id: Some(repository_id),
                        ..Admission::default()
                    },
                    now,
                )?;
                run.forbid_full_access = agent_stream.is_some();
                run.started_by_stream_id = agent_stream;
                queued.push(run);
            }
            if queued.is_empty() {
                return Err(CoreError::invalid("Choose a repository."));
            }
            if queued.len() > 1 {
                let ids: Vec<WorkflowRunId> = queued.iter().map(|run| run.id).collect();
                if let Some(first) = queued.first_mut() {
                    first.batch_run_ids = ids;
                }
            }
            let mut first = None;
            for mut run in queued {
                insert(tx, &mut run, first.is_none().then_some(request_id), id)?;
                let _first = first.get_or_insert(run);
            }
            first
                .map(updated)
                .ok_or_else(|| CoreError::invalid("Choose a repository."))
        })
    }

    pub(crate) fn retry_workflow_run(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        request_id: &str,
        agent_stream: Option<StreamId>,
    ) -> Result<ActionOutcome, CoreError> {
        let request_id = crate::workflows::helpers::check_request_id(request_id)?;
        self.commit(id, |tx| {
            let original = load(tx, run_id)?;
            let workflow = store::require(tx, original.workflow_id)?;
            if let Some(existing) = for_request(tx, original.workflow_id, request_id)? {
                if existing.trigger != RunTrigger::Retry || existing.retry_of != Some(original.id) {
                    return Err(CoreError::invalid(
                        "This requestId was already used for a different workflow run.",
                    ));
                }
                return Ok(updated(existing));
            }
            if workflow.state == super::WorkflowState::Archived
                || super::control::expired(&workflow, self.now())
            {
                return Err(CoreError::invalid("This workflow is archived."));
            }
            if !matches!(
                original.status,
                Status::Failed | Status::Interrupted | Status::Cancelled
            ) {
                return Err(CoreError::invalid(
                    "Only a failed, interrupted, or cancelled run can be retried.",
                ));
            }
            let trigger = original
                .definition
                .nodes
                .iter()
                .find(|node| matches!(node.body, NodeBody::Trigger { .. }))
                .ok_or_else(|| CoreError::invalid("The admitted workflow has no trigger."))?;
            let variables = if let Some(inputs) = &original.input_variables {
                inputs.clone()
            } else {
                if matches!(
                    original
                        .triggering_event
                        .as_ref()
                        .map(|event| &event.payload),
                    Some(
                        EventPayload::PullRequestChanged { .. }
                            | EventPayload::PullRequestAttached { .. }
                    )
                ) {
                    return Err(CoreError::invalid(
                        "This older run has no saved original PR inputs. Start a new run instead.",
                    ));
                }
                event_variables(tx, original.triggering_event.as_ref())?
            };
            let now = self.now();
            let mut run = WorkflowRun {
                id: WorkflowRunId::generate(),
                status: Status::Queued,
                trigger: RunTrigger::Retry,
                retry_of: Some(original.id),
                cursor: trigger.id.clone(),
                variables,
                scheduled_for: None,
                queued_at: now,
                bound_started_at: bound_period(&workflow, now),
                finished_at: None,
                detail: None,
                steps: vec![],
                stop_requested: None,
                result: None,
                needs_attention: false,
                reviewed_at: None,
                wait_event_cursor: None,
                forbid_full_access: agent_stream.is_some(),
                started_by_stream_id: agent_stream.or(original.started_by_stream_id),
                batch_run_ids: Vec::new(),
                ..original
            };
            insert(tx, &mut run, Some(request_id), id)?;
            Ok(updated(run))
        })
    }

    pub(crate) fn admit_workflow_run(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let workflow = store::require(tx, workflow_id)?;
            if workflow.state != super::WorkflowState::Enabled {
                return Ok(ActionOutcome::WorkflowSaved {
                    workflow: Box::new(workflow),
                });
            }
            let now = self.now();
            let (anchor, due): (Option<Timestamp>, Option<Timestamp>) = tx.query_row(
                "SELECT anchor_at, next_due_at FROM workflows WHERE id = ?1",
                [workflow_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if let Some(WorkflowTriggerSource::PrCondition { rule }) = source(&workflow) {
                return super::conditions::admit(tx, &workflow, *rule, now, id);
            }
            let mut admitted = None;
            if let Some(WorkflowTriggerSource::Schedule {
                schedule,
                time_zone,
            }) = source(&workflow)
                && let Some(due) = due.filter(|due| *due <= now)
            {
                let calculator = Calculator::new(
                    schedule,
                    time_zone,
                    anchor
                        .ok_or_else(|| CoreError::invalid("Missing workflow schedule anchor."))?,
                )?;
                let (latest, _missed) = calculator.latest_due(due, now);
                for &repository_id in &workflow.definition.repository_ids {
                    let mut run = admit(
                        tx,
                        &workflow,
                        Admission {
                            scheduled_for: Some(latest),
                            repository_id: Some(repository_id),
                            ..Admission::default()
                        },
                        now,
                    )?;
                    insert(tx, &mut run, None, id)?;
                    admitted = Some(run);
                }
                let _rows = tx.execute(
                    "UPDATE workflows SET next_due_at = ?2 WHERE id = ?1",
                    params![workflow_id, calculator.next_after(latest.max(now))],
                )?;
            }
            for (event, sequence) in pending_events(tx, workflow_id)? {
                let repositories = if matches!(
                    source(&workflow),
                    Some(
                        WorkflowTriggerSource::PullRequestMerged
                            | WorkflowTriggerSource::MergeQueueRejected
                    )
                ) {
                    event.repository_id.as_slice()
                } else {
                    &workflow.definition.repository_ids
                };
                for &repository_id in repositories {
                    let mut run = admit(
                        tx,
                        &workflow,
                        Admission {
                            event: Some(&event),
                            repository_id: Some(repository_id),
                            ..Admission::default()
                        },
                        now,
                    )?;
                    insert(tx, &mut run, None, id)?;
                    admitted = Some(run);
                }
                let _rows = tx.execute(
                    "UPDATE workflows SET event_cursor = ?2 WHERE id = ?1",
                    params![workflow_id, sequence],
                )?;
            }
            Ok(admitted.map_or_else(
                || ActionOutcome::WorkflowSaved {
                    workflow: Box::new(workflow),
                },
                updated,
            ))
        })
    }

    pub(crate) fn stop_workflow_run(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        stop: StopRequest,
    ) -> Result<ActionOutcome, CoreError> {
        self.request_workflow_run_stop(id, run_id, stop)?;
        self.commit(id, |tx| Ok(updated(load(tx, run_id)?)))
    }

    /// Cancels the unfinished workflow runs working in a stream that is
    /// closing, with the session of a step still running. A run whose current
    /// step is the one closing the stream (a direct action, or its agent in
    /// `keep`) is left to record it, and a run waiting for its results to be
    /// reviewed has nothing left running.
    pub(crate) fn stop_runs_for_closed_stream(
        &self,
        id: ActionId,
        stream_id: StreamId,
        keep: &[SessionId],
    ) -> Result<(), CoreError> {
        let runs: Vec<WorkflowRun> = {
            let conn = self.lock()?;
            let mut statement = conn.prepare(
                "SELECT run_json FROM workflow_runs
                 WHERE stream_id = ?1 AND status IN ('queued', 'preparing', 'running', 'waiting')",
            )?;
            statement
                .query_map([stream_id], |row| db::json_column(row, 0))?
                .collect::<Result<_, _>>()?
        };
        // A step agent closing its own stream is its run's work, not in its way.
        let closing_step = |run: &WorkflowRun| {
            run.steps
                .last()
                .and_then(|step| step.session_id)
                .is_some_and(|session| keep.contains(&session))
        };
        for run in runs
            .iter()
            .filter(|run| !closes_its_stream(run) && !closing_step(run))
        {
            if let Err(error) = self.request_workflow_run_stop(id, run.id, StopRequest::Cancel)
                && self.run_still_going(run.id)?
            {
                return Err(error);
            }
        }
        Ok(())
    }

    /// Whether a run that closing failed to stop still has something going:
    /// it hasn't finished and either has no stop recorded or its step session
    /// is still working. One that finished, or whose step session settled,
    /// since it was listed has nothing left to stop.
    fn run_still_going(&self, run_id: WorkflowRunId) -> Result<bool, CoreError> {
        let conn = self.lock()?;
        let run = load(&conn, run_id)?;
        if !matches!(
            run.status,
            Status::Queued | Status::Preparing | Status::Running | Status::Waiting | Status::Review
        ) {
            return Ok(false);
        }
        if run.stop_requested.is_none() {
            return Ok(true);
        }
        let Some(session_id) = run
            .steps
            .last()
            .filter(|step| step.status == StepStatus::Running)
            .and_then(|step| step.session_id)
        else {
            return Ok(false);
        };
        Ok(crate::sessions::store::require_session(&conn, session_id)?
            .state
            .is_active())
    }

    /// Records the stop on an unfinished run and stops its running step's
    /// session. A run that isn't working yet stops at once.
    fn request_workflow_run_stop(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        stop: StopRequest,
    ) -> Result<(), CoreError> {
        let session_id = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut run = load(&tx, run_id)?;
            if !matches!(
                run.status,
                Status::Queued
                    | Status::Preparing
                    | Status::Running
                    | Status::Waiting
                    | Status::Review
            ) {
                return Err(CoreError::invalid("This workflow run already finished."));
            }
            if run.stop_requested.is_none() {
                run.stop_requested = Some(stop);
                run.detail = Some(stop_explanation(stop).to_owned());
            }
            let session = run
                .steps
                .last()
                .filter(|step| step.status == StepStatus::Running)
                .and_then(|step| step.session_id);
            if matches!(
                run.status,
                Status::Queued | Status::Waiting | Status::Review
            ) {
                let _stopped = requested_stop(&mut run, self.now());
            }
            save(&tx, &mut run, Some(id))?;
            if let Some(session_id) = session {
                crate::sessions::results::unsuccessful(
                    &tx,
                    session_id,
                    "The workflow run was stopped.",
                )?;
            }
            tx.commit()?;
            session
        };
        if let Some(session_id) = session_id {
            self.stop_run_session(session_id)?;
        }
        Ok(())
    }

    /// Claim one node before its effects. A crash never replays a claimed effect.
    pub(crate) fn advance_workflow_run(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
    ) -> Result<ActionOutcome, CoreError> {
        if load(&*self.lock()?, run_id)?.status == Status::Waiting {
            return self.commit(id, |tx| {
                let mut run = load(tx, run_id)?;
                if run.status == Status::Waiting
                    && !matches!(
                        store::require(tx, run.workflow_id)?.state,
                        super::WorkflowState::Paused | super::WorkflowState::Archived
                    )
                    && let Some(reason) = super::control::wait_reason(tx, &run, self.now())?
                {
                    finish_step(&mut run, true, Some(reason), self.now());
                    save(tx, &mut run, Some(id))?;
                }
                Ok(updated(run))
            });
        }
        let claimed = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let mut run = load(&tx, run_id)?;
            if run.status != Status::Queued {
                return Err(CoreError::invalid("This workflow run is not queued."));
            }
            if store::require(&tx, run.workflow_id)?.state == super::WorkflowState::Paused {
                return Err(CoreError::invalid(
                    "This workflow is paused; resume it to continue the run.",
                ));
            }
            if run.definition.target == WorkflowTarget::TriggerStream
                && let Some(stream_id) = run.stream_id
                && db::load_stream(&tx, stream_id)?.is_none()
            {
                run.stream_id = None;
            }
            if let Some(reason) = skip_reason(&tx, &run, self.now())? {
                run.status = Status::Skipped;
                run.finished_at = Some(self.now());
                run.detail = Some(reason.to_owned());
            } else if let Some(reason) = iteration_limit_reason(&run) {
                run.status = Status::Attention;
                run.finished_at = Some(self.now());
                run.detail = Some(reason);
            } else {
                if matches!(run.trigger, RunTrigger::Scheduled | RunTrigger::Event)
                    && super::limit::reached(&tx)?.is_some()
                {
                    return Err(CoreError::invalid(
                        "The automatic step limit has been reached.",
                    ));
                }
                if conn_busy(&tx, &run)? {
                    return Err(CoreError::invalid(
                        "Another run or session is still going in this stream.",
                    ));
                }
                run.status = Status::Preparing;
                run.wait_event_cursor = Some(tx.query_row(
                    "SELECT coalesce(max(recorded_sequence), 0) FROM events",
                    [],
                    |row| row.get(0),
                )?);
                run.steps.push(WorkflowStep {
                    node_id: run.cursor.clone(),
                    status: StepStatus::Running,
                    session_id: None,
                    turn_id: None,
                    previous_turn_id: None,
                    started_at: self.now(),
                    finished_at: None,
                    detail: None,
                });
            }
            save(&tx, &mut run, Some(id))?;
            let _rows = tx.execute(
                "UPDATE workflow_runs SET action_id = ?2 WHERE id = ?1",
                params![run_id, id],
            )?;
            tx.commit()?;
            run
        };
        if claimed.finished_at.is_some() {
            return self.commit(id, |_tx| Ok(updated(claimed.clone())));
        }
        match self.execute_workflow_node(id, &claimed) {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                let mut conn = self.lock()?;
                let tx = conn.transaction()?;
                let mut run = load(&tx, run_id)?;
                if matches!(run.status, Status::Preparing | Status::Running) {
                    if !requested_stop(&mut run, self.now()) {
                        finish_step(&mut run, false, Some(error.to_string()), self.now());
                    }
                    save(&tx, &mut run, Some(id))?;
                }
                tx.commit()?;
                Err(error)
            }
        }
    }

    fn execute_workflow_node(
        &self,
        id: ActionId,
        run: &WorkflowRun,
    ) -> Result<ActionOutcome, CoreError> {
        let mut current = load(&*self.lock()?, run.id)?;
        expire_if_due(&*self.lock()?, &mut current, self.now())?;
        if requested_stop(&mut current, self.now()) {
            return self.commit(id, |tx| {
                save(tx, &mut current, Some(id))?;
                Ok(updated(current.clone()))
            });
        }
        if run.definition.target == WorkflowTarget::TriggerStream {
            let _stream = super::conditions::event_stream(&*self.lock()?, run)?;
        }
        // Create and bind the run's one stream before doing any node's work.
        let stream_id = match run.stream_id {
            Some(id) => id,
            None => self.create_workflow_stream(id, run)?,
        };
        let node = run
            .definition
            .nodes
            .iter()
            .find(|node| node.id == run.cursor)
            .ok_or_else(|| CoreError::invalid("The workflow cursor points to a missing step."))?;
        match &node.body {
            NodeBody::AgentTask { .. } => self.launch_workflow_task(id, run, node, stream_id),
            NodeBody::DirectAction { action } => {
                let action = direct_action(&*self.lock()?, run, stream_id, *action)?;
                let _outcome = self.dispatch(Actor::Automation, action)?;
                self.complete_workflow_node(id, run.id, None)
            }
            NodeBody::Trigger { .. } => self.complete_workflow_node(id, run.id, None),
            NodeBody::End {
                outcome,
                resolve_stream,
                handoff,
            } => {
                if let Some(handoff) = handoff {
                    self.handoff_workflow(id, stream_id, handoff, run.forbid_full_access)?;
                }
                if *resolve_stream {
                    let _outcome = self.dispatch(
                        Actor::Automation,
                        Action::SetAttention {
                            stream_id,
                            change: AttentionChange::Done,
                        },
                    )?;
                }
                self.complete_workflow_node(id, run.id, Some(*outcome))
            }
            NodeBody::Branch { conditions } => self.commit(id, |tx| {
                let mut run = load(tx, run.id)?;
                let matched = conditions
                    .iter()
                    .find(|condition| super::control::matches(condition, &run.variables));
                let (port, reason) = matched.map_or_else(
                    || {
                        (
                            "otherwise",
                            "No conditions matched; followed otherwise.".to_owned(),
                        )
                    },
                    |condition| {
                        (
                            condition.id.as_str(),
                            format!(
                                "First match '{}' ({}): {} {} {}.",
                                condition.label,
                                condition.id,
                                condition.variable,
                                condition.operator,
                                condition.value
                            ),
                        )
                    },
                );
                follow_port(&mut run, port, Some(reason), self.now());
                save(tx, &mut run, Some(id))?;
                Ok(updated(run))
            }),
            NodeBody::Planning | NodeBody::Check { .. } | NodeBody::YourTurn { .. } => Err(
                CoreError::invalid("Only workflows attached to a stream have this step."),
            ),
            NodeBody::Wait { .. } | NodeBody::HumanReview { .. } => {
                self.park_workflow_run(id, run.id, &node.body)
            }
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The launch setup keeps task and session fields together."
    )]
    fn launch_workflow_task(
        &self,
        id: ActionId,
        run: &WorkflowRun,
        node: &super::WorkflowNode,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let NodeBody::AgentTask {
            provider,
            purpose,
            model,
            effort,
            approval_level,
            continue_session,
            session_from,
            ..
        } = &node.body
        else {
            return Err(CoreError::invalid("This step is not an agent task."));
        };
        let reuse = match (
            continue_session,
            purpose.and_then(AgentTaskKind::session_action),
        ) {
            (Some(value), _) => *value,
            (None, Some(action)) if run.definition.person_started() => {
                self.task_session_reuse(stream_id, action)?
            }
            _ => false,
        };
        let snapshot = self.resolve_workflow_task(run, node, stream_id)?;
        let policy = snapshot.definition.execution_policy.clone();
        let mut prompt = snapshot.prompt.clone();
        let mut agent_task = if *purpose == Some(AgentTaskKind::AddressComments) {
            let comment_ids = crate::review_comments::address_context(
                &*self.lock()?,
                stream_id,
                run.variables.get("local_comment_ids"),
                &mut prompt,
            )?;
            AgentTask::AddressComments {
                snapshot,
                comment_ids,
            }
        } else {
            self.workflow_agent_task(
                id,
                stream_id,
                snapshot,
                *purpose,
                continue_session == &Some(true),
            )?
        };
        if let AgentTask::LocalReview {
            previous_review_id, ..
        } = &mut agent_task
        {
            *previous_review_id =
                crate::code_reviews::review_context(&*self.lock()?, stream_id, &mut prompt)?;
        }
        let reviews = self.agent_review_context(stream_id, &agent_task, &mut prompt)?;
        match &mut agent_task {
            AgentTask::Definition {
                snapshot: Some(snapshot),
                ..
            }
            | AgentTask::AddressComments { snapshot, .. }
            | AgentTask::LocalReview { snapshot, .. }
            | AgentTask::PreparePullRequest { snapshot }
            | AgentTask::AutomationTask { snapshot, .. } => {
                snapshot.prompt.clone_from(&prompt);
            }
            AgentTask::Definition { .. }
            | AgentTask::MergeBaseBranch { .. }
            | AgentTask::RebaseBranch { .. }
            | AgentTask::ResolveMergeConflicts { .. }
            | AgentTask::AddressReview { .. }
            | AgentTask::FixFailingChecks { .. }
            | AgentTask::ReviewPullRequest { .. } => {}
        }
        let workflow_memory = run.definition.memory_enabled && policy.is_ordinary();
        let resolved_provider = provider.unwrap_or(run.provider);
        let (default_approval, allow_automatic_full_access) = {
            let conn = self.lock()?;
            (
                crate::settings::default_approval_level(&conn, resolved_provider)?,
                crate::settings::allow_automatic_full_access(&conn)?,
            )
        };
        let resolved_approval = crate::sessions::ApprovalLevel::resolve_for_step(
            *approval_level,
            default_approval,
            resolved_provider,
            &policy,
            allow_automatic_full_access,
        );
        if run.forbid_full_access
            && resolved_approval.is_some_and(crate::sessions::ApprovalLevel::is_full_access)
        {
            return Err(CoreError::invalid(
                "Only a person can run a workflow with Full access.",
            ));
        }
        let launch = SessionLaunch {
            approval_level: resolved_approval,
            provider: resolved_provider,
            execution_policy: policy,
            stream_id,
            prompt: &prompt,
            files: &[],
            model: model.as_deref(),
            effort: effort.as_deref(),
            task: Some(agent_task),
            preview_setup: false,
            workflow_memory,
            purpose: crate::sessions::LaunchPurpose::Chat,
            spoken: false,
        };
        let local_review = *purpose == Some(AgentTaskKind::LocalReview);
        let reusable = if let Some(source_id) = session_from.as_deref() {
            let conn = self.lock()?;
            let environment = db::environment_for_stream(&conn, stream_id)?;
            run.steps
                .iter()
                .rev()
                .find(|step| step.node_id == source_id && step.session_id.is_some())
                .and_then(|step| step.session_id)
                .map(|session_id| {
                    Ok::<_, CoreError>(
                        crate::sessions::store::sessions_for_stream(&conn, stream_id, u32::MAX)?
                            .into_iter()
                            .find(|session| session.id == session_id),
                    )
                })
                .transpose()?
                .flatten()
                .filter(|session| {
                    session.ended_at.is_none()
                        && environment
                            .as_ref()
                            .is_some_and(|env| env.id == session.environment_id)
                        && session.execution_policy == launch.execution_policy
                        && provider.is_none_or(|chosen| chosen == session.provider)
                })
        } else if reuse && (run.definition.person_started() || local_review) {
            self.reusable_task_session(&launch)?
        } else {
            None
        };
        let outcome = if let Some(session) = reusable {
            self.follow_up_workflow_task(id, run, &launch, &session)
        } else if session_from.is_none()
            && reuse
            && !run.definition.person_started()
            && !local_review
        {
            self.continue_workflow_task(id, run, &launch)
        } else {
            self.launch_session(id, &launch, |tx, session, turn_id, _created| {
                self.workflow_task_started(tx, id, run.id, &session, Some(turn_id))
            })
        }?;
        self.take_agent_reviews(id, reviews)?;
        let current = load(&*self.lock()?, run.id)?;
        if current.stop_requested.is_some()
            && let Some(session_id) = current.steps.last().and_then(|step| step.session_id)
        {
            self.stop_run_session(session_id)?;
        }
        Ok(outcome)
    }

    fn resolve_workflow_task(
        &self,
        run: &WorkflowRun,
        node: &super::WorkflowNode,
        stream_id: StreamId,
    ) -> Result<Box<TaskSnapshot>, CoreError> {
        let NodeBody::AgentTask {
            instructions,
            prompt: embedded,
            task_definition_id,
            execution_policy,
            result_schema,
            ..
        } = &node.body
        else {
            return Err(CoreError::invalid("This step is not an agent task."));
        };
        let selected = embedded
            .as_ref()
            .map(|p| p.snapshot_definition(&node.label, instructions, execution_policy))
            .or(task_definition_id
                .map(|id| {
                    run.tasks
                        .iter()
                        .find(|task| task.id == id)
                        .cloned()
                        .ok_or_else(|| CoreError::invalid("The admitted task is missing."))
                })
                .transpose()?);
        let prompt = if let Some(task) = &selected {
            if !task.plain_text {
                let conn = self.lock()?;
                let stream = db::require_stream(&conn, stream_id)?;
                let pull = crate::pulls::store::for_stream(&conn, stream_id)?;
                crate::tasks::resolve(task, &stream, pull.as_ref().map(|pull| &pull.snapshot))?
            } else if run.definition.binds_trigger_variables() {
                render_instructions(run, &task.template)?
            } else {
                task.template.clone()
            }
        } else {
            render_instructions(run, instructions)?
        };
        let mut task = selected.unwrap_or_else(|| TaskDefinition {
            id: crate::ids::TaskDefinitionId::generate(),
            revision: 1,
            name: node.label.clone(),
            template: instructions.clone(),
            plain_text: true,
            parameters: vec![],
            execution_policy: execution_policy.clone(),
            result_schema: None,
        });
        if embedded.is_some() || result_schema.is_some() {
            task.result_schema = result_schema
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?;
        }
        let prompt = if run.definition.memory_enabled {
            super::memory::prompt(
                &*self.lock()?,
                run,
                prompt,
                task.execution_policy.is_ordinary(),
            )?
        } else {
            prompt
        };
        Ok(Box::new(TaskSnapshot {
            definition: task,
            prompt,
        }))
    }

    fn workflow_agent_task(
        &self,
        id: ActionId,
        stream_id: StreamId,
        snapshot: Box<TaskSnapshot>,
        purpose: Option<AgentTaskKind>,
        continue_session: bool,
    ) -> Result<AgentTask, CoreError> {
        let retired =
            db::environment_for_stream(&*self.lock()?, stream_id)?.is_some_and(|environment| {
                environment.state == crate::domain::EnvironmentState::Retired
            });
        if retired {
            let _recreated =
                self.dispatch(Actor::Automation, Action::RecreateEnvironment { stream_id })?;
        }
        let pull = crate::pulls::store::for_stream(&*self.lock()?, stream_id)?;
        if purpose == Some(AgentTaskKind::ReviewPullRequest) {
            let pull = pull
                .as_ref()
                .ok_or_else(|| CoreError::invalid("This review needs a pull request."))?;
            if continue_session {
                let _refreshed = self.dispatch(
                    Actor::Automation,
                    Action::RefreshPullRequest {
                        pull_request_id: pull.id,
                    },
                )?;
                let _pulled = self.dispatch(Actor::Automation, Action::PullLatest { stream_id })?;
            }
            let current = crate::pulls::store::for_stream(&*self.lock()?, stream_id)?
                .ok_or_else(|| CoreError::invalid("This review needs a pull request."))?;
            self.prepare_pr_review(id, stream_id, &current.snapshot)?;
        }
        Ok(match (purpose, pull) {
            (Some(AgentTaskKind::LocalReview), _) => AgentTask::LocalReview {
                snapshot,
                previous_review_id: None,
            },
            (Some(AgentTaskKind::PreparePullRequest), _) => {
                AgentTask::PreparePullRequest { snapshot }
            }
            (Some(purpose), Some(pull)) => AgentTask::Definition {
                number: pull.snapshot.number,
                definition_id: snapshot.definition.id,
                purpose,
                snapshot: Some(snapshot),
                comment_ids: Vec::new(),
            },
            _ => AgentTask::AutomationTask {
                snapshot,
                person_started_build: false,
            },
        })
    }

    fn continue_workflow_task(
        &self,
        id: ActionId,
        run: &WorkflowRun,
        launch: &SessionLaunch<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        let session =
            crate::sessions::store::sessions_for_stream(&*self.lock()?, launch.stream_id, 1)?
                .into_iter()
                .next()
                .ok_or_else(|| {
                    CoreError::invalid("There is no session in this stream to continue.")
                })?;
        self.follow_up_workflow_task(id, run, launch, &session)
    }

    fn follow_up_workflow_task(
        &self,
        id: ActionId,
        run: &WorkflowRun,
        launch: &SessionLaunch<'_>,
        session: &Session,
    ) -> Result<ActionOutcome, CoreError> {
        if run.forbid_full_access
            && launch
                .approval_level
                .or(session.approval_level)
                .is_some_and(crate::sessions::ApprovalLevel::is_full_access)
        {
            return Err(CoreError::invalid(
                "Only a person can run a workflow with Full access.",
            ));
        }
        crate::sessions::approval_level::validate(
            launch.approval_level,
            session.provider,
            &session.execution_policy,
        )?;
        if session.execution_policy != launch.execution_policy {
            return Err(CoreError::invalid(
                "The latest session has a different execution policy. Choose a fresh session or match its policy.",
            ));
        }
        {
            let conn = self.lock()?;
            link_session(&conn, id, session)?;
            let _updated = conn.execute(
                "UPDATE sessions SET task = ?2 WHERE id = ?1",
                params![session.id, serde_json::to_string(&launch.task)?],
            )?;
        }
        // A model or effort belongs to the step's agent. A scheduled step can
        // continue another agent's session, which keeps its own.
        let (model, effort) =
            if session.provider == SessionProvider::Codex && session.provider == launch.provider {
                (launch.model, launch.effort)
            } else {
                (None, None)
            };
        let _outcome = self.send_follow_up(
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
            let turn_id = crate::sessions::store::latest_turn(tx, session.id)?;
            self.workflow_task_started(tx, id, run.id, &session, turn_id.as_deref())
        })
    }

    fn workflow_task_started(
        &self,
        tx: &Connection,
        id: ActionId,
        run_id: WorkflowRunId,
        session: &Session,
        turn_id: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let mut current = load(tx, run_id)?;
        // A follow-up acknowledgement can arrive before its turn-start event.
        if let Some(step) = current.steps.last_mut()
            && turn_id != step.previous_turn_id.as_deref()
        {
            step.turn_id = turn_id.map(str::to_owned);
        }
        save(tx, &mut current, Some(id))?;
        settle_for_session(
            tx,
            session.id,
            session.state,
            session.state_detail.as_deref(),
            self.now(),
        )?;
        Ok(updated(load(tx, run_id)?))
    }

    fn complete_workflow_node(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        end: Option<EndOutcome>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut run = load(tx, run_id)?;
            expire_if_due(tx, &mut run, self.now())?;
            if requested_stop(&mut run, self.now()) {
                save(tx, &mut run, Some(id))?;
                return Ok(updated(run));
            }
            finish_step(&mut run, true, None, self.now());
            if let Some(outcome) = end {
                run.status = match outcome {
                    EndOutcome::Succeeded => Status::Succeeded,
                    EndOutcome::Attention => Status::Attention,
                    EndOutcome::Failed => Status::Failed,
                };
                run.finished_at = Some(self.now());
                run.detail = match outcome {
                    EndOutcome::Succeeded => None,
                    EndOutcome::Attention => {
                        Some("The workflow ended needing attention.".to_owned())
                    }
                    EndOutcome::Failed => {
                        Some("The workflow ended with a failed outcome.".to_owned())
                    }
                };
            }
            save(tx, &mut run, Some(id))?;
            Ok(updated(run))
        })
    }

    fn create_workflow_stream(
        &self,
        id: ActionId,
        run: &WorkflowRun,
    ) -> Result<StreamId, CoreError> {
        let now = self.now();
        let stream = crate::domain::Stream {
            id: StreamId::generate(),
            repository_id: run.repository(),
            parent_id: None,
            title: run.definition.name.clone(),
            intent: String::new(),
            origin: crate::domain::StreamOrigin::Automation,
            attention: crate::domain::Attention::Active,
            parent_relation: crate::domain::ParentRelation::Work,
            closure: None,
            snoozed_until: None,
            snoozed_at: None,
            snooze_scope: None,
            woken_at: None,
            note: None,
            work_type: None,
            kind: crate::domain::StreamKind::Delivery,
            pinned_at: None,
            device_id: Some(self.device_id),
            created_at: now,
            updated_at: now,
        };
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        db::insert_stream(&tx, &stream)?;
        db::insert_event(
            &tx,
            &self.event(
                id,
                Some(stream.id),
                stream.repository_id,
                EventPayload::StreamCreated {
                    origin: stream.origin,
                    parent_id: None,
                    repository_id: stream.repository_id,
                },
            ),
        )?;
        let mut current = load(&tx, run.id)?;
        current.stream_id = Some(stream.id);
        save(&tx, &mut current, Some(id))?;
        tx.commit()?;
        Ok(stream.id)
    }
}

/// Why a queued run must not take its next step, rearming a condition it consumed.
fn skip_reason(
    conn: &Connection,
    run: &WorkflowRun,
    now: Timestamp,
) -> Result<Option<&'static str>, CoreError> {
    let workflow = store::require(conn, run.workflow_id)?;
    let first =
        run.steps.is_empty() && matches!(run.trigger, RunTrigger::Scheduled | RunTrigger::Event);
    if workflow.state == super::WorkflowState::Archived
        || (first && workflow.state != super::WorkflowState::Enabled)
    {
        return Ok(Some(
            "The workflow was paused or archived before this run started.",
        ));
    }
    if !first {
        return Ok(None);
    }
    if run.scheduled_for.is_some() && conn.query_row("SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id = ?1 AND status IN ('waiting', 'review')
        AND coalesce(json_extract(run_json, '$.repositoryId'), json_extract(run_json, '$.definition.repositoryIds[0]'), json_extract(run_json, '$.definition.repositoryId')) IS ?2)", params![run.workflow_id, run.repository()], |row| row.get::<_, bool>(0))? {
        return Ok(Some("Skipped: an earlier run is parked."));
    }
    let reason = if stale(run, now) {
        "Skipped: it waited more than 12 hours to start."
    } else if super::conditions::is_current(conn, run, now)? {
        return Ok(None);
    } else {
        "Skipped: the PR condition or execution guards changed before work started."
    };
    super::conditions::rearm(conn, run)?;
    Ok(Some(reason))
}

fn iteration_limit_reason(run: &WorkflowRun) -> Option<String> {
    let node = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor)?;
    let limit = node.max_iterations?;
    let visits = run
        .steps
        .iter()
        .filter(|step| step.node_id == node.id)
        .count();
    (visits >= usize::try_from(limit).unwrap_or(usize::MAX)).then(|| {
        format!(
            "Stopped before '{}': reached its iteration limit of {limit}. Review the run before trying again.",
            node.label
        )
    })
}

fn conn_busy(conn: &Connection, run: &WorkflowRun) -> Result<bool, CoreError> {
    Ok(conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES} AND (stream_id = ?2 OR (workflow_id = ?1 AND NOT ?3))) OR EXISTS(SELECT 1 FROM stream_runs WHERE active = 1 AND stream_id = ?2 AND json_extract(run_json, '$.state') = 'running') OR EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?2 AND ended_at IS NULL AND state IN {SESSION_WORKING_STATES})"), params![run.workflow_id, run.stream_id, run.definition.person_started()], |row| row.get(0))?)
}

fn finish_stopped(run: &mut WorkflowRun, detail: String, now: Timestamp) {
    if let Some(step) = run
        .steps
        .last_mut()
        .filter(|step| step.status == StepStatus::Running)
    {
        step.status = StepStatus::Failed;
        step.finished_at = Some(now);
        step.detail = Some(detail.clone());
    }
    run.status = if run.stop_requested == Some(StopRequest::Cancel) {
        Status::Cancelled
    } else {
        Status::Interrupted
    };
    run.detail = Some(detail);
    run.finished_at = Some(now);
}

pub(super) const OVERALL_EXPIRED: &str =
    "Stopped incomplete: the workflow reached its overall duration.";

fn expire_if_due(
    conn: &Connection,
    run: &mut WorkflowRun,
    now: Timestamp,
) -> Result<(), CoreError> {
    if run.stop_requested.is_none()
        && super::control::expired(&store::require(conn, run.workflow_id)?, now)
    {
        run.stop_requested = Some(StopRequest::Deadline);
        run.detail = Some(OVERALL_EXPIRED.to_owned());
    }
    Ok(())
}

fn stop_explanation(stop: StopRequest) -> &'static str {
    match stop {
        StopRequest::Cancel => "Cancelled.",
        StopRequest::Deadline => "Stopped: the workflow ran past its two-hour execution limit.",
    }
}

pub(super) fn requested_stop(run: &mut WorkflowRun, now: Timestamp) -> bool {
    let Some(stop) = run.stop_requested else {
        return false;
    };
    finish_stopped(
        run,
        run.detail
            .clone()
            .unwrap_or_else(|| stop_explanation(stop).to_owned()),
        now,
    );
    true
}

pub(crate) fn overdue(conn: &Connection, now: Timestamp) -> Result<Vec<WorkflowRunId>, CoreError> {
    let mut statement = conn.prepare(&format!("SELECT id FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES} AND json_extract(run_json, '$.stopRequested') IS NULL AND json_extract(run_json, '$.steps[#-1].startedAt') <= ?1"))?;
    Ok(statement
        .query_map([now.plus_millis(-RUN_DEADLINE_MILLIS)], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

fn finish_step(run: &mut WorkflowRun, success: bool, detail: Option<String>, now: Timestamp) {
    run.detail = None;
    if let Some(step) = run.steps.last_mut() {
        step.status = if success {
            StepStatus::Succeeded
        } else {
            StepStatus::Failed
        };
        step.finished_at = Some(now);
        step.detail.clone_from(&detail);
    }
    let port = if success { "next" } else { "failed" };
    route(run, port, detail, now);
}

pub(super) fn follow_port(
    run: &mut WorkflowRun,
    port: &str,
    detail: Option<String>,
    now: Timestamp,
) {
    if let Some(step) = run.steps.last_mut() {
        step.status = StepStatus::Succeeded;
        step.finished_at = Some(now);
        step.detail.clone_from(&detail);
    }
    run.detail = None;
    route(run, port, detail, now);
}

fn route(run: &mut WorkflowRun, port: &str, detail: Option<String>, now: Timestamp) {
    if let Some(edge) = run
        .definition
        .edges
        .iter()
        .find(|edge| edge.from == run.cursor && edge.port == port)
    {
        run.cursor.clone_from(&edge.to);
        run.status = Status::Queued;
    } else {
        run.status = Status::Failed;
        run.finished_at = Some(now);
        run.detail = detail.or_else(|| {
            Some(format!(
                "Step '{}' has no connected {port} port.",
                run.cursor
            ))
        });
    }
}

/// Link before the provider starts, so even immediate completion finds its run.
pub(crate) fn link_session(
    conn: &Connection,
    action: ActionId,
    session: &Session,
) -> Result<(), CoreError> {
    let id = conn
        .query_row(
            "SELECT id FROM workflow_runs WHERE action_id = ?1 AND status = 'preparing'",
            [action],
            |row| row.get::<_, WorkflowRunId>(0),
        )
        .optional()?;
    if let Some(id) = id {
        let mut run = load(conn, id)?;
        let step = run
            .steps
            .last_mut()
            .ok_or_else(|| CoreError::invalid("A workflow session has no step."))?;
        step.previous_turn_id = crate::sessions::store::latest_turn(conn, session.id)?;
        step.session_id = Some(session.id);
        run.status = Status::Running;
        save(conn, &mut run, None)?;
    }
    Ok(())
}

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
    let id = conn.query_row(&format!("SELECT id FROM workflow_runs WHERE session_id = ?1 AND status IN {WORKFLOW_EXECUTING_STATUSES}"), [session_id], |row| row.get::<_, WorkflowRunId>(0)).optional()?;
    let Some(id) = id else {
        return Ok(());
    };
    let mut run = load(conn, id)?;
    expire_if_due(conn, &mut run, now)?;
    if requested_stop(&mut run, now) {
        return save(conn, &mut run, None);
    }
    if state == SessionState::Interrupted {
        finish_stopped(
            &mut run,
            detail
                .unwrap_or("The workflow task was interrupted.")
                .to_owned(),
            now,
        );
        return save(conn, &mut run, None);
    }
    let continuing = run
        .steps
        .last()
        .is_some_and(|step| step.previous_turn_id.is_some())
        || run.definition.nodes.iter().any(|node| {
            node.id == run.cursor
                && matches!(
                    node.body,
                    NodeBody::AgentTask {
                        continue_session: Some(true),
                        ..
                    } | NodeBody::AgentTask {
                        session_from: Some(_),
                        ..
                    }
                )
        });
    let turn_id = crate::sessions::store::latest_turn(conn, session_id)?;
    let step = run
        .steps
        .last_mut()
        .ok_or_else(|| CoreError::invalid("A workflow session has no step."))?;
    let started = !continuing || (turn_id.is_some() && turn_id != step.previous_turn_id);
    if started && step.turn_id.is_none() {
        step.turn_id = turn_id;
    }
    let result = if continuing {
        None
    } else {
        crate::sessions::results::load(conn, session_id)?
    };
    let mut success = state == SessionState::Idle && started;
    let mut detail = detail.map(ToOwned::to_owned);
    if let Some(result) = result {
        let step = run
            .steps
            .last_mut()
            .ok_or_else(|| CoreError::invalid("A workflow session has no step."))?;
        if step.turn_id.is_none() {
            step.turn_id.clone_from(&result.turn_id);
        }
        success &= result.status == crate::sessions::TaskResultStatus::Valid
            && result.turn_id == step.turn_id;
        if success && let Some(Value::Object(values)) = result.value {
            run.variables.extend(values);
        }
        if !success {
            detail = result.error.or(detail);
        }
    }
    let review: Option<(crate::code_reviews::ReviewStatus, Option<String>)> = conn.query_row(
        "SELECT status, detail FROM code_reviews WHERE session_id = ?1 AND turn_id = ?2 ORDER BY rowid DESC LIMIT 1",
        params![session_id, run.steps.last().and_then(|step| step.turn_id.as_deref())],
        |row| Ok((row.get(0)?, row.get(1)?)),
    ).optional()?;
    if let Some((status, reason)) = review {
        success &= status == crate::code_reviews::ReviewStatus::Completed;
        if !success {
            detail = reason.or(detail);
        }
    }
    if !success && detail.is_none() {
        detail = Some(
            if started {
                "The agent task failed or was interrupted."
            } else {
                "The follow-up turn did not start."
            }
            .to_owned(),
        );
    }
    finish_step(&mut run, success, detail, now);
    save(conn, &mut run, None)
}

/// Never retry a claimed effect after a restart. Queued cursors are safe to resume.
pub(crate) fn recover(conn: &mut Connection, now: Timestamp) -> Result<(), CoreError> {
    let transaction = conn.transaction()?;
    {
        let conn = &*transaction;
        let mut statement =
            conn.prepare("SELECT id FROM workflows WHERE state = 'enabled' AND anchor_at IS NULL")?;
        let uninitialized = statement
            .query_map([], |row| row.get::<_, WorkflowId>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in uninitialized {
            let workflow = store::require(conn, id)?;
            let next = match source(&workflow) {
                Some(WorkflowTriggerSource::Schedule {
                    schedule,
                    time_zone,
                }) => Calculator::new(schedule, time_zone, now)?.next_after(now),
                _ => None,
            };
            let _rows = conn.execute("UPDATE workflows SET anchor_at = ?2, next_due_at = ?3, event_cursor = (SELECT coalesce(max(recorded_sequence), 0) FROM events) WHERE id = ?1", params![id, now, next])?;
        }
        let mut statement = conn.prepare(&format!(
            "SELECT run_json FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES}"
        ))?;
        let runs = statement
            .query_map([], |row| db::json_column::<WorkflowRun>(row, 0))?
            .collect::<Result<Vec<_>, _>>()?;
        for mut run in runs {
            if !requested_stop(&mut run, now) {
                finish_stopped(
                    &mut run,
                    "Interrupted when MergeTray stopped. The claimed step was not replayed."
                        .to_owned(),
                    now,
                );
            }
            save(conn, &mut run, None)?;
        }
    }
    transaction.commit()?;
    Ok(())
}

fn render_instructions(run: &WorkflowRun, template: &str) -> Result<String, CoreError> {
    let names = run.variables.keys().cloned().collect::<Vec<_>>();
    crate::tasks::render_variables(template, &names, |name| {
        let value = run
            .variables
            .get(name)
            .ok_or_else(|| CoreError::invalid(format!("Missing workflow variable: {name}.")))?;
        Ok(value
            .as_str()
            .map_or_else(|| value.to_string(), ToOwned::to_owned))
    })
}

/// Whether the run's current step is the one that marks its stream Done.
fn closes_its_stream(run: &WorkflowRun) -> bool {
    run.definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor)
        .is_some_and(|node| {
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

fn direct_action(
    conn: &Connection,
    run: &WorkflowRun,
    stream_id: StreamId,
    kind: super::DirectActionKind,
) -> Result<Action, CoreError> {
    use super::DirectActionKind;
    Ok(match kind {
        DirectActionKind::MarkStreamDone => Action::SetAttention {
            stream_id,
            change: AttentionChange::Done,
        },
        DirectActionKind::RetireWorktree => Action::RetireEnvironment {
            stream_id,
            force: false,
        },
        DirectActionKind::CommentOnPullRequest => Action::CommentOnPullRequest {
            stream_id,
            body: run
                .variables
                .get("comment")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    CoreError::invalid(
                        "Comment on pull request needs a string variable named comment.",
                    )
                })?
                .to_owned(),
        },
        DirectActionKind::RequestReview => {
            let pull = crate::pulls::store::for_stream(conn, stream_id)?
                .ok_or_else(|| CoreError::invalid("This stream has no pull request."))?;
            let reviewers: Vec<String> =
                serde_json::from_value(run.variables.get("reviewers").cloned().ok_or_else(
                    || CoreError::invalid("Request review needs a reviewers array variable."),
                )?)?;
            Action::RequestReview {
                stream_id,
                number: pull.snapshot.number,
                reviewers,
            }
        }
    })
}

/// Counts every pending result, including runs outside the history window.
pub(crate) fn attention_count(conn: &Connection, workflow: WorkflowId) -> Result<u32, CoreError> {
    Ok(conn.query_row("SELECT count(*) FROM workflow_runs WHERE workflow_id = ?1 AND json_extract(run_json, '$.needsAttention') = 1", [workflow], |row| row.get(0))?)
}

pub(super) fn result(conn: &Connection, run: &WorkflowRun) -> Result<Option<String>, CoreError> {
    let Some(step) = run
        .steps
        .iter()
        .rev()
        .find(|step| step.session_id.is_some())
    else {
        return Ok(None);
    };
    let Some(session) = step.session_id else {
        return Ok(None);
    };
    if let Some(result) = crate::sessions::results::load(conn, session)?
        .filter(|result| result.turn_id == step.turn_id)
    {
        return Ok(result.output);
    }
    let mut statement = conn.prepare("SELECT json_extract(item_json, '$.text') FROM session_items WHERE session_id = ?1 AND turn_id = ?2 AND json_extract(item_json, '$.type') = 'agent_message' AND json_extract(item_json, '$.finalAnswer') = 1 ORDER BY rowid DESC LIMIT 1")?;
    Ok(statement
        .query_row(params![session, step.turn_id], |row| row.get(0))
        .optional()?
        .flatten())
}

impl Core {
    pub(crate) fn review_workflow_run(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut run = load(tx, run_id)?;
            if run.status == Status::Review {
                run.stop_requested = Some(StopRequest::Cancel);
                finish_stopped(
                    &mut run,
                    "Human review dismissed without an answer.".to_owned(),
                    self.now(),
                );
            }
            if run.finished_at.is_none() {
                return Err(CoreError::invalid(
                    "This run is still going; review it once it finishes.",
                ));
            }
            if run.reviewed_at.is_none() {
                run.reviewed_at = Some(self.now());
                run.needs_attention = false;
                save(tx, &mut run, Some(id))?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        run.stream_id,
                        db::existing_repository_id(tx, run.repository())?,
                        EventPayload::WorkflowRunReviewed {
                            workflow_id: run.workflow_id,
                            run_id,
                        },
                    ),
                )?;
            }
            Ok(updated(run))
        })
    }
}
