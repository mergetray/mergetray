//! Workflow records.

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::{Workflow, WorkflowState, shared_nodes};
use crate::db::json_column;
use crate::error::CoreError;
use crate::ids::{TriggerId, WorkflowId};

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
