//! The one limit on automatic steps, for attached and triggered workflows.
//! Steps a person starts don't count toward it, or wait for it.

use rusqlite::Connection;

use crate::db::WORKFLOW_EXECUTING_STATUSES;
use crate::error::CoreError;

/// How many automatic steps are running, if that's all that can run at once.
pub(super) fn reached(conn: &Connection) -> Result<Option<u32>, CoreError> {
    let (running, limit): (u32, u32) = conn.query_row(
        &format!(
            "SELECT (SELECT count(*) FROM stream_runs WHERE active = 1
                AND json_extract(run_json, '$.state') = 'running'
                AND json_extract(run_json, '$.steps[#-1].automatic') = 1)
             + (SELECT count(*) FROM workflow_runs WHERE status IN {WORKFLOW_EXECUTING_STATUSES}
                AND json_extract(run_json, '$.trigger') IN ('scheduled', 'event')),
             (SELECT automatic_step_limit FROM settings WHERE id = 1)"
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((running >= limit).then_some(running))
}
