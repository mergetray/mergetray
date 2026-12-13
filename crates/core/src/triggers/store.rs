//! Trigger records and their deliveries. A delivery is a
//! `receive_external_event` action by one of the trigger's sources; its
//! event, when recorded, carries the body.

use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::{Trigger, TriggerDelivery};
use crate::actions::{ActionOutcome, ActionStatus};
use crate::db::{EVENT_COLUMNS, event_from_row, json_column};
use crate::error::CoreError;
use crate::ids::{EventId, TriggerId};

const COLUMNS: &str = "id, definition_json, created_at, updated_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Trigger> {
    Ok(Trigger {
        id: row.get(0)?,
        definition: json_column(row, 1)?,
        created_at: row.get(2)?,
        updated_at: row.get(3)?,
    })
}

pub(crate) fn insert(conn: &Connection, trigger: &Trigger) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO triggers (id, definition_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
        params![
            trigger.id,
            serde_json::to_string(&trigger.definition)?,
            trigger.created_at,
            trigger.updated_at
        ],
    )?;
    Ok(())
}

pub(crate) fn update(conn: &Connection, trigger: &Trigger) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE triggers SET definition_json = ?2, updated_at = ?3 WHERE id = ?1",
        params![
            trigger.id,
            serde_json::to_string(&trigger.definition)?,
            trigger.updated_at
        ],
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, id: TriggerId) -> Result<(), CoreError> {
    let _rows = conn.execute("DELETE FROM triggers WHERE id = ?1", params![id])?;
    Ok(())
}

pub(crate) fn load(conn: &Connection, id: TriggerId) -> Result<Option<Trigger>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM triggers WHERE id = ?1"),
            params![id],
            from_row,
        )
        .optional()?)
}

pub(crate) fn require(conn: &Connection, id: TriggerId) -> Result<Trigger, CoreError> {
    load(conn, id)?.ok_or_else(|| CoreError::not_found("Trigger", &id))
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<Trigger>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM triggers ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The event already recorded on the trigger for this delivery identity.
pub(crate) fn delivery_event(
    conn: &Connection,
    id: TriggerId,
    external_id: &str,
) -> Result<Option<EventId>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM events WHERE kind = 'external_event_received'
               AND json_extract(payload_json, '$.triggerId') = ?1
               AND json_extract(payload_json, '$.externalId') = ?2",
            params![id, external_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The event already recorded on the trigger for this raw body hash.
/// Checks both `bodyHash` and `externalId` so deliveries whose header was
/// absent (stored as `sha256:...` in `externalId`) are covered too.
pub(crate) fn delivery_event_by_body_hash(
    conn: &Connection,
    id: TriggerId,
    hash: &str,
) -> Result<Option<EventId>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM events WHERE kind = 'external_event_received'
               AND json_extract(payload_json, '$.triggerId') = ?1
               AND (json_extract(payload_json, '$.bodyHash') = ?2
                    OR json_extract(payload_json, '$.externalId') = ?2)",
            params![id, hash],
            |row| row.get(0),
        )
        .optional()?)
}

fn event(conn: &Connection, id: EventId) -> Result<Option<crate::events::Event>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {EVENT_COLUMNS} FROM events WHERE id = ?1"),
            params![id],
            event_from_row,
        )
        .optional()?)
}

pub(crate) fn deliveries(
    conn: &Connection,
    id: TriggerId,
    limit: u32,
) -> Result<Vec<TriggerDelivery>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {} FROM actions WHERE actor_trigger_id = ?1 AND kind = 'receive_external_event'
         ORDER BY started_at DESC, id DESC LIMIT ?2",
        crate::db::ACTION_COLUMNS
    ))?;
    let records = statement
        .query_map(params![id, limit], crate::db::action_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    records
        .into_iter()
        .filter(|record| record.status != ActionStatus::Running)
        .map(|record| {
            let outcome = record
                .outcome
                .map(serde_json::from_value::<ActionOutcome>)
                .transpose()?;
            let mut delivery = TriggerDelivery {
                action_id: record.id,
                received_at: record.started_at,
                status: None,
                detail: record.error,
                external_id: None,
                source_id: record.actor_source_id,
                event: None,
            };
            if let Some(ActionOutcome::ExternalEventReceived {
                status,
                external_id,
                event_id,
                detail,
                ..
            }) = outcome
            {
                delivery.status = Some(status);
                delivery.detail = detail;
                delivery.external_id = external_id;
                if status != super::DeliveryStatus::Duplicate
                    && let Some(event_id) = event_id
                {
                    delivery.event = event(conn, event_id)?;
                }
            }
            Ok(delivery)
        })
        .collect()
}
