//! PR admission uses the same involvement, readiness and occurrence checks as automations.
use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{NodeBody, Workflow, WorkflowRun, WorkflowTriggerSource, runs, store};
use crate::actions::ActionOutcome;
use crate::db::WORKFLOW_UNFINISHED_STATUSES;
use crate::error::CoreError;
use crate::ids::{ActionId, StreamId, WorkflowId};
use crate::readiness::RuleId;
use crate::workflows::helpers::condition_key;
use crate::{db, time::Timestamp};

fn clear_stale_fingerprints(
    conn: &Connection,
    workflow_id: WorkflowId,
    matching_streams: &HashSet<StreamId>,
) -> Result<(), CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT stream_id FROM workflow_conditions
         WHERE workflow_id = ?1 AND fingerprint IS NOT NULL",
    )?;
    let armed: Vec<StreamId> = statement
        .query_map([workflow_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for stream_id in armed {
        if !matching_streams.contains(&stream_id) {
            let _rows = conn.execute(
                "UPDATE workflow_conditions SET fingerprint = NULL
                 WHERE workflow_id = ?1 AND stream_id = ?2",
                params![workflow_id, stream_id],
            )?;
        }
    }
    Ok(())
}

fn candidate_ready(
    conn: &Connection,
    workflow_id: WorkflowId,
    pull: &crate::pulls::PullRequest,
    rule: RuleId,
) -> Result<Option<String>, CoreError> {
    let stream_id = pull.stream_id;
    let busy: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE status IN {WORKFLOW_UNFINISHED_STATUSES}
             AND (stream_id = ?1 OR (workflow_id = ?2 AND json_extract(run_json, '$.triggeringEvent.streamId') = ?1)))"
        ),
        params![stream_id, workflow_id],
        |row| row.get(0),
    )?;
    if busy {
        return Ok(None);
    }
    let key = condition_key(conn, pull, rule)?;
    let consumed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_conditions
         WHERE workflow_id = ?1 AND stream_id = ?2 AND fingerprint = ?3)",
        params![workflow_id, stream_id, key],
        |row| row.get(0),
    )?;
    Ok((!consumed).then_some(key))
}

/// Rearms cleared PR conditions without dispatching an admission action, and
/// returns only those enabled `PrCondition` workflows with a candidate ready to admit.
pub(super) fn observe_due(
    conn: &Connection,
    now: Timestamp,
) -> Result<Vec<(Timestamp, WorkflowId)>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT w.id, w.created_at FROM workflows w
         WHERE w.state = 'enabled'
           AND EXISTS (
               SELECT 1 FROM json_each(w.definition_json, '$.nodes') t
               WHERE json_extract(t.value, '$.body.kind') = 'trigger'
                 AND json_extract(t.value, '$.body.source.kind') = 'pr_condition'
           )
         ORDER BY w.created_at, w.id",
    )?;
    let workflows: Vec<(WorkflowId, Timestamp)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut due = Vec::new();
    for (workflow_id, created_at) in workflows {
        let workflow = store::require(conn, workflow_id)?;
        let Some(WorkflowTriggerSource::PrCondition { rule }) = runs::source(&workflow) else {
            continue;
        };
        let candidates = crate::queries::pr_condition_candidates(conn, &workflow.definition, now)?;
        let mut matching_streams = HashSet::new();
        let mut ready = false;
        for (pull, eligible) in &candidates {
            if !crate::readiness::pr_condition_matches(&pull.snapshot, *rule) {
                continue;
            }
            let _inserted = matching_streams.insert(pull.stream_id);
            if !ready
                && *eligible
                && !pull.snapshot.head_sha.is_empty()
                && candidate_ready(conn, workflow_id, pull, *rule)?.is_some()
            {
                ready = true;
            }
        }
        clear_stale_fingerprints(conn, workflow_id, &matching_streams)?;
        if ready {
            due.push((created_at, workflow_id));
        }
    }
    Ok(due)
}

pub(super) fn admit(
    conn: &Connection,
    workflow: &Workflow,
    rule: RuleId,
    now: Timestamp,
    action: ActionId,
) -> Result<ActionOutcome, CoreError> {
    let mut admitted = None;
    let candidates = crate::queries::pr_condition_candidates(conn, &workflow.definition, now)?;
    let mut matching_streams = HashSet::new();
    for (pull, eligible) in candidates {
        let stream_id = pull.stream_id;
        if !crate::readiness::pr_condition_matches(&pull.snapshot, rule) {
            continue;
        }
        let _inserted = matching_streams.insert(stream_id);
        if !eligible || pull.snapshot.head_sha.is_empty() {
            continue;
        }
        let Some(key) = candidate_ready(conn, workflow.definition.id, &pull, rule)? else {
            continue;
        };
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
    clear_stale_fingerprints(conn, workflow.definition.id, &matching_streams)?;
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
