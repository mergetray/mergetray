//! Source records: the definition a person edits; the secret, which never
//! leaves the core; and, for a polled source, the cursor and poll status
//! the core observes. Each in its own columns.

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::{PollStatus, TriggerSource};
use crate::db::json_column;
use crate::error::CoreError;
use crate::ids::{TriggerId, TriggerSourceId};
use crate::time::Timestamp;

const COLUMNS: &str = "id, trigger_id, definition_json, enabled, cursor, last_polled_at, \
     last_delivered, last_error, failures, next_poll_at, created_at, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<TriggerSource> {
    let next_poll_at: Option<Timestamp> = row.get(9)?;
    let poll = match next_poll_at {
        Some(next_poll_at) => Some(PollStatus {
            cursor: row.get(4)?,
            last_polled_at: row.get(5)?,
            last_delivered: row.get(6)?,
            last_error: row.get(7)?,
            failures: row.get(8)?,
            next_poll_at,
        }),
        None => None,
    };
    Ok(TriggerSource {
        id: row.get(0)?,
        trigger_id: row.get(1)?,
        definition: json_column(row, 2)?,
        enabled: row.get(3)?,
        poll,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

pub(crate) fn insert(
    conn: &Connection,
    source: &TriggerSource,
    secret: Option<&str>,
) -> Result<(), CoreError> {
    let poll = poll_columns(source);
    let _rows = conn.execute(
        &format!(
            "INSERT INTO trigger_sources ({COLUMNS}, secret)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"
        ),
        params![
            source.id,
            source.trigger_id,
            serde_json::to_string(&source.definition)?,
            source.enabled,
            poll.cursor,
            poll.last_polled_at,
            poll.last_delivered,
            poll.last_error,
            poll.failures,
            poll.next_poll_at,
            source.created_at,
            source.updated_at,
            secret
        ],
    )?;
    Ok(())
}

/// Saves a person's change: definition, enabled, and the poll status it
/// resets. `None` keeps the secret.
pub(crate) fn update(
    conn: &Connection,
    source: &TriggerSource,
    secret: Option<&str>,
) -> Result<(), CoreError> {
    let poll = poll_columns(source);
    let _rows = conn.execute(
        "UPDATE trigger_sources SET definition_json = ?2, enabled = ?3, cursor = ?4,
             last_polled_at = ?5, last_delivered = ?6, last_error = ?7, failures = ?8,
             next_poll_at = ?9, updated_at = ?10, secret = coalesce(?11, secret)
         WHERE id = ?1",
        params![
            source.id,
            serde_json::to_string(&source.definition)?,
            source.enabled,
            poll.cursor,
            poll.last_polled_at,
            poll.last_delivered,
            poll.last_error,
            poll.failures,
            poll.next_poll_at,
            source.updated_at,
            secret
        ],
    )?;
    Ok(())
}

/// The poll columns of a source as stored: a source that is not polled has
/// them empty.
struct PollColumns {
    cursor: Option<Timestamp>,
    last_polled_at: Option<Timestamp>,
    last_delivered: u32,
    last_error: Option<String>,
    failures: u32,
    next_poll_at: Option<Timestamp>,
}

fn poll_columns(source: &TriggerSource) -> PollColumns {
    let poll = source.poll.as_ref();
    PollColumns {
        cursor: poll.and_then(|poll| poll.cursor),
        last_polled_at: poll.and_then(|poll| poll.last_polled_at),
        last_delivered: poll.map_or(0, |poll| poll.last_delivered),
        last_error: poll.and_then(|poll| poll.last_error.clone()),
        failures: poll.map_or(0, |poll| poll.failures),
        next_poll_at: poll.map(|poll| poll.next_poll_at),
    }
}

/// Records a poll, unless a person changed the source since it was read
/// (`seen` is its `updated_at` then): their change decides the cursor.
pub(crate) fn record_poll(
    conn: &Connection,
    id: TriggerSourceId,
    seen: Timestamp,
    status: &PollStatus,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE trigger_sources SET cursor = ?3, last_polled_at = ?4, last_delivered = ?5,
             last_error = ?6, failures = ?7, next_poll_at = ?8
         WHERE id = ?1 AND updated_at = ?2",
        params![
            id,
            seen,
            status.cursor,
            status.last_polled_at,
            status.last_delivered,
            status.last_error,
            status.failures,
            status.next_poll_at
        ],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: TriggerSourceId) -> Result<(), CoreError> {
    let _rows = conn.execute("DELETE FROM trigger_sources WHERE id = ?1", params![id])?;
    Ok(())
}

pub(crate) fn load(
    conn: &Connection,
    id: TriggerSourceId,
) -> Result<Option<TriggerSource>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM trigger_sources WHERE id = ?1"),
            params![id],
            from_row,
        )
        .optional()?)
}

pub(crate) fn require(conn: &Connection, id: TriggerSourceId) -> Result<TriggerSource, CoreError> {
    load(conn, id)?.ok_or_else(|| CoreError::not_found("Source", &id))
}

pub(crate) fn require_with_secret(
    conn: &Connection,
    id: TriggerSourceId,
) -> Result<(TriggerSource, Option<String>), CoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS}, secret FROM trigger_sources WHERE id = ?1"),
        params![id],
        |row| Ok((from_row(row)?, row.get("secret")?)),
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Source", &id))
}

/// A trigger's sources, oldest first.
pub(crate) fn for_trigger(
    conn: &Connection,
    trigger_id: TriggerId,
) -> Result<Vec<TriggerSource>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM trigger_sources WHERE trigger_id = ?1 ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map(params![trigger_id], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Whether this source already delivered the item and the trigger
/// rejected it (too large), so it isn't sent again on every poll.
pub(crate) fn rejected_before(
    conn: &Connection,
    id: TriggerSourceId,
    external_id: &str,
) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM actions WHERE actor_source_id = ?1 AND kind = 'receive_external_event'
               AND status = 'succeeded' AND json_extract(outcome_json, '$.status') = 'rejected'
               AND json_extract(arguments_json, '$.externalId') = ?2
             LIMIT 1",
            params![id, external_id],
            |_row| Ok(()),
        )
        .optional()?
        .is_some())
}

/// Enabled polled sources due a poll at `now`, soonest first.
pub(crate) fn due(conn: &Connection, now: Timestamp) -> Result<Vec<TriggerSource>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM trigger_sources
         WHERE enabled = 1 AND next_poll_at IS NOT NULL AND next_poll_at <= ?1
         ORDER BY next_poll_at, id"
    ))?;
    Ok(statement
        .query_map(params![now], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}
