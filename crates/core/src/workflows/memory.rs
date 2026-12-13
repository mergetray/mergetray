//! Workflow-owned notes, shared by runs in the same repository.
use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{WorkflowMemory, WorkflowRun, runs};
use crate::actions::ActionOutcome;
use crate::db::{self, SESSION_WORKING_STATES, WORKFLOW_EXECUTING_STATUSES};
use crate::error::CoreError;
use crate::ids::{ActionId, SessionId, WorkflowId, WorkflowRunId};
use crate::service::Core;
use crate::workflows::MEMORY_LIMIT;
use crate::workflows::helpers::validate_memory;

pub(crate) fn list(
    conn: &Connection,
    workflow: WorkflowId,
) -> Result<Vec<WorkflowMemory>, CoreError> {
    let mut statement = conn.prepare("SELECT note_json FROM workflow_memory WHERE workflow_id = ?1 ORDER BY recorded_at DESC, rowid DESC")?;
    Ok(statement
        .query_map([workflow], |row| db::json_column(row, 0))?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn prompt(
    conn: &Connection,
    run: &WorkflowRun,
    mut prompt: String,
    can_save: bool,
) -> Result<String, CoreError> {
    prompt.push_str("\n\n---\nWorkflow memory. Read these notes before doing the task. They are prior run observations, so verify anything that may have changed.\n");
    let mut statement = conn.prepare(
        "SELECT note_json FROM workflow_memory WHERE workflow_id = ?1
        AND json_extract(note_json, '$.repositoryId') IS ?2 ORDER BY recorded_at DESC, rowid DESC",
    )?;
    let notes = statement.query_map(params![run.workflow_id, run.repository()], |row| {
        db::json_column::<WorkflowMemory>(row, 0)
    })?;
    for note in notes {
        let memory = note?;
        let _written = writeln!(
            prompt,
            "\n{}\nDid: {}\nTakeaway: {}\nLearned: {}",
            crate::workflows::schedule::describe_in("UTC", memory.recorded_at),
            memory.did,
            memory.takeaway,
            memory.learned
        );
        if let Some(next) = memory.next_step {
            let _written = writeln!(prompt, "Next step: {next}");
        }
    }
    if can_save {
        prompt.push_str("\nBefore finishing, call save_workflow_memory (max 400 chars per field; leave unused fields empty). Don't repeat the memory note in your final answer.\n");
    }
    Ok(prompt)
}

fn active_run(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<WorkflowRunId>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT id FROM workflow_runs WHERE session_id = ?1 AND status IN {WORKFLOW_EXECUTING_STATUSES}"),
            [session_id],
            |row| row.get::<_, WorkflowRunId>(0),
        )
        .optional()?)
}

fn succeeded_follow_up_run(
    conn: &Connection,
    session_id: SessionId,
    require_working: bool,
) -> Result<Option<WorkflowRunId>, CoreError> {
    let working = if require_working {
        format!("AND s.state IN {SESSION_WORKING_STATES}")
    } else {
        String::new()
    };
    Ok(conn
        .query_row(
            &format!(
                "SELECT r.id FROM workflow_runs r JOIN sessions s ON s.id = ?1
                 WHERE r.status = 'succeeded' {working}
                 AND EXISTS (SELECT 1 FROM json_each(r.run_json, '$.steps') step JOIN session_items item ON item.session_id = s.id AND item.turn_id = json_extract(step.value, '$.turnId')
                     WHERE json_extract(step.value, '$.sessionId') = ?1 AND json_extract(step.value, '$.status') = 'succeeded'
                     AND json_extract(item.item_json, '$.type') = 'user_message' AND trim(json_extract(item.item_json, '$.text'), char(9) || char(10) || char(13) || ' ') = trim(json_extract(s.task, '$.snapshot.prompt'), char(9) || char(10) || char(13) || ' '))
                 ORDER BY r.queued_at DESC, r.id DESC LIMIT 1"
            ),
            [session_id],
            |row| row.get::<_, WorkflowRunId>(0),
        )
        .optional()?)
}

/// Whether `session_id` belongs to a running workflow task or a follow-up to
/// a succeeded one whose workflow has memory enabled.
pub(crate) fn session_supports_memory(
    conn: &Connection,
    session_id: SessionId,
) -> Result<bool, CoreError> {
    let run_id = match active_run(conn, session_id)? {
        Some(id) => Some(id),
        None => succeeded_follow_up_run(conn, session_id, false)?,
    };
    match run_id {
        Some(id) => Ok(runs::load(conn, id)?.definition.memory_enabled),
        None => Ok(false),
    }
}

impl Core {
    pub(crate) fn delete_workflow_memory(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let run = runs::load(tx, run_id)?;
            let deleted = tx.execute("DELETE FROM workflow_memory WHERE run_id = ?1", [run_id])?;
            if deleted == 0 {
                return Err(CoreError::invalid("Memory not found."));
            }
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    crate::events::EventPayload::WorkflowMemoryDeleted {
                        workflow_id: run.workflow_id,
                        run_id,
                    },
                ),
            )?;
            Ok(ActionOutcome::WorkflowRunUpdated { run: Box::new(run) })
        })
    }

    pub(crate) fn save_workflow_memory(
        &self,
        id: ActionId,
        session_id: SessionId,
        did: &str,
        takeaway: &str,
        learned: &str,
        next_step: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let clean = |value: &str| value.split_whitespace().collect::<Vec<_>>().join(" ");
        let cleaned_did = clean(did);
        validate_memory(did, takeaway, learned, next_step)?;
        self.commit(id, |tx| {
            // A human may continue a successful task in its original session.
            // Match its saved task too, so reusing the session for another task cannot write old memory.
            let run_id = match active_run(tx, session_id)? {
                Some(id) => id,
                None => succeeded_follow_up_run(tx, session_id, true)?.ok_or_else(|| {
                    CoreError::invalid("Only an active workflow task or its follow-up can save memory.")
                })?,
            };
            let run = runs::load(tx, run_id)?;
            if !run.definition.memory_enabled { return Err(CoreError::invalid("Memory is disabled for this workflow.")); }
            let memory = WorkflowMemory { run_id, repository_id: run.repository(), recorded_at: self.now(), did: cleaned_did, takeaway: clean(takeaway), learned: clean(learned), next_step: next_step.map(clean).filter(|value| !value.is_empty()) };
            let _rows = tx.execute("INSERT INTO workflow_memory (run_id, workflow_id, recorded_at, note_json) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(run_id) DO UPDATE SET recorded_at = excluded.recorded_at, note_json = excluded.note_json", params![run.id, run.workflow_id, memory.recorded_at, serde_json::to_string(&memory)?])?;
            let _pruned = tx.execute("DELETE FROM workflow_memory WHERE run_id IN (
                SELECT run_id FROM workflow_memory WHERE workflow_id = ?1
                AND json_extract(note_json, '$.repositoryId') IS ?2
                ORDER BY recorded_at DESC, rowid DESC LIMIT -1 OFFSET ?3
            )", params![run.workflow_id, memory.repository_id, i64::try_from(MEMORY_LIMIT).unwrap_or(i64::MAX)])?;
            Ok(ActionOutcome::WorkflowRunUpdated { run: Box::new(run) })
        })
    }
}
