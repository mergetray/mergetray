//! Read-only views of other sessions. These are queries: they never
//! dispatch, write, or mark output as read.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::CoreError;
use crate::ids::{SessionId, StreamId};
use crate::service::Core;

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
}

const fn default_sessions() -> u32 {
    20
}

const fn default_items() -> u32 {
    40
}

pub(super) fn call(
    core: &Core,
    root_id: StreamId,
    cross_stream: bool,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    match request {
        Request::ListStreamSessions { stream_id, limit } => {
            let stream_id = stream_id.unwrap_or(root_id);
            if !cross_stream {
                ensure_stream_in_tree(core, root_id, stream_id)?;
            }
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
            if !cross_stream {
                let target_stream =
                    crate::sessions::store::require_session(&*core.lock()?, session_id)?.stream_id;
                ensure_stream_in_tree(core, root_id, target_stream)?;
            }
            read_session_payload(core, session_id, offset, limit, true)
        }
    }
}

fn ensure_stream_in_tree(
    core: &Core,
    root_id: StreamId,
    target_id: StreamId,
) -> Result<(), CoreError> {
    let _stream = core.control_parent(root_id, target_id).map_err(|error| {
        if matches!(error, CoreError::Invalid(_)) {
            CoreError::invalid(
                "This session can only read sessions in its own stream tree. Turn on cross-stream and automation MCP access in Settings → Agents to read other streams.",
            )
        } else {
            error
        }
    })?;
    Ok(())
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
