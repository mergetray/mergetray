//! Read-only views of other sessions. These are queries: they never
//! dispatch, write, or mark output as read.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::CoreError;
use crate::history_search::{
    HistorySearchKind, HistorySearchOptions, HistorySearchScope, SearchVisibility, search_on,
};
use crate::ids::{RepositoryId, SessionId, StreamId};
use crate::service::Core;
use crate::time::Timestamp;

use super::catalog::SessionToolScope;

/// Longer strings in a transcript item are cut to this many characters.
const MAX_TEXT: usize = 4000;

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ListStreamSessions {
        stream_id: Option<StreamId>,
        #[serde(default = "default_sessions")]
        limit: u32,
    },
    ReadSession {
        session_id: SessionId,
        #[serde(default)]
        offset: u32,
        #[serde(default = "default_items")]
        limit: u32,
    },
    SearchHistory {
        query: String,
        #[serde(default)]
        scope: HistorySearchScope,
        #[serde(default)]
        kind: HistorySearchKind,
        stream_id: Option<StreamId>,
        repository_id: Option<RepositoryId>,
        since: Option<i64>,
        #[serde(default = "default_search_limit")]
        limit: u32,
    },
}

const fn default_sessions() -> u32 {
    20
}

const fn default_items() -> u32 {
    40
}

const fn default_search_limit() -> u32 {
    15
}

pub(super) fn call(
    core: &Core,
    caller_session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    match request {
        Request::ListStreamSessions { stream_id, limit } => {
            let stream_id = super::resolve_read_stream(core, root_id, scope, stream_id)?;
            let mut sessions = serde_json::to_value(core.stream_sessions(stream_id, limit)?)?;
            // The brief is long and the same for every turn; read_session has it.
            if let Value::Array(sessions) = &mut sessions {
                for summary in sessions {
                    if let Some(Value::Object(session)) = summary.get_mut("session") {
                        let _brief = session.remove("brief");
                    }
                }
            }
            Ok(json!({ "streamId": stream_id, "sessions": sessions }))
        }
        Request::ReadSession {
            session_id,
            offset,
            limit,
        } => {
            let target_stream =
                crate::sessions::store::require_session(&*core.lock()?, session_id)?.stream_id;
            let _target = super::resolve_read_stream(core, root_id, scope, Some(target_stream))?;
            read_session_payload(core, session_id, offset, limit, true)
        }
        Request::SearchHistory {
            query,
            scope: search_scope,
            kind,
            stream_id,
            repository_id,
            since,
            limit,
        } => {
            if query.trim().is_empty() {
                return Err(CoreError::invalid("Provide a non-empty search query."));
            }
            let conn = core.lock()?;
            let is_oracle = crate::db::is_oracle_stream(&conn, root_id)?;
            if !is_oracle && search_scope == HistorySearchScope::Chats {
                return Err(CoreError::invalid(
                    "Only the Oracle can search its own past chats.",
                ));
            }
            let target_stream = match stream_id {
                Some(id) => Some(super::resolve_read_stream_on(
                    &conn,
                    root_id,
                    scope,
                    Some(id),
                )?),
                None => None,
            };
            let visibility = if is_oracle {
                SearchVisibility::Oracle {
                    oracle_stream_id: root_id,
                }
            } else if scope.cross_stream_reads {
                SearchVisibility::AllRegularStreams
            } else {
                let mut allowed = HashSet::from([root_id]);
                for descendant in crate::db::stream_descendants(&conn, root_id)? {
                    if descendant.origin != crate::domain::StreamOrigin::Oracle {
                        let _inserted = allowed.insert(descendant.id);
                    }
                }
                SearchVisibility::StreamTree(allowed)
            };
            let hits = search_on(
                &conn,
                &HistorySearchOptions {
                    query: &query,
                    scope: search_scope,
                    kind,
                    stream_id: target_stream,
                    repository_id,
                    since: since.map(Timestamp::from_millis),
                    limit,
                    exclude_session_id: Some(caller_session_id),
                    visibility,
                },
            )?;
            Ok(json!({ "query": query, "hits": hits }))
        }
    }
}

pub(crate) fn read_session_payload(
    core: &Core,
    session_id: SessionId,
    offset: u32,
    limit: u32,
    include_approvals: bool,
) -> Result<Value, CoreError> {
    let detail = core.session_detail(session_id)?;
    let total = detail.items.len();
    let start = usize::try_from(offset).unwrap_or(usize::MAX).min(total);
    let end = start
        .saturating_add(usize::try_from(limit).unwrap_or(usize::MAX))
        .min(total);
    let items = detail
        .items
        .get(start..end)
        .unwrap_or_default()
        .iter()
        .map(|record| {
            let mut value = serde_json::to_value(record)?;
            if clip(&mut value, false)
                && let Value::Object(object) = &mut value
            {
                let _previous = object.insert("clipped".to_owned(), json!(true));
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    let queued_messages = detail
        .queued_messages
        .iter()
        .map(|message| {
            let mut value = serde_json::to_value(message)?;
            if clip(&mut value, false)
                && let Value::Object(object) = &mut value
            {
                let _previous = object.insert("clipped".to_owned(), json!(true));
            }
            Ok(value)
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    let mut task_result = serde_json::to_value(detail.task_result)?;
    let _clipped = clip(&mut task_result, false);
    let mut payload = json!({
        "session": detail.summary,
        "turns": detail.turns,
        "taskResult": task_result,
        "items": items,
        "queuedMessages": queued_messages,
        "total": total,
        "nextOffset": (end < total).then_some(end),
    });
    if include_approvals && let Value::Object(object) = &mut payload {
        let (approvals, omitted, clipped) =
            recent_approvals(serde_json::to_value(detail.approvals)?);
        let _previous = object.insert("approvals".to_owned(), approvals);
        if omitted > 0 {
            let _previous = object.insert("olderApprovalsOmitted".to_owned(), json!(omitted));
        }
        if clipped {
            let _previous = object.insert("approvalsClipped".to_owned(), json!(true));
        }
    }
    Ok(payload)
}

/// Resolved approvals kept besides every pending one.
const RECENT_RESOLVED_APPROVALS: usize = 5;

/// Keeps every pending approval and the most recent resolved ones, in their
/// original order, with long text cut. Returns how many older resolved
/// approvals were left out and whether anything was cut or left out.
fn recent_approvals(approvals: Value) -> (Value, usize, bool) {
    let Value::Array(approvals) = approvals else {
        return (approvals, 0, false);
    };
    let is_pending =
        |approval: &Value| approval.get("status").and_then(Value::as_str) == Some("pending");
    let resolved = approvals.iter().filter(|a| !is_pending(a)).count();
    let omitted = resolved.saturating_sub(RECENT_RESOLVED_APPROVALS);
    let mut skipped = 0;
    let mut clipped = omitted > 0;
    let kept = approvals
        .into_iter()
        .filter(|approval| {
            if is_pending(approval) || skipped >= omitted {
                true
            } else {
                skipped += 1;
                false
            }
        })
        .map(|mut approval| {
            clipped |= clip(&mut approval, false);
            approval
        })
        .collect();
    (Value::Array(kept), omitted, clipped)
}

/// Cuts long strings in place; returns whether any were cut. Command output
/// keeps its end, where results and errors are.
fn clip(value: &mut Value, keep_end: bool) -> bool {
    match value {
        Value::String(text) => {
            let count = text.chars().count();
            if count <= MAX_TEXT {
                return false;
            }
            let kept: String = if keep_end {
                text.chars().skip(count.saturating_sub(MAX_TEXT)).collect()
            } else {
                text.chars().take(MAX_TEXT).collect()
            };
            *text = if keep_end {
                format!("…{kept}")
            } else {
                format!("{kept}…")
            };
            true
        }
        Value::Array(values) => values
            .iter_mut()
            .fold(false, |cut, value| clip(value, keep_end) | cut),
        Value::Object(object) => object.iter_mut().fold(false, |cut, (key, value)| {
            clip(value, keep_end || key == "output") | cut
        }),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}
