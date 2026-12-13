//! PR admission uses the same involvement, readiness and occurrence checks as automations.
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{NodeBody, Workflow, WorkflowRun, WorkflowTriggerSource, runs};
use crate::actions::ActionOutcome;
use crate::db::WORKFLOW_UNFINISHED_STATUSES;
use crate::error::CoreError;
use crate::ids::{ActionId, StreamId};
use crate::readiness::RuleId;
use crate::workflows::helpers::condition_key;
use crate::{db, time::Timestamp};

pub(super) fn admit(
    conn: &Connection,
    workflow: &Workflow,
    rule: RuleId,
    now: Timestamp,
    action: ActionId,
) -> Result<ActionOutcome, CoreError> {
    let mut admitted = None;
    for (pull, eligible) in
        crate::queries::pr_condition_candidates(conn, &workflow.definition, now)?
    {
        let stream_id = pull.stream_id;
        if !crate::readiness::pr_condition_matches(&pull.snapshot, rule) {
            let _rows = conn.execute("UPDATE workflow_conditions SET fingerprint = NULL WHERE workflow_id = ?1 AND stream_id = ?2", params![workflow.definition.id, stream_id])?;
            continue;
        }
        if !eligible || pull.snapshot.head_sha.is_empty() {
            continue;
        }
        let busy: bool = conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE status IN {WORKFLOW_UNFINISHED_STATUSES} AND (stream_id = ?1 OR (workflow_id = ?2 AND json_extract(run_json, '$.triggeringEvent.streamId') = ?1)))"), params![stream_id, workflow.definition.id], |row| row.get(0))?;
        if busy {
            continue;
        }
        let key = condition_key(conn, &pull, rule)?;
        let consumed: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM workflow_conditions WHERE workflow_id = ?1 AND stream_id = ?2 AND fingerprint = ?3)", params![workflow.definition.id, stream_id, key], |row| row.get(0))?;
        if consumed {
            continue;
        }
        let event = conn.query_row(&format!("SELECT {} FROM events WHERE stream_id = ?1 AND kind IN ('pull_request_changed', 'pull_request_attached') ORDER BY recorded_sequence DESC LIMIT 1", db::EVENT_COLUMNS), [stream_id], db::event_from_row).optional()?.ok_or_else(|| CoreError::invalid("This PR has no recorded observation for condition provenance."))?;
        let mut run = runs::admit(
            conn,
            workflow,
            runs::Admission {
                repository_id: event.repository_id,
                event: Some(&event),
                condition_key: Some(key.clone()),
                ..runs::Admission::default()
            },
            now,
        )?;
        runs::insert(conn, &mut run, None, action)?;
        let _rows = conn.execute("INSERT INTO workflow_conditions VALUES (?1, ?2, ?3) ON CONFLICT(workflow_id, stream_id) DO UPDATE SET fingerprint = excluded.fingerprint", params![workflow.definition.id, stream_id, key])?;
        admitted = Some(run);
    }
    Ok(admitted.map_or_else(
        || ActionOutcome::WorkflowSaved {
            workflow: Box::new(workflow.clone()),
        },
        |run| ActionOutcome::WorkflowRunUpdated { run: Box::new(run) },
    ))
}

pub(super) fn is_current(
    conn: &Connection,
    run: &WorkflowRun,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let Some(rule) = run
        .definition
        .nodes
        .iter()
        .find_map(|node| match node.body {
            NodeBody::Trigger {
                source: WorkflowTriggerSource::PrCondition { rule },
                ..
            } => Some(rule),
            NodeBody::Trigger { .. }
            | NodeBody::AgentTask { .. }
            | NodeBody::DirectAction { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::Check { .. }
            | NodeBody::YourTurn { .. }
            | NodeBody::End { .. } => None,
        })
    else {
        return Ok(true);
    };
    let Some(stream_id) = run
        .triggering_event
        .as_ref()
        .and_then(|event| event.stream_id)
    else {
        return Ok(false);
    };
    if db::load_stream(conn, stream_id)?
        .is_none_or(|stream| stream.repository_id != run.repository())
    {
        return Ok(false);
    }
    for (pull, eligible) in crate::queries::pr_condition_candidates(conn, &run.definition, now)? {
        if pull.stream_id == stream_id
            && eligible
            && crate::readiness::pr_condition_matches(&pull.snapshot, rule)
            && Some(condition_key(conn, &pull, rule)?) == run.condition_key
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A condition whose run never started can admit again.
pub(super) fn rearm(conn: &Connection, run: &WorkflowRun) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE workflow_conditions SET fingerprint = NULL WHERE workflow_id = ?1 AND stream_id = ?2 AND fingerprint = ?3",
        params![
            run.workflow_id,
            run.triggering_event.as_ref().and_then(|event| event.stream_id),
            run.condition_key
        ],
    )?;
    Ok(())
}

pub(super) fn event_stream(conn: &Connection, run: &WorkflowRun) -> Result<StreamId, CoreError> {
    if run.definition.nodes.iter().any(|node| {
        matches!(
            node.body,
            NodeBody::Trigger {
                source: WorkflowTriggerSource::PersonStarted { .. } | WorkflowTriggerSource::Manual,
                ..
            }
        )
    }) {
        let stream_id = run
            .stream_id
            .ok_or_else(|| CoreError::invalid("The run has no selected stream."))?;
        let stream = db::require_stream(conn, stream_id)?;
        if run
            .repository()
            .is_some_and(|id| Some(id) != stream.repository_id)
        {
            return Err(CoreError::invalid(
                "The stream no longer belongs to the workflow repository.",
            ));
        }
        return Ok(stream_id);
    }
    let event = run
        .triggering_event
        .as_ref()
        .ok_or_else(|| CoreError::invalid("The run has no triggering event."))?;
    let repository = run
        .repository()
        .ok_or_else(|| CoreError::invalid("The workflow has no repository."))?;
    if run.definition.nodes.iter().any(|node| {
        matches!(
            node.body,
            NodeBody::Trigger {
                source: WorkflowTriggerSource::PullRequestMerged,
                ..
            }
        )
    }) {
        return crate::workflows::helpers::merged_event_stream(conn, event, repository);
    }
    let stream_id = event
        .stream_id
        .ok_or_else(|| CoreError::invalid("The event has no stream."))?;
    if db::require_stream(conn, stream_id)?.repository_id != Some(repository)
        || event.repository_id != Some(repository)
    {
        return Err(CoreError::invalid(
            "The event stream no longer belongs to the workflow repository.",
        ));
    }
    Ok(stream_id)
}
