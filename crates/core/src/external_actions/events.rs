//! Cursor-based event feed and bounded long-poll wait over MergeTray's recorded event sequence.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::db;
use crate::error::CoreError;
use crate::events::Event;
use crate::ids::{SessionId, StreamId, WorkflowId};
use crate::policy::stream_in_tree;
use crate::service::Core;
use crate::sessions::store as session_store;

use super::catalog::SessionToolScope;

const MAX_WAIT_SECONDS: u32 = 30;
const MAX_PAYLOAD_TEXT: usize = 4000;

const fn default_limit() -> u32 {
    50
}

const fn default_timeout_seconds() -> u32 {
    25
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EventScope {
    Tree,
    All,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FilterParams {
    scope: Option<EventScope>,
    stream_ids: Option<Vec<StreamId>>,
    session_ids: Option<Vec<SessionId>>,
    workflow_ids: Option<Vec<WorkflowId>>,
    run_ids: Option<Vec<Uuid>>,
    kinds: Option<Vec<String>>,
    #[serde(default = "default_limit")]
    limit: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct EventFilterArgs {
    after: Option<i64>,
    #[serde(flatten)]
    filter: FilterParams,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WaitArgs {
    after: Option<i64>,
    #[serde(flatten)]
    filter: FilterParams,
    #[serde(default = "default_timeout_seconds")]
    timeout_seconds: u32,
}

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ListEvents(EventFilterArgs),
    WaitForEvents(WaitArgs),
}

struct CompiledFilter {
    scope_all: bool,
    stream_ids: Option<HashSet<StreamId>>,
    session_ids: Option<HashSet<String>>,
    workflow_ids: Option<HashSet<String>>,
    run_ids: Option<HashSet<String>>,
    kinds: Option<HashSet<String>>,
    limit: usize,
}

impl CompiledFilter {
    fn compile(
        conn: &Connection,
        root_id: StreamId,
        scope_flags: SessionToolScope,
        params: FilterParams,
    ) -> Result<Self, CoreError> {
        let FilterParams {
            scope,
            stream_ids,
            session_ids,
            workflow_ids,
            run_ids,
            kinds,
            limit,
        } = params;
        let scope_all = scope == Some(EventScope::All);
        if scope_all && !scope_flags.cross_stream_reads {
            return Err(CoreError::invalid(
                "Reading events across all streams requires cross-stream reads MCP access in Settings → Agents.",
            ));
        }
        let stream_ids = stream_ids.filter(|ids| !ids.is_empty());
        if let Some(ids) = &stream_ids
            && !scope_flags.cross_stream_reads
        {
            for &id in ids {
                let stream = db::require_stream(conn, id)?;
                if !stream_in_tree(conn, root_id, &stream)? {
                    return Err(CoreError::invalid(
                        "This session can only read events in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
                    ));
                }
            }
        }
        let session_ids = session_ids.filter(|ids| !ids.is_empty());
        if let Some(ids) = &session_ids
            && !scope_flags.cross_stream_reads
        {
            for &id in ids {
                let target_stream = session_store::require_session(conn, id)?.stream_id;
                let stream = db::require_stream(conn, target_stream)?;
                if !stream_in_tree(conn, root_id, &stream)? {
                    return Err(CoreError::invalid(
                        "This session can only read events in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
                    ));
                }
            }
        }
        let workflow_ids = workflow_ids.filter(|ids| !ids.is_empty());
        let run_ids = run_ids.filter(|ids| !ids.is_empty());
        let kinds = kinds.filter(|items| !items.is_empty());
        Ok(Self {
            scope_all,
            stream_ids: stream_ids.map(|ids| ids.into_iter().collect()),
            session_ids: session_ids.map(|ids| ids.into_iter().map(|id| id.to_string()).collect()),
            workflow_ids: workflow_ids
                .map(|ids| ids.into_iter().map(|id| id.to_string()).collect()),
            run_ids: run_ids.map(|ids| ids.into_iter().map(|id| id.to_string()).collect()),
            kinds: kinds.map(|items| items.into_iter().collect()),
            limit: usize::try_from(limit).unwrap_or(50).clamp(1, 100),
        })
    }

    fn has_explicit_targets(&self) -> bool {
        self.stream_ids.is_some()
            || self.session_ids.is_some()
            || self.workflow_ids.is_some()
            || self.run_ids.is_some()
    }
}

pub(super) fn parse_wait_args(args: &Value) -> Result<WaitArgs, CoreError> {
    let Request::WaitForEvents(wait) = super::parse_request("wait_for_events", args)? else {
        return Err(CoreError::invalid("Unexpected wait_for_events request."));
    };
    Ok(wait)
}

pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
    stopping: &AtomicBool,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    match request {
        Request::ListEvents(args) => list_events(core, root_id, scope, args),
        Request::WaitForEvents(args) => {
            wait_for_events(core, session_id, root_id, scope, args, stopping)
        }
    }
}

fn list_events(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    args: EventFilterArgs,
) -> Result<Value, CoreError> {
    let conn = core.lock()?;
    let filter = CompiledFilter::compile(&conn, root_id, scope, args.filter)?;
    let latest_cursor = latest_sequence(&conn)?;
    let (events, has_more) = match args.after {
        Some(after) => query_after(&conn, root_id, scope, &filter, after)?,
        None => (query_recent(&conn, root_id, scope, &filter)?, false),
    };
    let cursor = if has_more {
        events.last().map_or(latest_cursor, |entry| entry.sequence)
    } else if let Some(after) = args.after {
        latest_cursor.max(after)
    } else {
        latest_cursor
    };
    Ok(json!({
        "events": events.into_iter().map(EventItem::into_json).collect::<Vec<_>>(),
        "cursor": cursor,
        "latestCursor": latest_cursor,
        "hasMore": has_more,
    }))
}

pub(super) fn wait_for_events(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    args: WaitArgs,
    stopping: &AtomicBool,
) -> Result<Value, CoreError> {
    let timeout = Duration::from_secs(u64::from(args.timeout_seconds.min(MAX_WAIT_SECONDS)));
    let (filter, after) = {
        let conn = core.lock()?;
        let filter = CompiledFilter::compile(&conn, root_id, scope, args.filter)?;
        let after = match args.after {
            Some(after) => after,
            None => latest_sequence(&conn)?,
        };
        (filter, after)
    };
    let mut scan_after = after;
    let deadline = Instant::now() + timeout;
    loop {
        let observed = core.event_signal.version();
        if core.is_stopping() || stopping.load(Ordering::SeqCst) {
            let latest_cursor = core
                .lock()
                .and_then(|conn| latest_sequence(&conn))
                .unwrap_or(scan_after);
            return Ok(json!({
                "events": [],
                "cursor": latest_cursor.max(scan_after),
                "latestCursor": latest_cursor,
                "hasMore": false,
                "timedOut": true,
            }));
        }
        let (events, has_more, latest_cursor) = {
            let conn = core.lock()?;
            let session = session_store::require_session(&conn, session_id)?;
            if session.ended_at.is_some() {
                return Err(CoreError::invalid("This session has ended."));
            }
            let permissions = crate::settings::mcp_permissions(&conn)?;
            let live_scope = SessionToolScope {
                cross_stream_reads: scope.ordinary && permissions.cross_stream_reads,
                cross_stream_orchestration: scope.ordinary
                    && permissions.cross_stream_orchestration,
                workflow_runs: scope.ordinary && permissions.workflow_runs,
                workflow_configuration: scope.ordinary && permissions.workflow_configuration,
                ..scope
            };
            if filter.scope_all && !live_scope.cross_stream_reads {
                return Err(CoreError::invalid(
                    "Reading events across all streams requires cross-stream reads MCP access in Settings → Agents.",
                ));
            }
            let latest = latest_sequence(&conn)?;
            let (events, has_more) = query_after(&conn, root_id, live_scope, &filter, scan_after)?;
            (events, has_more, latest)
        };
        if !events.is_empty() {
            let cursor = if has_more {
                events.last().map_or(latest_cursor, |entry| entry.sequence)
            } else {
                latest_cursor.max(scan_after)
            };
            return Ok(json!({
                "events": events.into_iter().map(EventItem::into_json).collect::<Vec<_>>(),
                "cursor": cursor,
                "latestCursor": latest_cursor,
                "hasMore": has_more,
                "timedOut": false,
            }));
        }
        scan_after = scan_after.max(latest_cursor);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(json!({
                "events": [],
                "cursor": scan_after,
                "latestCursor": latest_cursor,
                "hasMore": false,
                "timedOut": true,
            }));
        }
        let _next = core.event_signal.wait_for_change(observed, remaining);
    }
}

struct EventItem {
    sequence: i64,
    event: Event,
}

impl EventItem {
    fn into_json(self) -> Value {
        let kind = self.event.payload.kind();
        let mut payload = serde_json::to_value(&self.event.payload).unwrap_or(Value::Null);
        clip_value(&mut payload);
        json!({
            "sequence": self.sequence,
            "id": self.event.id,
            "kind": kind,
            "streamId": self.event.stream_id,
            "repositoryId": self.event.repository_id,
            "actionId": self.event.action_id,
            "occurredAt": self.event.occurred_at,
            "payload": payload,
        })
    }
}

fn latest_sequence(conn: &Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row(
        "SELECT max(
             coalesce((SELECT last_sequence FROM event_sequence WHERE id = 1), 0),
             coalesce((SELECT max(recorded_sequence) FROM events), 0)
         )",
        [],
        |row| row.get(0),
    )?)
}

fn stream_tree_ids(conn: &Connection, root_id: StreamId) -> Result<HashSet<StreamId>, CoreError> {
    let mut statement = conn.prepare(
        "WITH RECURSIVE tree(id) AS (
             SELECT ?1
             UNION ALL
             SELECT s.id FROM streams s JOIN tree t ON s.parent_id = t.id
         )
         SELECT id FROM tree",
    )?;
    let rows = statement
        .query_map([root_id], |row| row.get::<_, StreamId>(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    Ok(rows)
}

fn query_after(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    filter: &CompiledFilter,
    after: i64,
) -> Result<(Vec<EventItem>, bool), CoreError> {
    let tree = stream_tree_ids(conn, root_id)?;
    let mut statement = conn.prepare(&format!(
        "SELECT recorded_sequence, {} FROM events
         WHERE recorded_sequence > ?1
         ORDER BY recorded_sequence ASC",
        db::EVENT_COLUMNS
    ))?;
    let mut rows = statement.query(params![after])?;
    let mut matched = Vec::new();
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        let sequence: i64 = row.get(0)?;
        let event = Event {
            id: row.get(1)?,
            stream_id: row.get(2)?,
            repository_id: row.get(3)?,
            action_id: row.get(4)?,
            payload: db::json_column(row, 5)?,
            occurred_at: row.get(6)?,
        };
        if !event_visible_and_matches(conn, &tree, scope, filter, &event)? {
            continue;
        }
        if matched.len() >= filter.limit {
            has_more = true;
            break;
        }
        matched.push(EventItem { sequence, event });
    }
    Ok((matched, has_more))
}

fn query_recent(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    filter: &CompiledFilter,
) -> Result<Vec<EventItem>, CoreError> {
    let tree = stream_tree_ids(conn, root_id)?;
    let mut statement = conn.prepare(&format!(
        "SELECT recorded_sequence, {} FROM events
         ORDER BY recorded_sequence DESC",
        db::EVENT_COLUMNS
    ))?;
    let mut rows = statement.query([])?;
    let mut matched = Vec::new();
    while let Some(row) = rows.next()? {
        let sequence: i64 = row.get(0)?;
        let event = Event {
            id: row.get(1)?,
            stream_id: row.get(2)?,
            repository_id: row.get(3)?,
            action_id: row.get(4)?,
            payload: db::json_column(row, 5)?,
            occurred_at: row.get(6)?,
        };
        if !event_visible_and_matches(conn, &tree, scope, filter, &event)? {
            continue;
        }
        matched.push(EventItem { sequence, event });
        if matched.len() >= filter.limit {
            break;
        }
    }
    matched.reverse();
    Ok(matched)
}

fn event_visible_and_matches(
    conn: &Connection,
    tree: &HashSet<StreamId>,
    scope: SessionToolScope,
    filter: &CompiledFilter,
    event: &Event,
) -> Result<bool, CoreError> {
    let kind = event.payload.kind();
    // Never expose raw trigger deliveries unless workflow configuration is enabled.
    if kind == "external_event_received" && !scope.workflow_configuration {
        return Ok(false);
    }
    if let Some(kinds) = &filter.kinds {
        if !kinds.contains(kind) {
            return Ok(false);
        }
    } else if kind == "sources_read_changed" {
        return Ok(false);
    }

    let payload_value = serde_json::to_value(&event.payload)?;
    if let Some(stream_ids) = &filter.stream_ids
        && !event.stream_id.is_some_and(|id| stream_ids.contains(&id))
    {
        return Ok(false);
    }
    if let Some(session_ids) = &filter.session_ids {
        let matched_session = payload_value
            .get("sessionId")
            .and_then(Value::as_str)
            .is_some_and(|id| session_ids.contains(id));
        if !matched_session {
            return Ok(false);
        }
    }
    if let Some(workflow_ids) = &filter.workflow_ids {
        let matched_workflow = payload_value
            .get("workflowId")
            .and_then(Value::as_str)
            .is_some_and(|id| workflow_ids.contains(id));
        if !matched_workflow {
            return Ok(false);
        }
    }
    if let Some(run_ids) = &filter.run_ids {
        let matched_run = payload_value
            .get("runId")
            .and_then(Value::as_str)
            .is_some_and(|id| run_ids.contains(id));
        if !matched_run {
            return Ok(false);
        }
    }

    // Default scope when neither scope:"all" nor explicit target filters are given is own stream tree.
    if !filter.scope_all && !filter.has_explicit_targets() {
        return Ok(event.stream_id.is_some_and(|id| tree.contains(&id)));
    }

    // Enforce authorization boundary regardless of filters.
    if scope.cross_stream_reads {
        return Ok(true);
    }
    if let Some(stream_id) = event.stream_id
        && tree.contains(&stream_id)
    {
        return Ok(true);
    }
    // Without cross-stream reads, standalone NewStream routine events remain visible
    // when workflow runs or configuration access is enabled.
    if (scope.workflow_runs || scope.workflow_configuration)
        && let Some(workflow_id) = payload_value
            .get("workflowId")
            .and_then(Value::as_str)
            .and_then(|id| WorkflowId::parse(id).ok())
        && is_new_stream_routine(conn, workflow_id)?
    {
        return Ok(true);
    }
    Ok(false)
}

fn is_new_stream_routine(conn: &Connection, workflow_id: WorkflowId) -> Result<bool, CoreError> {
    let target_kind: Option<String> = conn
        .query_row(
            "SELECT json_extract(definition_json, '$.target.kind') FROM workflows WHERE id = ?1",
            [workflow_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(target_kind.as_deref() == Some("new_stream"))
}

fn clip_value(value: &mut Value) {
    match value {
        Value::String(text) => {
            let count = text.chars().count();
            if count > MAX_PAYLOAD_TEXT {
                let kept: String = text.chars().take(MAX_PAYLOAD_TEXT).collect();
                *text = format!("{kept}…");
            }
        }
        Value::Array(items) => {
            for item in items {
                clip_value(item);
            }
        }
        Value::Object(map) => {
            for val in map.values_mut() {
                clip_value(val);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}
