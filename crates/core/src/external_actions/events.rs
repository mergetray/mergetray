//! Cursor-based event feed and bounded long-poll wait over MergeTray's recorded event sequence.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension as _, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::actions::{Action, Actor};
use crate::db;
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{SessionId, StreamId, WorkflowId, WorkflowRunId};
use crate::pulls::PullRequestChange;
use crate::service::Core;
use crate::sessions::{
    EventWatch, EventWatchFilter, Session, SessionState, store as session_store, watches,
};
use crate::workflows::WorkflowRunStatus;
use crate::workflows::attached::StreamRunState;

use super::catalog::SessionToolScope;
use super::workflow_runs::{LocatedRun, ensure_read_workflow_run, locate_run};

const MAX_WAIT_SECONDS: u32 = 30;
const MAX_PAYLOAD_TEXT: usize = 4000;

/// What a watch waits for unless it names other kinds.
const WATCHED_KINDS: [&str; 7] = [
    "session_turn_finished",
    "session_failed",
    "approval_requested",
    "session_needs_you",
    "workflow_run_changed",
    "stream_run_changed",
    "pull_request_changed",
];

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
    WatchEvents {
        session_ids: Option<Vec<SessionId>>,
        stream_ids: Option<Vec<StreamId>>,
        run_ids: Option<Vec<Uuid>>,
        kinds: Option<Vec<String>>,
        after: Option<i64>,
    },
    ListEventWatches {},
    CancelEventWatch {},
}

struct CompiledFilter {
    scope: Option<EventScope>,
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
        if scope == Some(EventScope::All) && !scope_flags.cross_stream_reads {
            return Err(CoreError::invalid(
                "Reading events across all streams requires cross-stream reads MCP access in Settings → Agents.",
            ));
        }
        let stream_ids = stream_ids.filter(|ids| !ids.is_empty());
        if let Some(ids) = &stream_ids {
            for &id in ids {
                let _target = super::resolve_read_stream_on(conn, root_id, scope_flags, Some(id))?;
            }
        }
        let session_ids = session_ids.filter(|ids| !ids.is_empty());
        if let Some(ids) = &session_ids {
            for &id in ids {
                let target_stream = session_store::require_session(conn, id)?.stream_id;
                let _target =
                    super::resolve_read_stream_on(conn, root_id, scope_flags, Some(target_stream))?;
            }
        }
        let workflow_ids = workflow_ids.filter(|ids| !ids.is_empty());
        let run_ids = run_ids.filter(|ids| !ids.is_empty());
        let kinds = kinds.filter(|items| !items.is_empty());
        Ok(Self {
            scope,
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
        Request::WatchEvents {
            session_ids,
            stream_ids,
            run_ids,
            kinds,
            after,
        } => {
            let _outcome = core.dispatch(
                Actor::Agent { session_id },
                Action::WatchEvents {
                    session_id,
                    filter: EventWatchFilter {
                        session_ids: session_ids.unwrap_or_default(),
                        stream_ids: stream_ids.unwrap_or_default(),
                        run_ids: run_ids.unwrap_or_default(),
                        kinds: kinds.filter(|kinds| !kinds.is_empty()),
                    },
                    after,
                },
            )?;
            // Read after the watch is set: whatever these states miss is past
            // its cursor, and wakes the session.
            let conn = core.lock()?;
            let watch = watches::load(&conn, session_id)?
                .ok_or_else(|| CoreError::invalid("The watch was removed."))?;
            let session = session_store::require_session(&conn, session_id)?;
            let mut reply = watch_json(&watch);
            if let Some(reply) = reply.as_object_mut() {
                let targets = watch_targets(&conn, &session, &watch.filter)?;
                let _previous = reply.insert("targets".to_owned(), json!(targets));
            }
            Ok(reply)
        }
        Request::ListEventWatches {} => {
            let watch = watches::load(&*core.lock()?, session_id)?;
            Ok(json!({ "watches": watch.iter().map(watch_json).collect::<Vec<_>>() }))
        }
        Request::CancelEventWatch {} => {
            let _outcome = core.dispatch(
                Actor::Agent { session_id },
                Action::CancelEventWatch { session_id },
            )?;
            Ok(json!({ "cancelled": true }))
        }
    }
}

fn watch_json(watch: &EventWatch) -> Value {
    json!({
        "status": watch.status,
        "reason": watch.reason,
        "sessionIds": watch.filter.session_ids,
        "streamIds": watch.filter.stream_ids,
        "runIds": watch.filter.run_ids,
        "kinds": watch.filter.kinds,
        "cursor": watch.cursor,
        "wakeupsLeft": watch.wakeups_left(),
    })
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

fn timeout_reply(cursor: i64, latest_cursor: i64) -> Value {
    json!({
        "events": [],
        "cursor": cursor,
        "latestCursor": latest_cursor.max(cursor),
        "hasMore": false,
        "timedOut": true,
    })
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
    let deadline = Instant::now() + timeout;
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
    let mut last_latest_cursor = after;
    let mut scanned_once = false;
    loop {
        let observed = core.event_signal.version();
        if core.is_stopping()
            || stopping.load(Ordering::SeqCst)
            || (scanned_once && Instant::now() >= deadline)
        {
            return Ok(timeout_reply(scan_after, last_latest_cursor));
        }
        let (events, has_more, latest_cursor) = {
            let conn = core.lock()?;
            if scanned_once && Instant::now() >= deadline {
                return Ok(timeout_reply(scan_after, last_latest_cursor));
            }
            let session = session_store::require_session(&conn, session_id)?;
            if session.ended_at.is_some() {
                return Err(CoreError::invalid("This session has ended."));
            }
            let permissions = crate::policy::agent_mcp_permissions_on(&conn, root_id)?;
            let live_scope = SessionToolScope {
                cross_stream_reads: scope.ordinary && permissions.cross_stream_reads,
                cross_stream_orchestration: scope.ordinary
                    && permissions.cross_stream_orchestration,
                workflow_runs: scope.ordinary && permissions.workflow_runs,
                workflow_configuration: scope.ordinary && permissions.workflow_configuration,
                window_navigation: scope.ordinary && permissions.window_navigation,
                ..scope
            };
            if filter.scope == Some(EventScope::All) && !live_scope.cross_stream_reads {
                return Err(CoreError::invalid(
                    "Reading events across all streams requires cross-stream reads MCP access in Settings → Agents.",
                ));
            }
            let latest = latest_sequence(&conn)?;
            let (events, has_more) = query_after(&conn, root_id, live_scope, &filter, scan_after)?;
            (events, has_more, latest)
        };
        scanned_once = true;
        last_latest_cursor = latest_cursor;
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
            return Ok(timeout_reply(scan_after, latest_cursor));
        }
        let next = core.event_signal.wait_for_change(observed, remaining);
        if next == observed && Instant::now() >= deadline {
            return Ok(timeout_reply(scan_after, last_latest_cursor));
        }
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

/// Where something a watch names stands now.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TargetState {
    pub(crate) kind: &'static str,
    pub(crate) id: String,
    pub(crate) stream_id: Option<StreamId>,
    pub(crate) state: String,
    pub(crate) waiting_on_person: bool,
}

impl TargetState {
    fn session(session: &Session) -> Self {
        Self {
            kind: "session",
            id: session.id.to_string(),
            stream_id: Some(session.stream_id),
            state: if session.ended_at.is_some() {
                "ended".to_owned()
            } else {
                session.state.to_string()
            },
            waiting_on_person: matches!(
                session.state,
                SessionState::WaitingForApproval | SessionState::WaitingForInput
            ),
        }
    }
}

/// Checks that `session` can still read everything `filter` names, and says
/// where each stands. A stream brings its open sessions and pull request.
pub(crate) fn watch_targets(
    conn: &Connection,
    session: &Session,
    filter: &EventWatchFilter,
) -> Result<Vec<TargetState>, CoreError> {
    let root_id = session.stream_id;
    let scope = super::session_tool_scope_on(conn, session, false)?;
    let mut targets = Vec::new();
    for &id in &filter.session_ids {
        let target = session_store::require_session(conn, id)?;
        let _stream = super::resolve_read_stream_on(conn, root_id, scope, Some(target.stream_id))?;
        targets.push(TargetState::session(&target));
    }
    for &id in &filter.stream_ids {
        let _stream = super::resolve_read_stream_on(conn, root_id, scope, Some(id))?;
        targets.push(TargetState {
            kind: "stream",
            id: id.to_string(),
            stream_id: Some(id),
            state: db::require_stream(conn, id)?.attention.to_string(),
            waiting_on_person: false,
        });
        targets.extend(
            session_store::sessions_for_stream(conn, id, u32::MAX)?
                .iter()
                .filter(|other| {
                    other.ended_at.is_none()
                        && other.id != session.id
                        && !filter.session_ids.contains(&other.id)
                })
                .map(TargetState::session),
        );
        if let Some(pull) = crate::pulls::store::for_stream(conn, id)? {
            targets.push(TargetState {
                kind: "pull_request",
                id: format!("#{}", pull.snapshot.number),
                stream_id: Some(id),
                state: format!(
                    "{}, checks {}",
                    pull.snapshot.state, pull.snapshot.checks.state
                ),
                waiting_on_person: false,
            });
        }
    }
    if !filter.run_ids.is_empty() && !scope.workflow_runs && !scope.workflow_configuration {
        return Err(CoreError::invalid(
            "Watching workflow runs requires workflow MCP access in Settings → Agents.",
        ));
    }
    for &id in &filter.run_ids {
        targets.push(match locate_run(conn, id)? {
            LocatedRun::Workflow(run_id) => {
                let run = crate::workflows::runs::load(conn, run_id)?;
                ensure_read_workflow_run(conn, root_id, scope, &run)?;
                TargetState {
                    kind: "workflow_run",
                    id: id.to_string(),
                    stream_id: run.stream_id,
                    state: run.status.to_string(),
                    waiting_on_person: run.status == WorkflowRunStatus::Review,
                }
            }
            LocatedRun::Stream(run) => {
                let _stream =
                    super::resolve_read_stream_on(conn, root_id, scope, Some(run.stream_id))?;
                TargetState {
                    kind: "workflow_run",
                    id: id.to_string(),
                    stream_id: Some(run.stream_id),
                    state: run.state().to_string(),
                    waiting_on_person: run.state() == StreamRunState::NeedsYou,
                }
            }
        });
    }
    Ok(targets)
}

/// The events after `after` that `session` waits for, oldest first. Its own
/// never count.
pub(crate) fn watched_events(
    conn: &Connection,
    session: &Session,
    filter: &EventWatchFilter,
    after: i64,
) -> Result<Vec<Event>, CoreError> {
    let scope = super::session_tool_scope_on(conn, session, false)?;
    let any_of = |stream_ids, session_ids, run_ids| CompiledFilter {
        scope: None,
        stream_ids,
        session_ids,
        workflow_ids: None,
        run_ids,
        kinds: Some(match &filter.kinds {
            Some(kinds) => kinds.iter().cloned().collect(),
            None => WATCHED_KINDS.iter().map(ToString::to_string).collect(),
        }),
        limit: usize::MAX,
    };
    let own = session.id.to_string();
    let mut events = BTreeMap::new();
    for filter_by in [
        (!filter.stream_ids.is_empty()).then(|| {
            any_of(
                Some(filter.stream_ids.iter().copied().collect()),
                None,
                None,
            )
        }),
        (!filter.session_ids.is_empty())
            .then(|| any_of(None, Some(id_strings(&filter.session_ids)), None)),
        (!filter.run_ids.is_empty()).then(|| any_of(None, None, Some(id_strings(&filter.run_ids)))),
    ]
    .into_iter()
    .flatten()
    {
        let (matched, _) = query_after(conn, session.stream_id, scope, &filter_by, after)?;
        for EventItem { sequence, event } in matched {
            let payload = serde_json::to_value(&event.payload)?;
            if payload.get("sessionId").and_then(Value::as_str) != Some(own.as_str())
                && (filter.kinds.is_some() || is_outcome(&event.payload))
            {
                let _previous = events.insert(sequence, event);
            }
        }
    }
    Ok(events.into_values().collect())
}

fn id_strings(ids: &[impl ToString]) -> HashSet<String> {
    ids.iter().map(ToString::to_string).collect()
}

/// Whether a run or pull request finished, stopped, failed or waits for a
/// person, rather than moved along. Every other event counts.
fn is_outcome(payload: &EventPayload) -> bool {
    if let EventPayload::WorkflowRunChanged { status, .. } = payload {
        return !matches!(
            status,
            WorkflowRunStatus::Queued
                | WorkflowRunStatus::Preparing
                | WorkflowRunStatus::Running
                | WorkflowRunStatus::Waiting
        );
    }
    if let EventPayload::StreamRunChanged { state, .. } = payload {
        return !matches!(state, StreamRunState::Ready | StreamRunState::Running);
    }
    if let EventPayload::PullRequestChanged { changes, .. } = payload {
        return changes.iter().any(|change| {
            matches!(
                change,
                PullRequestChange::Merged
                    | PullRequestChange::Closed
                    | PullRequestChange::MergeQueueRejected { .. }
                    | PullRequestChange::ChecksFailed { .. }
            )
        });
    }
    true
}

pub(crate) fn latest_sequence(conn: &Connection) -> Result<i64, CoreError> {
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

enum KindSqlFilter {
    Empty,
    Clause {
        sql: String,
        params: Vec<rusqlite::types::Value>,
    },
}

fn kind_sql_filter(
    filter: &CompiledFilter,
    scope: SessionToolScope,
    param_start: usize,
) -> KindSqlFilter {
    if let Some(kinds) = &filter.kinds {
        let mut allowed: Vec<&str> = kinds
            .iter()
            .map(String::as_str)
            .filter(|&kind| kind != "external_event_received" || scope.workflow_configuration)
            .collect();
        allowed.sort_unstable();
        if allowed.is_empty() {
            return KindSqlFilter::Empty;
        }
        let placeholders: Vec<String> = (0..allowed.len())
            .map(|offset| format!("?{}", param_start + offset))
            .collect();
        let params = allowed
            .into_iter()
            .map(|kind| rusqlite::types::Value::Text(kind.to_owned()))
            .collect();
        KindSqlFilter::Clause {
            sql: format!("kind IN ({})", placeholders.join(", ")),
            params,
        }
    } else if scope.workflow_configuration {
        KindSqlFilter::Clause {
            sql: "kind != 'sources_read_changed'".to_owned(),
            params: Vec::new(),
        }
    } else {
        KindSqlFilter::Clause {
            sql: "kind NOT IN ('sources_read_changed', 'external_event_received')".to_owned(),
            params: Vec::new(),
        }
    }
}

fn query_after(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    filter: &CompiledFilter,
    after: i64,
) -> Result<(Vec<EventItem>, bool), CoreError> {
    let KindSqlFilter::Clause {
        sql: kind_clause,
        params: kind_params,
    } = kind_sql_filter(filter, scope, 2)
    else {
        return Ok((Vec::new(), false));
    };
    let tree = stream_tree_ids(conn, root_id)?;
    let hidden_oracle = db::oracle_stream_id(conn)?.filter(|&id| id != root_id);
    let mut statement = conn.prepare(&format!(
        "SELECT recorded_sequence, {} FROM events
         WHERE recorded_sequence > ?1 AND {kind_clause}
         ORDER BY recorded_sequence ASC",
        db::EVENT_COLUMNS
    ))?;
    let mut query_params = Vec::with_capacity(1 + kind_params.len());
    query_params.push(rusqlite::types::Value::Integer(after));
    query_params.extend(kind_params);
    let mut rows = statement.query(params_from_iter(query_params))?;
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
        if !event_visible_and_matches(conn, &tree, hidden_oracle, scope, filter, &event)? {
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
    let KindSqlFilter::Clause {
        sql: kind_clause,
        params: kind_params,
    } = kind_sql_filter(filter, scope, 1)
    else {
        return Ok(Vec::new());
    };
    let tree = stream_tree_ids(conn, root_id)?;
    let hidden_oracle = db::oracle_stream_id(conn)?.filter(|&id| id != root_id);
    let mut statement = conn.prepare(&format!(
        "SELECT recorded_sequence, {} FROM events
         WHERE {kind_clause}
         ORDER BY recorded_sequence DESC",
        db::EVENT_COLUMNS
    ))?;
    let mut rows = statement.query(params_from_iter(kind_params))?;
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
        if !event_visible_and_matches(conn, &tree, hidden_oracle, scope, filter, &event)? {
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
    hidden_oracle: Option<StreamId>,
    scope: SessionToolScope,
    filter: &CompiledFilter,
    event: &Event,
) -> Result<bool, CoreError> {
    if hidden_oracle.is_some() && event.stream_id == hidden_oracle {
        return Ok(false);
    }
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

    // Explicit scope:"tree" always intersects with this session's stream tree, even with
    // explicit target filters and cross-stream reads enabled. Default scope when neither
    // scope:"all" nor explicit target filters are given is also own stream tree.
    if filter.scope == Some(EventScope::Tree)
        || (filter.scope != Some(EventScope::All) && !filter.has_explicit_targets())
    {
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
    // Without cross-stream reads, standalone NewStream routine run events remain visible
    // when workflow runs or configuration access is enabled, checked against the run's
    // saved target rather than the routine's live definition.
    if (scope.workflow_runs || scope.workflow_configuration)
        && let Some(run_id) = payload_value
            .get("runId")
            .and_then(Value::as_str)
            .and_then(|id| WorkflowRunId::parse(id).ok())
        && is_new_stream_workflow_run(conn, run_id)?
    {
        return Ok(true);
    }
    Ok(false)
}

fn is_new_stream_workflow_run(conn: &Connection, run_id: WorkflowRunId) -> Result<bool, CoreError> {
    let target_kind: Option<String> = conn
        .query_row(
            "SELECT json_extract(run_json, '$.definition.target.kind') FROM workflow_runs WHERE id = ?1",
            [run_id],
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
