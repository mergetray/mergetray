//! SQLite access for sessions, turns, transcript items, and approvals.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::Value;

use super::{
    Approval, ApprovalDecision, ApprovalKind, ApprovalRequest, ApprovalStatus, Session,
    SessionItem, SessionItemRecord, SessionState, SessionTurn, TurnStatus, UserInputQuestion,
};
use crate::db::{self, SESSION_WORKING_STATES};
use crate::error::CoreError;
use crate::ids::{ApprovalId, EnvironmentId, SessionId, StreamId};
use crate::time::Timestamp;

pub(crate) const SESSION_COLUMNS: &str = "id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, \
     state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort, reviewed_turn_id, ended_at, task, execution_policy, approval_level";

pub(crate) fn session_from_row(row: &Row<'_>) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        environment_id: row.get(2)?,
        provider: row.get(3)?,
        provider_thread_id: row.get(4)?,
        title: row.get(5)?,
        brief: row.get(6)?,
        state: row.get(7)?,
        state_detail: row.get(8)?,
        current_turn_id: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        model: row.get(12)?,
        reasoning_effort: row.get(13)?,
        reviewed_turn_id: row.get(14)?,
        ended_at: row.get(15)?,
        task: db::optional_json_column(row, 16)?,
        execution_policy: db::json_column(row, 17)?,
        approval_level: db::optional_json_column(row, 18)?,
    })
}

pub(crate) fn insert_session(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    let _rows = conn.execute(
        &format!("INSERT INTO sessions ({SESSION_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)"),
        params![
            session.id,
            session.stream_id,
            session.environment_id,
            session.provider,
            session.provider_thread_id,
            session.title,
            session.brief,
            session.state,
            session.state_detail,
            session.current_turn_id,
            session.created_at,
            session.updated_at,
            session.model,
            session.reasoning_effort,
            session.reviewed_turn_id,
            session.ended_at,
            session
                .task
                .as_ref()
                .map(|task| serde_json::to_string(&task))
                .transpose()?,
            serde_json::to_string(&session.execution_policy)?,
            session.approval_level.map(|level| serde_json::to_string(&level)).transpose()?,
        ],
    )?;
    super::results::insert(conn, session)?;
    Ok(())
}

/// Marks a session Plan started. One it only continued isn't marked, so a
/// person's own chat keeps building normally.
pub(crate) fn mark_planning_session(
    conn: &Connection,
    session_id: SessionId,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT OR IGNORE INTO planning_sessions (session_id) VALUES (?1)",
        [session_id],
    )?;
    Ok(())
}

/// Whether Plan started this session.
pub(crate) fn is_planning_session(
    conn: &Connection,
    session_id: SessionId,
) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM planning_sessions WHERE session_id = ?1)",
        [session_id],
        |row| row.get(0),
    )?)
}

/// Records a person's review and end marks.
pub(crate) fn save_session_marks(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE sessions SET reviewed_turn_id = ?2, ended_at = ?3, updated_at = ?4 WHERE id = ?1",
        params![
            session.id,
            session.reviewed_turn_id,
            session.ended_at,
            session.updated_at
        ],
    )?;
    Ok(())
}

/// Records a session's title.
pub(crate) fn save_session_title(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE sessions SET title = ?2 WHERE id = ?1",
        params![session.id, session.title],
    )?;
    Ok(())
}

const LATEST_FINISHED_TURN_SQL: &str =
    "SELECT turn_id FROM session_turns WHERE session_id = ?1 AND status != 'in_progress'
     ORDER BY status = 'completed' DESC, completed_at DESC, rowid DESC LIMIT 1";

/// The turn a review covers: the latest completed one, so an interrupted
/// follow-up does not undo the mark; any finished turn when none completed.
pub(crate) fn latest_finished_turn(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<String>, CoreError> {
    Ok(conn
        .prepare_cached(LATEST_FINISHED_TURN_SQL)?
        .query_row(params![session_id], |row| row.get(0))
        .optional()?)
}

pub(crate) fn turn_count(conn: &Connection, session_id: SessionId) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM session_turns WHERE session_id = ?1",
        params![session_id],
        |row| row.get(0),
    )?)
}

/// Records the model and effort a session runs with. `None` leaves a value as is.
pub(crate) fn save_session_model(
    conn: &Connection,
    id: SessionId,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE sessions SET model = COALESCE(?2, model), reasoning_effort = COALESCE(?3, reasoning_effort)
         WHERE id = ?1",
        params![id, model, effort],
    )?;
    Ok(())
}

pub(crate) fn save_approval_level(
    conn: &Connection,
    id: SessionId,
    level: Option<super::ApprovalLevel>,
) -> Result<(), CoreError> {
    if let Some(level) = level {
        let _rows = conn.execute(
            "UPDATE sessions SET approval_level = ?2 WHERE id = ?1",
            params![id, serde_json::to_string(&level)?],
        )?;
    }
    Ok(())
}

/// Persists a session's provider conversation id.
pub(crate) fn save_session_identity(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE sessions SET provider_thread_id = ?2 WHERE id = ?1",
        params![session.id, session.provider_thread_id],
    )?;
    Ok(())
}

/// Persists a session's state, detail, and current turn.
pub(crate) fn save_session_state(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE sessions SET state = ?2, state_detail = ?3, current_turn_id = ?4, updated_at = ?5 WHERE id = ?1",
        params![
            session.id,
            session.state,
            session.state_detail,
            session.current_turn_id,
            session.updated_at
        ],
    )?;
    if !session.state.is_active() {
        super::results::unsuccessful(
            conn,
            session.id,
            session
                .state_detail
                .as_deref()
                .unwrap_or("The task turn did not produce a successful result."),
        )?;
    }
    if session.state == SessionState::Interrupted {
        let _cancelled = super::watches::cancel(
            conn,
            session,
            "The session was interrupted.",
            None,
            session.updated_at,
        )?;
    }
    crate::code_reviews::settle(conn, session)?;
    crate::workflows::attached::settle_for_session(
        conn,
        session.id,
        session.state,
        session.state_detail.as_deref(),
        session.updated_at,
    )?;
    // An automation run that used this session follows it.
    crate::workflows::runs::settle_for_session(
        conn,
        session.id,
        session.state,
        session.state_detail.as_deref(),
        session.updated_at,
    )
}

pub(crate) fn load_session(conn: &Connection, id: SessionId) -> Result<Option<Session>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE id = ?1"),
            params![id],
            session_from_row,
        )
        .optional()?)
}

pub(crate) fn require_session(conn: &Connection, id: SessionId) -> Result<Session, CoreError> {
    load_session(conn, id)?.ok_or_else(|| CoreError::not_found("Session", &id))
}

pub(crate) fn session_by_thread(
    conn: &Connection,
    thread_id: &str,
) -> Result<Option<Session>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM sessions WHERE provider_thread_id = ?1"),
            params![thread_id],
            session_from_row,
        )
        .optional()?)
}

/// A session other than `except` that may be changing this environment right now.
pub(crate) fn active_session_in_environment(
    conn: &Connection,
    environment_id: EnvironmentId,
    except: Option<SessionId>,
) -> Result<Option<Session>, CoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {SESSION_COLUMNS} FROM sessions
                 WHERE environment_id = ?1
                   AND state IN {SESSION_WORKING_STATES}
                   AND (?2 IS NULL OR id != ?2)
                 ORDER BY updated_at DESC LIMIT 1"
            ),
            params![environment_id, except],
            session_from_row,
        )
        .optional()?)
}

pub(crate) fn sessions_for_stream(
    conn: &Connection,
    stream_id: StreamId,
    limit: u32,
) -> Result<Vec<Session>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {SESSION_COLUMNS} FROM sessions WHERE stream_id = ?1 ORDER BY created_at DESC, id DESC LIMIT ?2"
    ))?;
    Ok(statement
        .query_map(params![stream_id, limit], session_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Sessions left active by a previous run: they can't still be working.
pub(crate) fn interrupt_active_sessions(
    conn: &Connection,
    now: Timestamp,
    detail: &str,
) -> Result<usize, CoreError> {
    let _results = conn.execute(
        "UPDATE task_results SET status = 'unsuccessful', error = ?1 WHERE status = 'pending'",
        params![detail],
    )?;
    let _expired = conn.execute(
        "UPDATE approvals SET status = 'expired', resolved_at = ?1 WHERE status = 'pending'",
        params![now],
    )?;
    let _turns = conn.execute(
        "UPDATE session_turns SET status = 'interrupted', completed_at = ?1 WHERE status = 'in_progress'",
        params![now],
    )?;
    let interrupted = conn.execute(
        &format!("UPDATE sessions SET state = 'interrupted', state_detail = ?2, current_turn_id = NULL, updated_at = ?1
         WHERE state IN {SESSION_WORKING_STATES}"),
        params![now, detail],
    )?;
    let mut statement =
        conn.prepare("SELECT DISTINCT session_id FROM code_reviews WHERE finished_at IS NULL")?;
    let reviews = statement
        .query_map([], |row| row.get::<_, SessionId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for session_id in reviews {
        crate::code_reviews::settle(conn, &require_session(conn, session_id)?)?;
    }
    let mut statement = conn.prepare(
        "SELECT w.session_id FROM session_event_watches w JOIN sessions s ON s.id = w.session_id
         WHERE w.status = 'armed' AND s.state = 'interrupted'",
    )?;
    let watching = statement
        .query_map([], |row| row.get::<_, SessionId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for session_id in watching {
        let session = require_session(conn, session_id)?;
        let _cancelled = super::watches::cancel(conn, &session, detail, None, now)?;
    }
    Ok(interrupted)
}

// ---- turns -------------------------------------------------------------------

pub(crate) fn record_turn_started(
    conn: &Connection,
    session_id: SessionId,
    turn_id: &str,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let rows = conn.execute(
        "INSERT OR IGNORE INTO session_turns (session_id, turn_id, status, started_at) VALUES (?1, ?2, ?3, ?4)",
        params![session_id, turn_id, TurnStatus::InProgress, now],
    )?;
    if rows > 0 {
        let _bound = conn.execute("UPDATE code_reviews SET turn_id = ?2 WHERE session_id = ?1 AND turn_id IS NULL AND finished_at IS NULL", params![session_id, turn_id])?;
    }
    Ok(rows > 0)
}

/// Records a turn's end. Returns `false` if it had already been recorded.
pub(crate) fn record_turn_finished(
    conn: &Connection,
    session_id: SessionId,
    turn_id: &str,
    status: TurnStatus,
    error: Option<&str>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let _inserted = record_turn_started(conn, session_id, turn_id, now)?;
    let rows = conn.execute(
        "UPDATE session_turns SET status = ?3, error = ?4, completed_at = ?5
         WHERE session_id = ?1 AND turn_id = ?2 AND status = 'in_progress'",
        params![session_id, turn_id, status, error, now],
    )?;
    Ok(rows > 0)
}

pub(crate) fn latest_turn(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT turn_id FROM session_turns WHERE session_id = ?1 ORDER BY rowid DESC LIMIT 1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn turns_for_session(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Vec<SessionTurn>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT turn_id, status, error, started_at, completed_at FROM session_turns
         WHERE session_id = ?1 ORDER BY started_at, turn_id",
    )?;
    Ok(statement
        .query_map(params![session_id], |row| {
            Ok(SessionTurn {
                turn_id: row.get(0)?,
                status: row.get(1)?,
                error: row.get(2)?,
                started_at: row.get(3)?,
                completed_at: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

// ---- items -------------------------------------------------------------------

pub(crate) fn upsert_item(
    conn: &Connection,
    session_id: SessionId,
    record: &SessionItemRecord,
) -> Result<(), CoreError> {
    // A spoken turn's note is for the agent; only the person's words are kept.
    let stripped = if let SessionItem::UserMessage { text } = &record.item {
        let words = crate::voice::note::strip(text);
        (words.len() != text.len()).then(|| SessionItem::UserMessage {
            text: words.into_owned(),
        })
    } else {
        None
    };
    let item = stripped.as_ref().unwrap_or(&record.item);
    let _rows = conn.execute(
        "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at, image_data_url)
         VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(seq), 0) + 1 FROM session_items WHERE session_id = ?1), ?4, ?5, ?6)
         ON CONFLICT (session_id, item_id) DO UPDATE SET item_json = excluded.item_json,
             completed_at = excluded.completed_at, image_data_url = excluded.image_data_url",
        params![
            session_id,
            record.item_id,
            record.turn_id,
            serde_json::to_string(item)?,
            record.completed_at,
            if let SessionItem::ToolImage { data_url, .. } = item {
                Some(data_url)
            } else {
                None
            }
        ],
    )?;
    Ok(())
}

pub(crate) fn items_for_session(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Vec<SessionItemRecord>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT item_id, turn_id, item_json, completed_at FROM session_items WHERE session_id = ?1 ORDER BY seq",
    )?;
    Ok(statement
        .query_map(params![session_id], |row| {
            Ok(SessionItemRecord {
                item_id: row.get(0)?,
                turn_id: row.get(1)?,
                item: db::json_column(row, 2)?,
                completed_at: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The session's latest `limit` items, newest first.
pub(crate) fn recent_items(
    conn: &Connection,
    session_id: SessionId,
    limit: u32,
) -> Result<Vec<SessionItem>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT item_json FROM session_items WHERE session_id = ?1 ORDER BY seq DESC LIMIT ?2",
    )?;
    Ok(statement
        .query_map(params![session_id, limit], |row| db::json_column(row, 0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// How many of the session's newest items to look through for what its agent
/// is doing. Bounds the read whatever the turn holds.
pub(crate) const DESCRIBABLE_SCAN: u32 = 32;

/// The inner query reads only the session's newest `?3` rows through the
/// `(session_id, seq)` index; filtering there instead would walk back through
/// the session's whole history whenever the turn has fewer matches. The outer
/// one keeps the turn's items that can say what the agent is doing: prompts,
/// warnings, diffs, images and tool lookups never do
/// (`design_progress::status_line`).
const DESCRIBABLE_TURN_ITEMS_SQL: &str = r"SELECT item_json FROM (
         SELECT seq, turn_id, item_json FROM session_items INDEXED BY session_items_order
         WHERE session_id = ?1 ORDER BY seq DESC LIMIT ?3)
     WHERE turn_id = ?2
       AND json_extract(item_json, '$.type')
           NOT IN ('user_message', 'warning', 'turn_diff', 'tool_image')
       AND NOT (json_extract(item_json, '$.type') = 'tool_call'
                AND (lower(json_extract(item_json, '$.name')) LIKE '%toolsearch'
                     OR lower(json_extract(item_json, '$.name')) LIKE '%tool\_search' ESCAPE '\'))
     ORDER BY seq DESC LIMIT ?4";

/// The turn's newest `limit` items that can say what its agent is doing,
/// among the session's newest [`DESCRIBABLE_SCAN`], newest first. A turn that
/// opens with many tool lookups still finds what the agent did before them.
pub(crate) fn describable_turn_items(
    conn: &Connection,
    session_id: SessionId,
    turn_id: &str,
    limit: u32,
) -> Result<Vec<SessionItem>, CoreError> {
    let mut statement = conn.prepare_cached(DESCRIBABLE_TURN_ITEMS_SQL)?;
    Ok(statement
        .query_map(
            params![session_id, turn_id, DESCRIBABLE_SCAN, limit],
            |row| db::json_column(row, 0),
        )?
        .collect::<Result<Vec<_>, _>>()?)
}

// ---- approvals ---------------------------------------------------------------

pub(crate) struct NewApproval<'a> {
    pub id: ApprovalId,
    pub session_id: SessionId,
    pub turn_id: &'a str,
    pub kind: ApprovalKind,
    pub rpc_request_id: &'a Value,
    pub connection_generation: u64,
    pub request: &'a Value,
    pub created_at: Timestamp,
}

pub(crate) fn insert_approval(
    conn: &Connection,
    approval: &NewApproval<'_>,
) -> Result<(), CoreError> {
    let generation = i64::try_from(approval.connection_generation)
        .map_err(|_overflow| CoreError::invalid("connection generation out of range"))?;
    let _rows = conn.execute(
        "INSERT INTO approvals (id, session_id, turn_id, kind, rpc_request_id, connection_generation, request_json, status, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
        params![
            approval.id,
            approval.session_id,
            approval.turn_id,
            approval.kind,
            serde_json::to_string(approval.rpc_request_id)?,
            generation,
            serde_json::to_string(approval.request)?,
            approval.created_at
        ],
    )?;
    Ok(())
}

/// An approval with the raw data needed to answer the provider.
pub(crate) struct StoredApproval {
    pub approval: Approval,
    pub rpc_request_id: Value,
    pub connection_generation: u64,
    pub request: Value,
}

const APPROVAL_COLUMNS: &str = "id, session_id, turn_id, kind, rpc_request_id, connection_generation, request_json, \
     status, decision, created_at, resolved_at";

fn approval_from_row(row: &Row<'_>) -> rusqlite::Result<StoredApproval> {
    let kind: ApprovalKind = row.get(3)?;
    let request: Value = db::json_column(row, 6)?;
    let generation: i64 = row.get(5)?;
    let decision: Option<ApprovalDecision> = row.get(8)?;
    Ok(StoredApproval {
        approval: Approval {
            id: row.get(0)?,
            session_id: row.get(1)?,
            turn_id: row.get(2)?,
            kind,
            status: row.get(7)?,
            decision,
            request: describe_request(&request, kind)?,
            created_at: row.get(9)?,
            resolved_at: row.get(10)?,
        },
        rpc_request_id: db::json_column(row, 4)?,
        connection_generation: u64::try_from(generation)
            .map_err(|_error| rusqlite::Error::IntegralValueOutOfRange(5, generation))?,
        request,
    })
}

fn describe_request(request: &Value, kind: ApprovalKind) -> rusqlite::Result<ApprovalRequest> {
    let text = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    };
    let questions = if kind == ApprovalKind::Question {
        serde_json::from_value::<Vec<UserInputQuestion>>(
            request.get("questions").cloned().unwrap_or(Value::Null),
        )
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(6, Type::Text, Box::new(error))
        })?
    } else {
        Vec::new()
    };
    Ok(ApprovalRequest {
        item_id: text("itemId").unwrap_or_default(),
        command: text("command"),
        cwd: text("cwd"),
        reason: text("reason"),
        permissions: request
            .get("permissions")
            .cloned()
            .filter(|value| !value.is_null()),
        questions,
        configuration: (kind == ApprovalKind::WorkflowChange)
            .then(|| request.get("configuration").cloned())
            .flatten(),
        path: (kind == ApprovalKind::ContextImage)
            .then(|| text("path"))
            .flatten(),
        copied_path: (kind == ApprovalKind::ContextImage)
            .then(|| text("copiedPath"))
            .flatten(),
    })
}

pub(crate) fn load_approval(
    conn: &Connection,
    id: ApprovalId,
) -> Result<Option<StoredApproval>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {APPROVAL_COLUMNS} FROM approvals WHERE id = ?1"),
            params![id],
            approval_from_row,
        )
        .optional()?)
}

pub(crate) fn approvals_for_session(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Vec<Approval>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {APPROVAL_COLUMNS} FROM approvals WHERE session_id = ?1 ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map(params![session_id], approval_from_row)?
        .map(|row| row.map(|stored| stored.approval))
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn pending_approvals(
    conn: &Connection,
) -> Result<Vec<(StreamId, String, Approval)>, CoreError> {
    let columns = APPROVAL_COLUMNS
        .split(", ")
        .map(|column| format!("a.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    // Each approval is listed under its session's stream, except that the
    // Oracle's context-image requests are listed under the stream they copy
    // into. The Oracle's other approvals stay hidden.
    let mut statement = conn.prepare(&format!(
        "SELECT {columns}, target.id, target.title
         FROM approvals a
         JOIN sessions s ON s.id = a.session_id
         JOIN streams st ON st.id = s.stream_id
         JOIN streams target ON target.id = CASE
             WHEN st.origin = 'oracle' AND a.kind = 'context_image'
                 THEN json_extract(a.rpc_request_id, '$.streamId')
             ELSE s.stream_id
         END
         WHERE a.status = 'pending' AND target.origin != 'oracle'
         ORDER BY a.created_at ASC, a.id ASC"
    ))?;
    Ok(statement
        .query_map([], |row| {
            let stored = approval_from_row(row)?;
            Ok((
                row.get::<_, StreamId>(11)?,
                row.get::<_, String>(12)?,
                stored.approval,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn pending_approval_count(
    conn: &Connection,
    session_id: SessionId,
) -> Result<u32, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT COUNT(*) FROM approvals WHERE session_id = ?1 AND status = 'pending'",
        )?
        .query_row(params![session_id], |row| row.get(0))?)
}

/// Whether the person already approved a matching request for the rest of this session.
pub(crate) fn session_has_approval_key(
    conn: &Connection,
    session_id: SessionId,
    key: &str,
) -> Result<bool, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM approvals \
             WHERE session_id = ?1 \
               AND status = 'accepted' \
               AND decision = 'accept_for_session' \
               AND json_extract(request_json, '$.sessionApprovalKey') = ?2 \
             LIMIT 1",
        )?
        .query_row(params![session_id, key], |_| Ok(()))
        .optional()?
        .is_some())
}

/// The pending approval for a provider request id on a given connection.
pub(crate) fn pending_approval_by_request(
    conn: &Connection,
    session_id: SessionId,
    generation: u64,
    rpc_request_id: &Value,
) -> Result<Option<ApprovalId>, CoreError> {
    let generation = i64::try_from(generation)
        .map_err(|_overflow| CoreError::invalid("connection generation out of range"))?;
    Ok(conn
        .query_row(
            "SELECT id FROM approvals WHERE session_id = ?1 AND connection_generation = ?2 AND rpc_request_id = ?3 AND status = 'pending'",
            params![session_id, generation, serde_json::to_string(rpc_request_id)?],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn resolve_approval(
    conn: &Connection,
    id: ApprovalId,
    status: ApprovalStatus,
    decision: Option<ApprovalDecision>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let rows = conn.execute(
        "UPDATE approvals SET status = ?2, decision = ?3, resolved_at = ?4 WHERE id = ?1 AND status = 'pending'",
        params![id, status, decision, now],
    )?;
    Ok(rows > 0)
}

/// Expires provider requests, optionally retaining async questions after a successful turn.
pub(crate) fn expire_pending_approvals(
    conn: &Connection,
    session_id: SessionId,
    now: Timestamp,
    keep_async: bool,
) -> Result<Vec<ApprovalId>, CoreError> {
    let mut statement =
        conn.prepare("SELECT id FROM approvals WHERE session_id = ?1 AND status = 'pending' AND (?2 = 0 OR COALESCE(json_extract(request_json, '$.async'), 0) = 0)")?;
    let ids = statement
        .query_map(params![session_id, keep_async], |row| row.get(0))?
        .collect::<Result<Vec<ApprovalId>, _>>()?;
    for id in &ids {
        let _resolved = resolve_approval(conn, *id, ApprovalStatus::Expired, None, now)?;
    }
    Ok(ids)
}

/// Keeps state consistent: a session with pending approvals is waiting for one.
pub(crate) fn settle_state(conn: &Connection, session: &mut Session) -> Result<(), CoreError> {
    let pending = pending_approval_count(conn, session.id)?;
    if pending > 0 {
        session.state = if pending_question_count(conn, session.id)? > 0 {
            SessionState::WaitingForInput
        } else {
            SessionState::WaitingForApproval
        };
    } else if matches!(
        session.state,
        SessionState::WaitingForApproval | SessionState::WaitingForInput
    ) {
        session.state = if session.current_turn_id.is_some() {
            SessionState::Working
        } else {
            SessionState::Idle
        };
    }
    Ok(())
}

fn pending_question_count(conn: &Connection, session_id: SessionId) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM approvals WHERE session_id = ?1 AND status = 'pending' AND kind = 'question'",
        params![session_id],
        |row| row.get(0),
    )?)
}

/// What the overview needs to explain a session's result.
pub(crate) struct Outline {
    pub last_message: Option<String>,
    pub changed_files: Vec<String>,
    pub commands_run: u32,
    pub turns: u32,
}

/// Read newest answers first without loading command output or other transcript items.
pub(crate) fn last_message(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<String>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT json_extract(item_json, '$.text') FROM session_items WHERE session_id = ?1
         AND json_extract(item_json, '$.type') = 'agent_message' ORDER BY seq DESC",
    )?;
    for row in statement.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))? {
        if let Some(text) = row?
            && !text.trim().is_empty()
        {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

// Otherwise SQLite favors transcript order and scans command output and reasoning.
// Extract only `$.path` so megabytes of unified diff text aren't deserialized into Rust.
const CHANGED_PATHS_SQL: &str = "SELECT json_extract(c.value, '$.path')
     FROM session_items i INDEXED BY session_items_type,
          json_each(i.item_json, '$.changes') c
     WHERE i.session_id = ?1
       AND json_extract(i.item_json, '$.type') IN ('file_change', 'turn_diff')
       AND (json_extract(i.item_json, '$.type') = 'turn_diff'
            OR json_extract(i.item_json, '$.status') = 'completed')
     ORDER BY i.seq, c.key";

pub(crate) fn outline(conn: &Connection, session_id: SessionId) -> Result<Outline, CoreError> {
    let last_message = last_message(conn, session_id)?;
    let commands_run = conn
        .prepare_cached(
            "SELECT COUNT(*) FROM session_items WHERE session_id = ?1
             AND json_extract(item_json, '$.type') = 'command'",
        )?
        .query_row(params![session_id], |row| row.get(0))?;
    let mut statement = conn.prepare_cached(CHANGED_PATHS_SQL)?;
    let mut changed_files: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for path in statement.query_map(params![session_id], |row| row.get::<_, Option<String>>(0))? {
        if let Some(path) = path?
            && seen.insert(path.clone())
        {
            changed_files.push(path);
        }
    }
    let turns: u32 = conn
        .prepare_cached("SELECT COUNT(*) FROM session_turns WHERE session_id = ?1")?
        .query_row(params![session_id], |row| row.get(0))?;
    Ok(Outline {
        last_message,
        changed_files,
        commands_run,
        turns,
    })
}

/// Derives a session outline from items and turns already loaded in memory.
pub(crate) fn outline_from_loaded(items: &[SessionItemRecord], turns: &[SessionTurn]) -> Outline {
    let last_message = items.iter().rev().find_map(|record| {
        if let SessionItem::AgentMessage { text, .. } = &record.item
            && !text.trim().is_empty()
        {
            Some(text.clone())
        } else {
            None
        }
    });
    let mut commands_run: u32 = 0;
    let mut changed_files: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for record in items {
        match &record.item {
            SessionItem::Command { .. } => {
                commands_run = commands_run.saturating_add(1);
            }
            SessionItem::FileChange {
                changes,
                status: super::ItemStatus::Completed,
            }
            | SessionItem::TurnDiff { changes } => {
                for change in changes {
                    if seen.insert(change.path.as_str()) {
                        changed_files.push(change.path.clone());
                    }
                }
            }
            SessionItem::Warning { .. }
            | SessionItem::UserMessage { .. }
            | SessionItem::AgentMessage { .. }
            | SessionItem::Reasoning { .. }
            | SessionItem::FileChange { .. }
            | SessionItem::Plan { .. }
            | SessionItem::ToolImage { .. }
            | SessionItem::ToolCall { .. }
            | SessionItem::WebSearch { .. } => {}
        }
    }
    Outline {
        last_message,
        changed_files,
        commands_run,
        turns: u32::try_from(turns.len()).unwrap_or(u32::MAX),
    }
}

pub(crate) fn enqueue_message(
    conn: &Connection,
    session_id: SessionId,
    id: &str,
    text: &str,
    files: &[String],
    spoken: bool,
    created_at: Timestamp,
) -> Result<(), CoreError> {
    let files_json = serde_json::to_string(files)?;
    let _inserted = conn.execute(
        "INSERT INTO session_queued_messages (id, session_id, text, files_json, spoken, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, session_id, text, files_json, spoken, created_at],
    )?;
    Ok(())
}

/// Whether a queued message was said aloud to Dingus.
pub(crate) fn queued_message_is_spoken(
    conn: &Connection,
    message_id: &str,
) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT spoken FROM session_queued_messages WHERE id = ?1",
            params![message_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

pub(crate) fn queued_messages(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Vec<super::QueuedMessage>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT id, text, files_json, created_at, send_error
         FROM session_queued_messages
         WHERE session_id = ?1
         ORDER BY created_at, id",
    )?;
    let rows = statement.query_map(params![session_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Timestamp>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut messages = Vec::new();
    for row in rows {
        let (id, text, files_json, created_at, send_error) = row?;
        let files: Vec<String> = serde_json::from_str(&files_json)?;
        messages.push(super::QueuedMessage {
            id,
            text,
            files,
            send_error,
            created_at,
        });
    }
    Ok(messages)
}

/// Removes a waiting message. One being sent stays, so a crash can still report it.
pub(crate) fn cancel_queued_message(
    conn: &Connection,
    session_id: SessionId,
    message_id: &str,
) -> Result<bool, CoreError> {
    let deleted = conn.execute(
        "DELETE FROM session_queued_messages WHERE id = ?1 AND session_id = ?2 AND sending = 0",
        params![message_id, session_id],
    )?;
    Ok(deleted > 0)
}

pub(crate) fn remove_sent_message(conn: &Connection, message_id: &str) -> Result<(), CoreError> {
    let _removed = conn.execute(
        "DELETE FROM session_queued_messages WHERE id = ?1",
        params![message_id],
    )?;
    Ok(())
}

pub(crate) fn next_queued_message(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<super::QueuedMessage>, CoreError> {
    let next = conn
        .query_row(
            "SELECT id, text, files_json, created_at, send_error
             FROM session_queued_messages
             WHERE session_id = ?1
             ORDER BY created_at, id
             LIMIT 1",
            params![session_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Timestamp>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((id, text, files_json, created_at, send_error)) = next else {
        return Ok(None);
    };
    let files: Vec<String> = serde_json::from_str(&files_json)?;
    Ok(Some(super::QueuedMessage {
        id,
        text,
        files,
        send_error,
        created_at,
    }))
}

/// Marks a message as on its way to the agent, so a crash can't send it twice.
pub(crate) fn claim_queued_message(conn: &Connection, message_id: &str) -> Result<(), CoreError> {
    let _claimed = conn.execute(
        "UPDATE session_queued_messages SET sending = 1, send_error = NULL WHERE id = ?1",
        params![message_id],
    )?;
    Ok(())
}

pub(crate) fn hold_queued_message(
    conn: &Connection,
    message_id: &str,
    error: &str,
) -> Result<(), CoreError> {
    let _held = conn.execute(
        "UPDATE session_queued_messages SET sending = 0, send_error = ?2 WHERE id = ?1",
        params![message_id, error],
    )?;
    Ok(())
}

/// Holds messages a previous run was sending: the agent may already have them.
pub(crate) fn hold_interrupted_sends(conn: &Connection) -> Result<usize, CoreError> {
    Ok(conn.execute(
        "UPDATE session_queued_messages SET sending = 0, send_error = ?1 WHERE sending = 1",
        params![
            "MergeTray quit while sending this message, so the agent may already have it. Check the transcript before sending it again."
        ],
    )?)
}

/// Idle sessions whose next queued message can be sent. One being sent, or held
/// after a failed send, also holds those behind it, to keep their order.
pub(crate) fn sessions_with_queued_messages(
    conn: &Connection,
) -> Result<Vec<SessionId>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT m.session_id
         FROM session_queued_messages m
         JOIN sessions s ON s.id = m.session_id
         WHERE s.state = 'idle' AND s.ended_at IS NULL
         GROUP BY m.session_id
         HAVING COUNT(m.send_error) = 0 AND MAX(m.sending) = 0",
    )?;
    let rows = statement
        .query_map([], |row| row.get::<_, SessionId>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_finished_turn_skips_history_and_preserves_review_priority() {
        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let session = SessionId::generate();
        let _inserted = conn
            .execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
             SELECT ?1, CAST(i AS TEXT), 'failed', i, i FROM n",
                params![session],
            )
            .unwrap();
        assert_eq!(
            latest_finished_turn(&conn, session).unwrap().as_deref(),
            Some("1000")
        );
        let _inserted = conn
            .execute(
                "INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
             VALUES (?1, 'completed-first', 'completed', 0, 1),
                    (?1, 'completed-last', 'completed', 0, 1),
                    (?1, 'active', 'in_progress', 2000, NULL)",
                params![session],
            )
            .unwrap();
        let mut statement = conn.prepare(LATEST_FINISHED_TURN_SQL).unwrap();
        let turn: String = statement
            .query_row(params![session], |row| row.get(0))
            .unwrap();
        assert_eq!(turn, "completed-last");
        // Bound database work, independent of wall-clock timing or query-plan text.
        assert!(statement.get_status(rusqlite::StatementStatus::VmStep) < 100);
        assert_eq!(
            latest_finished_turn(&conn, SessionId::generate()).unwrap(),
            None
        );
    }

    #[test]
    fn a_fresh_turns_items_are_read_without_walking_the_sessions_history() {
        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let session = SessionId::generate();
        let item = |text: &str| SessionItem::AgentMessage {
            text: text.to_owned(),
            final_answer: false,
        };
        let message = |text: &str| serde_json::to_string(&item(text)).unwrap();
        let _old = conn
            .execute(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                 INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                 SELECT ?1, 'old-' || i, 'old', i, ?2, 0 FROM n",
                params![session, message("Earlier")],
            )
            .unwrap();
        let _new = conn
            .execute(
                "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                 VALUES (?1, 'a', 'now', 1001, ?2, 0), (?1, 'b', 'now', 1002, ?3, 0)",
                params![session, message("First"), message("Second")],
            )
            .unwrap();

        assert_eq!(
            describable_turn_items(&conn, session, "now", 8).unwrap(),
            [item("Second"), item("First")]
        );

        let mut statement = conn.prepare(DESCRIBABLE_TURN_ITEMS_SQL).unwrap();
        let rows = statement
            .query_map(params![session, "old", DESCRIBABLE_SCAN, 8], |_row| Ok(()))
            .unwrap()
            .count();
        assert_eq!(rows, 8);
        // Bound database work: the earlier turn's thousand items aren't walked.
        let steps = statement.get_status(rusqlite::StatementStatus::VmStep);
        assert!(steps < 400, "{steps}");
    }

    #[test]
    fn tool_lookups_and_prompts_dont_hide_what_the_agent_did_before_them() {
        use super::super::ItemStatus;

        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let session = SessionId::generate();
        let tool = |name: &str, detail: &str| SessionItem::ToolCall {
            name: name.to_owned(),
            status: ItemStatus::Completed,
            detail: Some(detail.to_owned()),
        };
        let mut items = vec![
            SessionItem::UserMessage {
                text: "Build it".to_owned(),
            },
            tool("Read", "crates/core/src/readiness.rs"),
        ];
        items.extend((0..9).map(|_| tool("ToolSearch", "select:Read")));
        items.push(tool("mcp__claude_ai_Docs__ToolSearch", "docs"));
        for (seq, item) in items.iter().enumerate() {
            let _inserted = conn
                .execute(
                    "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                     VALUES (?1, ?2, 'now', ?3, ?4, 0)",
                    params![
                        session,
                        format!("item-{seq}"),
                        i64::try_from(seq).unwrap(),
                        serde_json::to_string(item).unwrap()
                    ],
                )
                .unwrap();
        }

        assert_eq!(
            describable_turn_items(&conn, session, "now", 8).unwrap(),
            [tool("Read", "crates/core/src/readiness.rs")]
        );
    }

    #[test]
    fn stored_commands_without_a_description_still_load() {
        use super::super::ItemStatus;

        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let session = SessionId::generate();
        let _inserted = conn
            .execute(
                "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                 VALUES (?1, 'old', 't', 1, ?2, 0)",
                params![
                    session,
                    r#"{"type":"command","command":"ls","cwd":"/w","status":"completed","exitCode":0,"output":"","outputTruncated":false}"#
                ],
            )
            .unwrap();
        let described = SessionItem::Command {
            command: "cargo test".to_owned(),
            description: Some("Run the tests".to_owned()),
            cwd: "/w".to_owned(),
            status: ItemStatus::Completed,
            exit_code: Some(0),
            output: String::new(),
            output_truncated: false,
        };
        upsert_item(
            &conn,
            session,
            &SessionItemRecord {
                item_id: "new".to_owned(),
                turn_id: "t".to_owned(),
                item: described.clone(),
                completed_at: Timestamp::from_millis(1),
            },
        )
        .unwrap();
        let items: Vec<SessionItem> = items_for_session(&conn, session)
            .unwrap()
            .into_iter()
            .map(|record| record.item)
            .collect();
        assert_eq!(
            items,
            [
                SessionItem::Command {
                    command: "ls".to_owned(),
                    description: None,
                    cwd: "/w".to_owned(),
                    status: ItemStatus::Completed,
                    exit_code: Some(0),
                    output: String::new(),
                    output_truncated: false,
                },
                described,
            ]
        );
    }

    fn test_change(path: &str, diff: &str) -> super::super::FileChangeSummary {
        super::super::FileChangeSummary {
            path: path.to_owned(),
            kind: super::super::FileChangeKind::Update,
            additions: 5,
            deletions: 1,
            diff: Some(diff.to_owned()),
        }
    }

    #[test]
    fn outline_extracts_changed_files_in_order_and_skips_unfinished_file_changes() {
        use super::super::ItemStatus;

        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let session = SessionId::generate();
        let now = Timestamp::from_millis(10);
        let huge_diff = "x".repeat(20_000);
        let items = [
            (
                "m1",
                SessionItem::AgentMessage {
                    text: "Final answer".to_owned(),
                    final_answer: true,
                },
            ),
            (
                "m2",
                SessionItem::AgentMessage {
                    text: "   \n\t ".to_owned(),
                    final_answer: false,
                },
            ),
            (
                "c1",
                SessionItem::Command {
                    command: "cargo test".to_owned(),
                    description: None,
                    cwd: "/tmp".to_owned(),
                    status: ItemStatus::Completed,
                    exit_code: Some(0),
                    output: "ok".to_owned(),
                    output_truncated: false,
                },
            ),
            (
                "f1",
                SessionItem::FileChange {
                    status: ItemStatus::Completed,
                    changes: vec![
                        test_change("src/a.rs", &huge_diff),
                        test_change("src/b.rs", &huge_diff),
                    ],
                },
            ),
            (
                "f2",
                SessionItem::FileChange {
                    status: ItemStatus::Failed,
                    changes: vec![test_change("src/failed.rs", &huge_diff)],
                },
            ),
            (
                "f3",
                SessionItem::FileChange {
                    status: ItemStatus::InProgress,
                    changes: vec![test_change("src/pending.rs", &huge_diff)],
                },
            ),
            (
                "td1",
                SessionItem::TurnDiff {
                    changes: vec![
                        test_change("src/b.rs", &huge_diff),
                        test_change("src/c.rs", &huge_diff),
                    ],
                },
            ),
        ];
        for (item_id, item) in items {
            upsert_item(
                &conn,
                session,
                &SessionItemRecord {
                    item_id: item_id.to_owned(),
                    turn_id: "turn-1".to_owned(),
                    item,
                    completed_at: now,
                },
            )
            .unwrap();
        }
        let _started = record_turn_started(&conn, session, "turn-1", now).unwrap();

        let summary = outline(&conn, session).unwrap();
        assert_eq!(summary.last_message.as_deref(), Some("Final answer"));
        assert_eq!(summary.commands_run, 1);
        assert_eq!(summary.turns, 1);
        assert_eq!(
            summary.changed_files,
            vec!["src/a.rs", "src/b.rs", "src/c.rs"]
        );
    }
}
