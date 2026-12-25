//! Exact read acknowledgments. Reading does not accept work or settle requests.
use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::db;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, EventId, SessionId, StreamId};
#[cfg(test)]
use crate::pulls::PullRequestChange;
use crate::service::Core;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ReadSource {
    SessionOutput {
        session_id: SessionId,
        turn_id: String,
    },
    PullRequestUpdate {
        event_id: EventId,
    },
}

/// Sources remain addressable after reading, ending a session, or completing work.
pub(crate) fn sources(
    conn: &Connection,
    stream: StreamId,
    unread_only: bool,
) -> Result<Vec<ReadSource>, CoreError> {
    Ok(sources_by_stream(conn, Some(&[stream]), unread_only)?
        .remove(&stream)
        .unwrap_or_default())
}

/// All and unread `SessionOutput` sources for one session, in history order,
/// without scanning other sessions or pull request events.
pub(crate) fn session_sources(
    conn: &Connection,
    stream_id: StreamId,
    session_id: SessionId,
) -> Result<(Vec<ReadSource>, Vec<ReadSource>), CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT t.turn_id,
                EXISTS (SELECT 1 FROM read_marks m WHERE m.stream_id = s.stream_id
                    AND m.source = json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id))
         FROM session_turns t
         JOIN sessions s ON s.id = t.session_id
         WHERE t.session_id = ?1 AND s.stream_id = ?2 AND t.status != 'in_progress'
           AND EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = t.session_id AND i.turn_id = t.turn_id
               AND json_extract(i.item_json, '$.type') = 'agent_message'
               AND json_extract(i.item_json, '$.finalAnswer') = 1
               AND NOT {WORKFLOW_OWNED_TURN_SQL})
         ORDER BY t.completed_at, t.rowid"
    ))?;
    let mut all = Vec::new();
    let mut unread = Vec::new();
    for row in statement.query_map(params![session_id, stream_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
    })? {
        let (turn_id, read) = row?;
        let source = ReadSource::SessionOutput {
            session_id,
            turn_id,
        };
        if !read {
            unread.push(source.clone());
        }
        all.push(source);
    }
    Ok((all, unread))
}

/// SQL predicate matching turns still owned by a workflow run (in flight,
/// non-succeeded, awaiting/dismissed workflow-result review, or on a Done
/// stream). A succeeded routine that left its stream open without requesting
/// workflow-result review hands its session output back to normal reading.
pub(crate) const WORKFLOW_OWNED_TURN_SQL: &str = "EXISTS (SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
    CROSS JOIN workflow_runs wr ON wr.id = step.run_id
    CROSS JOIN streams st ON st.id = s.stream_id
    WHERE step.stream_id = s.stream_id AND step.session_id = i.session_id AND step.turn_id = i.turn_id
    AND (wr.status != 'succeeded'
         OR json_extract(wr.run_json, '$.needsAttention') = 1
         OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
         OR st.attention = 'done'))";

/// Each stream's sources, in one query per kind of source rather than per
/// stream, for every stream or only `streams`. Streams without any are absent.
/// Exclude read sources in SQLite before loading and decoding their history.
pub(crate) fn sources_by_stream(
    conn: &Connection,
    streams: Option<&[StreamId]>,
    unread_only: bool,
) -> Result<HashMap<StreamId, Vec<ReadSource>>, CoreError> {
    let scope = streams.map(serde_json::to_string).transpose()?;
    let only = |column: &str| {
        scope.as_ref().map_or_else(String::new, |_scope| {
            format!("AND {column} IN (SELECT value FROM json_each(?1))")
        })
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT s.stream_id, t.session_id, t.turn_id FROM session_turns t JOIN sessions s ON s.id = t.session_id
         WHERE t.status != 'in_progress' {}
         AND (?2 = 0 OR NOT EXISTS (SELECT 1 FROM read_marks m WHERE m.stream_id = s.stream_id
           AND m.source = json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)))
         AND EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = t.session_id AND i.turn_id = t.turn_id
           AND json_extract(i.item_json, '$.type') = 'agent_message' AND json_extract(i.item_json, '$.finalAnswer') = 1
           AND NOT {WORKFLOW_OWNED_TURN_SQL})
         ORDER BY t.completed_at, t.rowid",
        only("s.stream_id")
    ))?;
    let mut sources: HashMap<StreamId, Vec<ReadSource>> = HashMap::new();
    for row in statement.query_map(params![scope, unread_only], |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            ReadSource::SessionOutput {
                session_id: row.get(1)?,
                turn_id: row.get(2)?,
            },
        ))
    })? {
        let (stream, source) = row?;
        sources.entry(stream).or_default().push(source);
    }
    // Literal `is_read = 0` allows SQLite to serve the hot unscoped unread pass
    // directly from the partial covering index `pull_request_read_sources_unread`.
    let sql = match (scope.is_some(), unread_only) {
        (false, true) => {
            "SELECT stream_id, event_id FROM pull_request_read_sources
             WHERE is_read = 0
             ORDER BY recorded_sequence"
        }
        (false, false) => {
            "SELECT stream_id, event_id FROM pull_request_read_sources
             ORDER BY recorded_sequence"
        }
        (true, true) => {
            "SELECT stream_id, event_id FROM pull_request_read_sources
             WHERE stream_id IN (SELECT value FROM json_each(?1)) AND is_read = 0
             ORDER BY recorded_sequence"
        }
        (true, false) => {
            "SELECT stream_id, event_id FROM pull_request_read_sources
             WHERE stream_id IN (SELECT value FROM json_each(?1))
             ORDER BY recorded_sequence"
        }
    };
    let mut statement = conn.prepare_cached(sql)?;
    for row in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            ReadSource::PullRequestUpdate {
                event_id: row.get(1)?,
            },
        ))
    })? {
        let (stream, source) = row?;
        sources.entry(stream).or_default().push(source);
    }
    Ok(sources)
}

#[cfg(test)]
pub(crate) fn meaningful_change(change: &PullRequestChange) -> bool {
    matches!(
        change,
        PullRequestChange::Merged
            | PullRequestChange::MergeQueueRejected { .. }
            | PullRequestChange::Closed
            | PullRequestChange::Reopened
            | PullRequestChange::ViewerMentioned
            | PullRequestChange::ViewerReviewRequested
            | PullRequestChange::Approved { .. }
            | PullRequestChange::ChangesRequested { .. }
            | PullRequestChange::ChecksFailed { .. }
            | PullRequestChange::ChecksSettled
            | PullRequestChange::ChecksPassed
            | PullRequestChange::ReviewUpdated
    )
}

fn is_read(conn: &Connection, stream: StreamId, source: &ReadSource) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM read_marks WHERE stream_id = ?1 AND source = ?2)",
        params![stream, serde_json::to_string(source)?],
        |row| row.get(0),
    )?)
}

fn mark(
    conn: &Connection,
    stream: StreamId,
    source: &ReadSource,
    read: bool,
) -> Result<(), CoreError> {
    let sql = if read {
        "INSERT OR IGNORE INTO read_marks (stream_id, source) VALUES (?1, ?2)"
    } else {
        "DELETE FROM read_marks WHERE stream_id = ?1 AND source = ?2"
    };
    let _rows = conn.execute(sql, params![stream, serde_json::to_string(source)?])?;
    Ok(())
}

impl Core {
    pub(crate) fn set_sources_read(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sources: &[ReadSource],
        read: bool,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            // Opening a stream acknowledges a batch; validate each source once.
            let available: HashSet<_> = self::sources(tx, stream_id, false)?.into_iter().collect();
            for source in sources {
                if !available.contains(source) {
                    return Err(CoreError::invalid(
                        "This read source does not belong to the stream or has not finished.",
                    ));
                }
            }
            let mut changed = Vec::new();
            for source in sources {
                if is_read(tx, stream_id, source)? != read {
                    mark(tx, stream_id, source, read)?;
                    changed.push(source.clone());
                }
            }
            let updated = u32::try_from(changed.len()).unwrap_or(u32::MAX);
            if !changed.is_empty() {
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::SourcesReadChanged {
                            sources: changed,
                            read,
                        },
                    ),
                )?;
            }
            Ok(ActionOutcome::SourcesReadChanged { stream, updated })
        })
    }
}
