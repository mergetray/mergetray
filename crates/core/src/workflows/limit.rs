//! The one limit on automatic steps, for attached and triggered workflows.
//! Steps a person starts don't count toward it, or wait for it.

use rusqlite::Connection;

use crate::db::WORKFLOW_EXECUTING_STATUSES;
use crate::error::CoreError;

/// How many automatic steps are running, if that's all that can run at once.
pub(super) fn reached(conn: &Connection) -> Result<Option<u32>, CoreError> {
    let stream_running: u32 = conn.query_row(
        "SELECT count(*) FROM stream_runs WHERE active = 1
            AND json_extract(run_json, '$.state') = 'running'
            AND json_extract(run_json, '$.steps[#-1].automatic') = 1",
        [],
        |row| row.get(0),
    )?;
    reached_with_stream_running(conn, stream_running)
}

/// Same as [`reached`], reusing an already-counted number of running automatic
/// stream-run steps so callers that loaded active runs avoid rescanning `stream_runs`.
pub(super) fn reached_with_stream_running(
    conn: &Connection,
    stream_running: u32,
) -> Result<Option<u32>, CoreError> {
    let (workflow_running, limit): (u32, u32) = conn.query_row(
        &format!(
            "SELECT (SELECT count(*) FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES}
                AND json_extract(run_json, '$.trigger') IN ('scheduled', 'event')),
             (SELECT automatic_step_limit FROM settings WHERE id = 1)"
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let running = stream_running.saturating_add(workflow_running);
    Ok((running >= limit).then_some(running))
}
