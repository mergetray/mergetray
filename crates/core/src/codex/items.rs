//! Normalizing Codex thread items and statuses into MergeTray's shapes.

use mergetray_types::sessions::{
    FileChangeKind, FileChangeSummary, ItemStatus, SessionItem, TurnStatus,
};
use serde_json::Value;

use crate::sessions::{diffs, tools};

/// Keep at most this much command output per item (the end, where errors are).
const MAX_OUTPUT_CHARS: usize = 8_000;

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub(crate) fn item_status(value: Option<&Value>) -> ItemStatus {
    match value.and_then(Value::as_str) {
        Some("completed") => ItemStatus::Completed,
        Some("failed") => ItemStatus::Failed,
        Some("declined") => ItemStatus::Declined,
        _ => ItemStatus::InProgress,
    }
}

pub(crate) fn turn_status(value: Option<&Value>) -> TurnStatus {
    match value.and_then(Value::as_str) {
        Some("completed") => TurnStatus::Completed,
        Some("interrupted") => TurnStatus::Interrupted,
        Some("failed") => TurnStatus::Failed,
        _ => TurnStatus::InProgress,
    }
}

/// A failed turn's error message. Codex's own message for a rejected sign-in
/// reads like a bad API key even for a `ChatGPT` sign-in; it's usually a token
/// that expired, or that another Codex app sharing `~/.codex/auth.json`
/// renewed, and Codex renews it on its own.
pub(crate) fn turn_error(turn: &Value) -> Option<String> {
    let error = turn.pointer("/turn/error")?;
    let message = error.get("message").and_then(Value::as_str)?;
    if error.get("codexErrorInfo").and_then(Value::as_str) == Some("unauthorized") {
        return Some(format!(
            "Codex's sign-in was rejected. This usually passes on its own once Codex renews it; \
             send the message again, and run `codex login` if it keeps happening. ({message})"
        ));
    }
    // Signed out, Codex sends the request anyway and reports the missing header.
    if message.contains("Missing bearer or basic authentication") {
        return Some(format!(
            "Codex isn't signed in. Run `codex login` in a terminal on the computer running this \
             stream, then send your message again. ({message})"
        ));
    }
    Some(message.to_owned())
}

/// The last `max` characters of `text`, and whether anything was cut.
fn tail(text: &str, max: usize) -> (String, bool) {
    let count = text.chars().count();
    if count <= max {
        return (text.to_owned(), false);
    }
    (text.chars().skip(count - max).collect(), true)
}

/// Converts a Codex `ThreadItem` into a [`SessionItem`]. Returns the item id and
/// the item, or `None` for kinds MergeTray doesn't keep.
pub(crate) fn normalize(item: &Value) -> Option<(String, SessionItem)> {
    let id = item.get("id").and_then(Value::as_str)?.to_owned();
    let normalized = match item.get("type").and_then(Value::as_str)? {
        "userMessage" => {
            let parts = item.get("content").and_then(Value::as_array)?;
            let text = parts
                .iter()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            // Codex echoes a spoken turn with its note; keep only the words.
            SessionItem::UserMessage {
                text: crate::voice::note::strip(&text).into_owned(),
            }
        }
        "agentMessage" => SessionItem::AgentMessage {
            text: text(item, "text"),
            final_answer: item.get("phase").and_then(Value::as_str) == Some("final_answer"),
        },
        "reasoning" => {
            let summary = item
                .get("summary")
                .and_then(Value::as_array)
                .map_or_default(|parts| {
                    parts
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n\n")
                });
            if summary.trim().is_empty() {
                return None;
            }
            SessionItem::Reasoning { summary }
        }
        "commandExecution" => {
            let (output, output_truncated) = tail(
                item.get("aggregatedOutput")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                MAX_OUTPUT_CHARS,
            );
            SessionItem::Command {
                command: text(item, "command"),
                cwd: text(item, "cwd"),
                status: item_status(item.get("status")),
                exit_code: item
                    .get("exitCode")
                    .and_then(Value::as_i64)
                    .and_then(|code| i32::try_from(code).ok()),
                output,
                output_truncated,
            }
        }
        "fileChange" => file_change(item),
        "plan" => SessionItem::Plan {
            text: text(item, "text"),
        },
        "mcpToolCall" => SessionItem::ToolCall {
            name: format!("{}.{}", text(item, "server"), text(item, "tool")),
            status: item_status(item.get("status")),
            detail: tools::detail(item.get("arguments"), &text(item, "cwd")),
        },
        "dynamicToolCall" => SessionItem::ToolCall {
            name: text(item, "tool"),
            status: item_status(item.get("status")),
            detail: tools::detail(item.get("arguments"), &text(item, "cwd")),
        },
        "webSearch" => SessionItem::WebSearch {
            query: text(item, "query"),
        },
        _ => return None,
    };
    Some((id, normalized))
}

/// A `fileChange` item: each file with its diff counts.
fn file_change(item: &Value) -> SessionItem {
    SessionItem::FileChange {
        changes: item
            .get("changes")
            .and_then(Value::as_array)
            .map_or_default(|changes| changes.iter().map(file_change_summary).collect()),
        status: item_status(item.get("status")),
    }
}

/// One changed file. Codex's `diff` is a unified diff for an update, and the
/// file's content for an added or deleted file.
fn file_change_summary(change: &Value) -> FileChangeSummary {
    let kind = match change
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(Value::as_str)
    {
        Some("add") => FileChangeKind::Add,
        Some("delete") => FileChangeKind::Delete,
        _ => FileChangeKind::Update,
    };
    let raw = change
        .get("diff")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let diff = match kind {
        FileChangeKind::Add => diffs::replacement("", raw),
        FileChangeKind::Delete => diffs::replacement(raw, ""),
        FileChangeKind::Update => raw.to_owned(),
    };
    let (additions, deletions) = diffs::counts(&diff);
    FileChangeSummary {
        path: text(change, "path"),
        kind,
        additions,
        deletions,
        diff: diffs::keep(&diff),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn added_and_deleted_files_keep_patch_like_content_literal() {
        for (kind, counts, expected) in [
            ("add", (3, 0), "+--- title\n++++ title\n+@@ heading\n"),
            ("delete", (0, 3), "---- title\n-+++ title\n-@@ heading\n"),
        ] {
            let change = file_change_summary(&json!({
                "path": "notes.md", "kind": { "type": kind },
                "diff": "--- title\n+++ title\n@@ heading\n"
            }));
            assert_eq!((change.additions, change.deletions), counts, "{kind}");
            assert_eq!(change.diff.as_deref(), Some(expected));
        }
    }
}
