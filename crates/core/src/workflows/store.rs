//! Workflow records.

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::{Workflow, WorkflowState, shared_nodes};
use crate::db::{WORKFLOW_EXECUTING_STATUSES, WORKFLOW_UNFINISHED_STATUSES, json_column};
use crate::error::CoreError;
use crate::ids::{RepositoryId, TriggerId, WorkflowId};

const COLUMNS: &str =
    "definition_json, revision, state, created_at, updated_at, state_reason, started_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Workflow> {
    Ok(Workflow {
        definition: json_column(row, 0)?,
        revision: row.get(1)?,
        state: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        state_reason: row.get(5)?,
        started_at: row.get(6)?,
    })
}

pub(crate) fn insert(conn: &Connection, workflow: &Workflow) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            workflow.definition.id,
            serde_json::to_string(&workflow.definition)?,
            workflow.revision,
            workflow.state,
            workflow.created_at,
            workflow.updated_at
        ],
    )?;
    Ok(())
}

pub(crate) fn update(conn: &Connection, workflow: &Workflow) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE workflows SET definition_json = ?2, revision = ?3, state = ?4, updated_at = ?5, state_reason = ?6, started_at = ?7
         WHERE id = ?1",
        params![
            workflow.definition.id,
            serde_json::to_string(&workflow.definition)?,
            workflow.revision,
            workflow.state,
            workflow.updated_at,
            workflow.state_reason,
            workflow.started_at
        ],
    )?;
    Ok(())
}

pub(crate) fn require(conn: &Connection, id: WorkflowId) -> Result<Workflow, CoreError> {
    let mut workflow = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM workflows WHERE id = ?1"),
            params![id],
            from_row,
        )
        .optional()?
        .ok_or_else(|| CoreError::not_found("Workflow", &id))?;
    shared_nodes::fill_all(conn, [&mut workflow.definition])?;
    Ok(workflow)
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<Workflow>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM workflows ORDER BY created_at, id"
    ))?;
    let mut workflows = statement
        .query_map([], from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    shared_nodes::fill_all(
        conn,
        workflows
            .iter_mut()
            .map(|workflow| &mut workflow.definition),
    )?;
    Ok(workflows)
}

/// Non-archived workflows with an overall duration limit, skipping archived
/// and unbounded workflows before JSON deserialization.
pub(crate) fn bounded_active(conn: &Connection) -> Result<Vec<Workflow>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM workflows
         WHERE state != 'archived'
           AND json_extract(definition_json, '$.overallDurationMinutes') IS NOT NULL
         ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Names of workflows, not archived, that start on or wait for a trigger.
pub(crate) fn using_trigger(conn: &Connection, id: TriggerId) -> Result<Vec<String>, CoreError> {
    Ok(all(conn)?
        .into_iter()
        .filter(|workflow| {
            workflow.state != WorkflowState::Archived && workflow.definition.uses_trigger(id)
        })
        .map(|workflow| workflow.definition.name)
        .collect())
}

/// Names of non-archived routines and repository-scoped stream workflows that
/// reference `id`.
pub(crate) fn using_repository(
    conn: &Connection,
    id: RepositoryId,
) -> Result<(Vec<String>, Vec<String>), CoreError> {
    let mut routines = Vec::new();
    let mut workflows = Vec::new();
    for workflow in all(conn)? {
        if workflow.state == WorkflowState::Archived
            || !workflow.definition.repository_ids.contains(&id)
        {
            continue;
        }
        if workflow.definition.attached.is_some() {
            workflows.push(workflow.definition.name);
        } else {
            routines.push(workflow.definition.name);
        }
    }
    Ok((routines, workflows))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnfinishedRepositoryRun {
    Executing,
    QueuedOrWaiting,
}

/// Whether any unfinished routine run still targets `id`.
pub(crate) fn unfinished_run_for_repository(
    conn: &Connection,
    id: RepositoryId,
) -> Result<Option<UnfinishedRepositoryRun>, CoreError> {
    let target_matches = "coalesce(
        json_extract(run_json, '$.repositoryId'),
        json_extract(run_json, '$.definition.repositoryIds[0]'),
        json_extract(run_json, '$.definition.repositoryId')
    ) = ?1";
    let executing: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(
                 SELECT 1 FROM workflow_runs
                 WHERE status IN {WORKFLOW_EXECUTING_STATUSES}
                   AND {target_matches}
             )"
        ),
        params![id],
        |row| row.get(0),
    )?;
    if executing {
        return Ok(Some(UnfinishedRepositoryRun::Executing));
    }
    let unfinished: bool = conn.query_row(
        &format!(
            "SELECT EXISTS(
                 SELECT 1 FROM workflow_runs
                 WHERE status IN {WORKFLOW_UNFINISHED_STATUSES}
                   AND {target_matches}
             )"
        ),
        params![id],
        |row| row.get(0),
    )?;
    Ok(unfinished.then_some(UnfinishedRepositoryRun::QueuedOrWaiting))
}
