//! Reads Claude Code's stream-json output into MergeTray's session shape.
//!
//! One [`Normalizer`] per process turns each line into [`Observation`]s:
//! - `system/init` says which conversation and model are in use;
//! - `stream_event` text deltas stream the agent message being written;
//! - `assistant` messages carry one content block each (text, thinking, or a
//!   tool use), several per API message, in order;
//! - `user` messages carry tool results;
//! - `result` ends the turn and reports usage.
//!
//! Unknown types and fields are ignored, so newer Claude Code versions
//! degrade to fewer updates rather than errors.

use std::collections::HashMap;

use mergetray_types::sessions::{
    FileChangeKind, FileChangeSummary, ItemStatus, SessionItem, TokenCounts, TurnStatus,
};
use mergetray_types::time::Timestamp;
use serde_json::Value;

use crate::{diffs, tools};

/// Command output kept in the transcript, from the end.
const OUTPUT_LIMIT: usize = 4000;

/// What one line means for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observation {
    /// Claude is running a turn in this conversation, with this model.
    Started {
        conversation_id: String,
        model: Option<String>,
    },
    /// Active background tasks (such as `Monitor` watches) in this process.
    BackgroundTasks {
        count: usize,
    },
    QuotaRejected {
        reset: Timestamp,
    },
    /// A tool started; it's shown as running until its result arrives.
    ItemStarted {
        item_id: String,
        item: SessionItem,
    },
    /// More text of an agent message being written.
    Delta {
        item_id: String,
        delta: String,
    },
    /// A finished transcript item (or a newer version of one).
    Item {
        item_id: String,
        item: SessionItem,
    },
    /// Native constrained output from the terminal result, never transcript text.
    StructuredOutput {
        value: Value,
    },
    /// The turn ended. `usage` contains this turn's counts for each model.
    TurnEnded {
        status: TurnStatus,
        error: Option<String>,
        usage: HashMap<String, TokenCounts>,
    },
    /// A harness-predicted next user prompt emitted after a completed turn.
    PromptSuggestion {
        text: String,
    },
}

/// A tool use waiting for its result.
#[derive(Debug, Clone)]
struct PendingTool {
    name: String,
    input: Value,
}

#[derive(Debug, Default)]
pub struct Normalizer {
    /// The session's worktree, so changed paths read relative to it.
    cwd: String,
    usage: HashMap<String, TokenCounts>,
    /// The API message being streamed now.
    streaming_message: String,
    /// Content blocks seen so far per API message, which gives each block its index.
    blocks: HashMap<String, usize>,
    tools: HashMap<String, PendingTool>,
    /// Tool items finished this turn, in case the result says one was denied.
    finished: HashMap<String, SessionItem>,
    /// The latest agent text with no tool use after it: the turn's answer so far.
    answer: Option<(String, String)>,
}

fn text<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str)
}

fn number(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

impl Normalizer {
    pub fn new(cwd: &str) -> Self {
        Self {
            cwd: cwd.to_owned(),
            ..Self::default()
        }
    }

    pub fn baseline(&mut self, model_usage: &Value) {
        self.usage = Self::model_usage(Some(model_usage));
    }

    pub fn observe(&mut self, message: &Value) -> Vec<Observation> {
        // Keep child transcripts out of the parent answer, but show their tool activity.
        if let Some(parent) = text(message, "/parent_tool_use_id") {
            return self.child_activity(parent, message).into_iter().collect();
        }
        match text(message, "/type").unwrap_or_default() {
            "system" if text(message, "/subtype") == Some("init") => {
                let mut observations: Vec<_> = text(message, "/session_id")
                    .map(|id| Observation::Started {
                        conversation_id: id.to_owned(),
                        model: text(message, "/model")
                            .filter(|model| !model.is_empty())
                            .map(ToOwned::to_owned),
                    })
                    .into_iter()
                    .collect();
                if let Some(servers) = message.get("mcp_servers").and_then(Value::as_array) {
                    let status = servers
                        .iter()
                        .find(|server| text(server, "/name") == Some("mergetray"))
                        .and_then(|server| text(server, "/status"))
                        .unwrap_or("not reported");
                    if status != "connected" {
                        observations.push(Observation::Item {
                            item_id: format!("mergetray-mcp-{}", uuid::Uuid::new_v4()),
                            item: SessionItem::Warning {
                                text: format!("MergeTray tools are unavailable (Claude MCP status: {status}). Local features such as context and sub-streams cannot be used."),
                            },
                        });
                    }
                }
                observations
            }
            "rate_limit_event" if text(message, "/rate_limit_info/status") == Some("rejected") => {
                message
                    .pointer("/rate_limit_info/resetsAt")
                    .and_then(Value::as_i64)
                    .and_then(|seconds| seconds.checked_mul(1000))
                    .map(|millis| Observation::QuotaRejected {
                        reset: Timestamp::from_millis(millis),
                    })
                    .into_iter()
                    .collect()
            }
            "system" if text(message, "/subtype") == Some("background_tasks_changed") => message
                .get("tasks")
                .and_then(Value::as_array)
                .map(|tasks| Observation::BackgroundTasks { count: tasks.len() })
                .into_iter()
                .collect(),
            "system" if text(message, "/subtype") == Some("task_progress") => {
                self.task_progress(message).into_iter().collect()
            }
            "stream_event" => self.stream_event(message.get("event").unwrap_or(&Value::Null)),
            "assistant" => self.assistant(message),
            "user" => self.tool_results(message),
            "result" => self.result(message),
            "prompt_suggestion" => text(message, "/suggestion")
                .map(str::trim)
                .filter(|suggestion| !suggestion.is_empty() && suggestion.chars().count() <= 500)
                .map(|suggestion| Observation::PromptSuggestion {
                    text: suggestion.to_owned(),
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn activity(&self, parent: &str, activity: &str) -> Option<Observation> {
        let tool = self.tools.get(parent)?;
        if !matches!(tool.name.as_str(), "Agent" | "Task") {
            return None;
        }
        let description = tools::detail(Some(&tool.input), &self.cwd);
        Some(Observation::ItemStarted {
            item_id: parent.to_owned(),
            item: SessionItem::ToolCall {
                name: tool.name.clone(),
                status: ItemStatus::InProgress,
                detail: Some(description.map_or_else(
                    || activity.to_owned(),
                    |description| format!("{description} · {activity}"),
                )),
            },
        })
    }

    fn child_activity(&self, parent: &str, message: &Value) -> Option<Observation> {
        if text(message, "/type") != Some("assistant") {
            return None;
        }
        let block = message
            .pointer("/message/content")?
            .as_array()?
            .iter()
            .rev()
            .find(|block| text(block, "/type") == Some("tool_use"))?;
        let name = text(block, "/name")?;
        let detail = tools::detail(block.get("input"), &self.cwd);
        self.activity(
            parent,
            &detail.map_or_else(|| name.to_owned(), |detail| format!("{name} {detail}")),
        )
    }

    fn task_progress(&self, message: &Value) -> Option<Observation> {
        let parent = text(message, "/tool_use_id")?;
        let mut parts = Vec::new();
        if let Some(name) = text(message, "/last_tool_name") {
            parts.push(name.to_owned());
        }
        if let Some(uses) = message.pointer("/usage/tool_uses").and_then(Value::as_u64) {
            parts.push(format!("{uses} tools"));
        }
        if let Some(millis) = message
            .pointer("/usage/duration_ms")
            .and_then(Value::as_u64)
        {
            parts.push(format!("{}s", millis / 1000));
        }
        if parts.is_empty() {
            return None;
        }
        self.activity(parent, &parts.join(" · "))
    }

    fn stream_event(&mut self, event: &Value) -> Vec<Observation> {
        match text(event, "/type").unwrap_or_default() {
            "message_start" => {
                text(event, "/message/id")
                    .unwrap_or_default()
                    .clone_into(&mut self.streaming_message);
                Vec::new()
            }
            "content_block_delta" if text(event, "/delta/type") == Some("text_delta") => {
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                text(event, "/delta/text")
                    .filter(|delta| !delta.is_empty() && !self.streaming_message.is_empty())
                    .map(|delta| Observation::Delta {
                        item_id: format!("{}-{index}", self.streaming_message),
                        delta: delta.to_owned(),
                    })
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn assistant(&mut self, message: &Value) -> Vec<Observation> {
        let message_id = text(message, "/message/id").unwrap_or_default().to_owned();
        let blocks = message
            .pointer("/message/content")
            .and_then(Value::as_array)
            .map_or_default(Vec::as_slice);
        let mut observations = Vec::new();
        for block in blocks {
            let seen = self.blocks.entry(message_id.clone()).or_default();
            let item_id = format!("{message_id}-{seen}");
            *seen = seen.saturating_add(1);
            match text(block, "/type").unwrap_or_default() {
                "text" => {
                    let Some(answer) = text(block, "/text").filter(|text| !text.trim().is_empty())
                    else {
                        continue;
                    };
                    self.answer = Some((item_id.clone(), answer.to_owned()));
                    observations.push(Observation::Item {
                        item_id,
                        item: SessionItem::AgentMessage {
                            text: answer.to_owned(),
                            final_answer: false,
                        },
                    });
                }
                "thinking" => {
                    if let Some(summary) =
                        text(block, "/thinking").filter(|text| !text.trim().is_empty())
                    {
                        observations.push(Observation::Item {
                            item_id,
                            item: SessionItem::Reasoning {
                                summary: summary.to_owned(),
                            },
                        });
                    }
                }
                "tool_use" => {
                    self.answer = None;
                    observations.extend(self.tool_use(block));
                }
                _ => {}
            }
        }
        observations
    }

    fn tool_use(&mut self, block: &Value) -> Option<Observation> {
        let id = text(block, "/id")?.to_owned();
        let name = text(block, "/name").unwrap_or("a tool").to_owned();
        let input = block.get("input").cloned().unwrap_or(Value::Null);
        // Finished as soon as they're asked for: nothing more to show.
        match name.as_str() {
            "TodoWrite" => {
                return Some(Observation::Item {
                    item_id: id,
                    item: SessionItem::Plan {
                        text: plan_text(&input),
                    },
                });
            }
            "WebSearch" => {
                return Some(Observation::Item {
                    item_id: id,
                    item: SessionItem::WebSearch {
                        query: text(&input, "/query").unwrap_or_default().to_owned(),
                    },
                });
            }
            _ => {}
        }
        let item = self.tool_item(&name, &input, ItemStatus::InProgress, &Value::Null, "")?;
        let _previous = self.tools.insert(id.clone(), PendingTool { name, input });
        Some(Observation::ItemStarted { item_id: id, item })
    }

    /// The transcript item for a tool, by what it does. `details` is the tool's
    /// own result (`tool_use_result`) once it has one.
    fn tool_item(
        &self,
        name: &str,
        input: &Value,
        status: ItemStatus,
        details: &Value,
        output: &str,
    ) -> Option<SessionItem> {
        Some(match name {
            "Bash" => {
                let (output, output_truncated) = tail(output, OUTPUT_LIMIT);
                SessionItem::Command {
                    command: text(input, "/command").unwrap_or_default().to_owned(),
                    description: text(input, "/description")
                        .map(str::trim)
                        .filter(|description| !description.is_empty())
                        .map(str::to_owned),
                    cwd: self.cwd.clone(),
                    status,
                    exit_code: None,
                    output,
                    output_truncated,
                }
            }
            "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
                let path = text(input, "/file_path").or_else(|| text(input, "/notebook_path"))?;
                let created = text(details, "/type") == Some("create");
                // A failed edit changed nothing; a running or finished one is counted.
                let diff = match status {
                    ItemStatus::Failed | ItemStatus::Declined => String::new(),
                    ItemStatus::InProgress | ItemStatus::Completed => details
                        .get("structuredPatch")
                        .and_then(diffs::from_hunks)
                        .unwrap_or_else(|| edit_diff(name, input)),
                };
                let (additions, deletions) = diffs::counts(&diff);
                SessionItem::FileChange {
                    changes: vec![FileChangeSummary {
                        path: tools::relative(path, &self.cwd),
                        kind: if created {
                            FileChangeKind::Add
                        } else {
                            FileChangeKind::Update
                        },
                        additions,
                        deletions,
                        diff: diffs::keep(&diff),
                    }],
                    status,
                }
            }
            _ => SessionItem::ToolCall {
                name: name.to_owned(),
                status,
                detail: tools::detail(Some(input), &self.cwd),
            },
        })
    }

    fn tool_results(&mut self, message: &Value) -> Vec<Observation> {
        let Some(blocks) = message
            .pointer("/message/content")
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };
        // Claude adds the tool's own result next to the message (one tool per message).
        let details = message.get("tool_use_result").unwrap_or(&Value::Null);
        let mut observations = Vec::new();
        for block in blocks {
            if text(block, "/type") != Some("tool_result") {
                continue;
            }
            let Some(id) = text(block, "/tool_use_id") else {
                continue;
            };
            let Some(tool) = self.tools.remove(id) else {
                continue;
            };
            let failed = block.get("is_error").and_then(Value::as_bool) == Some(true);
            let output = match (text(details, "/stdout"), text(details, "/stderr")) {
                (Some(stdout), stderr) if !failed => [stdout, stderr.unwrap_or_default()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => result_text(block.get("content")),
            };
            let status = if failed {
                ItemStatus::Failed
            } else {
                ItemStatus::Completed
            };
            if let Some(item) = self.tool_item(&tool.name, &tool.input, status, details, &output) {
                let _previous = self.finished.insert(id.to_owned(), item.clone());
                observations.push(Observation::Item {
                    item_id: id.to_owned(),
                    item,
                });
            }
            if !failed && let Some(parts) = block.get("content").and_then(Value::as_array) {
                observations.extend(
                    parts
                        .iter()
                        .enumerate()
                        .filter_map(|(index, part)| tool_image(id, index, part)),
                );
            }
        }
        observations
    }

    /// A process exit or turn result ends tools that never reported a result.
    pub fn finish_pending_tools(&mut self) -> Vec<Observation> {
        let mut observations = Vec::new();
        // Tools that never got a result didn't finish.
        let unfinished: Vec<(String, PendingTool)> = self.tools.drain().collect();
        for (id, tool) in unfinished {
            if let Some(item) = self.tool_item(
                &tool.name,
                &tool.input,
                ItemStatus::Failed,
                &Value::Null,
                "",
            ) {
                observations.push(Observation::Item { item_id: id, item });
            }
        }
        observations
    }

    fn result(&mut self, message: &Value) -> Vec<Observation> {
        let mut observations = Vec::new();
        // Tools denied by permission rules or declined by the person.
        for denial in message
            .get("permission_denials")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = text(denial, "/tool_use_id") else {
                continue;
            };
            if let Some(item) = self.finished.remove(id).map(declined) {
                observations.push(Observation::Item {
                    item_id: id.to_owned(),
                    item,
                });
            }
        }
        observations.extend(self.finish_pending_tools());
        let failed = message.get("is_error").and_then(Value::as_bool) == Some(true)
            || text(message, "/subtype").is_some_and(|subtype| subtype != "success");
        let error = failed.then(|| {
            text(message, "/result")
                .filter(|text| !text.trim().is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| {
                    let errors: Vec<&str> = message
                        .get("errors")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    (!errors.is_empty()).then(|| errors.join("\n"))
                })
                .unwrap_or_else(|| {
                    format!(
                        "Claude Code's turn ended with {}.",
                        text(message, "/subtype").unwrap_or("an error")
                    )
                })
        });
        if let (false, Some((item_id, answer))) = (failed, self.answer.take()) {
            observations.push(Observation::Item {
                item_id,
                item: SessionItem::AgentMessage {
                    text: answer,
                    final_answer: true,
                },
            });
        }
        if !failed && let Some(value) = message.get("structured_output") {
            observations.push(Observation::StructuredOutput {
                value: value.clone(),
            });
        }
        observations.push(Observation::TurnEnded {
            status: if failed {
                TurnStatus::Failed
            } else {
                TurnStatus::Completed
            },
            error,
            usage: self.turn_usage(message.get("modelUsage")),
        });
        self.answer = None;
        self.blocks.clear();
        self.finished.clear();
        observations
    }

    /// Growth since this process's startup snapshot or its previous result.
    fn turn_usage(&mut self, model_usage: Option<&Value>) -> HashMap<String, TokenCounts> {
        let totals = Self::model_usage(model_usage);
        let mut used = totals.clone();
        for (model, total) in &mut used {
            if let Some(previous) = self.usage.get(model) {
                *total = total.minus(*previous);
            }
        }
        self.usage.extend(totals);
        used
    }

    fn model_usage(model_usage: Option<&Value>) -> HashMap<String, TokenCounts> {
        let mut used = HashMap::new();
        for (model, usage) in model_usage.and_then(Value::as_object).into_iter().flatten() {
            let cache_read = number(usage, "cacheReadInputTokens");
            let total = TokenCounts {
                input: number(usage, "inputTokens")
                    .saturating_add(number(usage, "cacheCreationInputTokens"))
                    .saturating_add(cache_read),
                cached_input: cache_read,
                output: number(usage, "outputTokens"),
                reasoning: number(usage, "thinkingTokens"),
            };
            let _previous = used.insert(model.clone(), total);
        }
        used
    }
}

fn declined(item: SessionItem) -> SessionItem {
    match item {
        SessionItem::Command {
            command,
            description,
            cwd,
            exit_code,
            output,
            output_truncated,
            ..
        } => SessionItem::Command {
            command,
            description,
            cwd,
            status: ItemStatus::Declined,
            exit_code,
            output,
            output_truncated,
        },
        SessionItem::FileChange { changes, .. } => SessionItem::FileChange {
            changes: changes
                .into_iter()
                .map(|change| FileChangeSummary {
                    additions: 0,
                    deletions: 0,
                    diff: None,
                    ..change
                })
                .collect(),
            status: ItemStatus::Declined,
        },
        SessionItem::ToolCall { name, detail, .. } => SessionItem::ToolCall {
            name,
            status: ItemStatus::Declined,
            detail,
        },
        other @ (SessionItem::Warning { .. }
        | SessionItem::Acknowledgement { .. }
        | SessionItem::UserMessage { .. }
        | SessionItem::AgentMessage { .. }
        | SessionItem::Reasoning { .. }
        | SessionItem::TurnDiff { .. }
        | SessionItem::ToolImage { .. }
        | SessionItem::Plan { .. }
        | SessionItem::WebSearch { .. }) => other,
    }
}

fn tool_image(id: &str, index: usize, part: &Value) -> Option<Observation> {
    if text(part, "/type")? != "image" || text(part, "/source/type")? != "base64" {
        return None;
    }
    let mime = text(part, "/source/media_type")?;
    let data = text(part, "/source/data")?;
    if !matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) || data.is_empty()
        || data.len() > 8 * 1024 * 1024
    {
        return None;
    }
    let source = format!("tool-image:{id}:{index}");
    Some(Observation::Item {
        item_id: source.clone(),
        item: SessionItem::ToolImage {
            source,
            data_url: format!("data:{mime};base64,{data}"),
        },
    })
}

/// A tool result's text: a string, or text blocks.
fn result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| text(block, "/text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A to-do list as plain lines: done, in progress, or still to do.
fn plan_text(input: &Value) -> String {
    input
        .get("todos")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|todo| {
            let content = text(todo, "/content")?;
            let mark = match text(todo, "/status") {
                Some("completed") => "✓",
                Some("in_progress") => "→",
                _ => "·",
            };
            Some(format!("{mark} {content}"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The diff an edit tool was asked to make, from its arguments alone.
fn edit_diff(name: &str, input: &Value) -> String {
    match name {
        "Edit" => diffs::replacement(
            text(input, "/old_string").unwrap_or_default(),
            text(input, "/new_string").unwrap_or_default(),
        ),
        "MultiEdit" => input
            .get("edits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|edit| {
                diffs::replacement(
                    text(edit, "/old_string").unwrap_or_default(),
                    text(edit, "/new_string").unwrap_or_default(),
                )
            })
            .collect(),
        "Write" => diffs::replacement("", text(input, "/content").unwrap_or_default()),
        "NotebookEdit" => diffs::replacement("", text(input, "/new_source").unwrap_or_default()),
        _ => String::new(),
    }
}

/// The last `limit` bytes of `text`, cut at a character boundary.
pub fn tail(text: &str, limit: usize) -> (String, bool) {
    if text.len() <= limit {
        return (text.to_owned(), false);
    }
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start = start.saturating_add(1);
    }
    (text.get(start..).unwrap_or_default().to_owned(), true)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn assistant(id: &str, block: &Value) -> Value {
        json!({ "type": "assistant", "parent_tool_use_id": null,
            "message": { "id": id, "content": [block] } })
    }

    fn result(model_usage: &Value) -> Value {
        json!({ "type": "result", "subtype": "success", "is_error": false, "result": "done",
            "permission_denials": [], "modelUsage": model_usage })
    }

    #[test]
    fn streamed_text_becomes_the_answer_and_usage_reports_turn_growth() {
        let mut n = Normalizer::new("/w");
        let _none = n.observe(&json!({ "type": "stream_event",
            "event": { "type": "message_start", "message": { "id": "m2" } } }));
        assert_eq!(
            n.observe(
                &json!({ "type": "stream_event", "event": { "type": "content_block_delta",
                "index": 1, "delta": { "type": "text_delta", "text": "Do" } } })
            ),
            [Observation::Delta {
                item_id: "m2-1".to_owned(),
                delta: "Do".to_owned()
            }]
        );
        let _thinking = n.observe(&assistant(
            "m2",
            &json!({ "type": "thinking", "thinking": "" }),
        ));
        assert_eq!(
            n.observe(&assistant("m2", &json!({ "type": "text", "text": "Done" }))),
            [Observation::Item {
                item_id: "m2-1".to_owned(),
                item: SessionItem::AgentMessage {
                    text: "Done".to_owned(),
                    final_answer: false
                }
            }],
            "the streamed text and the finished message share an id"
        );
        n.baseline(&json!({ "claude-opus-5-5": { "inputTokens": 10 } }));
        let ended = n.observe(&result(&json!({ "claude-opus-5-5": {
            "inputTokens": 20, "cacheCreationInputTokens": 20, "cacheReadInputTokens": 70,
            "outputTokens": 5, "thinkingTokens": 2 } })));
        assert_eq!(
            ended.first(),
            Some(&Observation::Item {
                item_id: "m2-1".to_owned(),
                item: SessionItem::AgentMessage {
                    text: "Done".to_owned(),
                    final_answer: true
                }
            })
        );
        let Some(Observation::TurnEnded { status, usage, .. }) = ended.last() else {
            panic!("expected the turn to end: {ended:?}");
        };
        assert_eq!(*status, TurnStatus::Completed);
        assert_eq!(
            usage.get("claude-opus-5-5"),
            Some(&TokenCounts {
                input: 100,
                cached_input: 70,
                output: 5,
                reasoning: 2
            })
        );
        // The next result counts only growth within this process.
        let next = n.observe(&result(&json!({ "claude-opus-5-5": {
            "inputTokens": 25, "cacheCreationInputTokens": 20, "cacheReadInputTokens": 70,
            "outputTokens": 9, "thinkingTokens": 2 } })));
        let Some(Observation::TurnEnded { usage, .. }) = next.last() else {
            panic!("expected the turn to end: {next:?}");
        };
        assert_eq!(
            usage.get("claude-opus-5-5"),
            Some(&TokenCounts {
                input: 5,
                cached_input: 0,
                output: 4,
                reasoning: 0
            })
        );
    }

    #[test]
    fn subagent_activity_updates_its_running_tool_without_becoming_the_answer() {
        let mut n = Normalizer::new("/w");
        let _started = n.observe(&assistant(
            "m1",
            &json!({
                "type": "tool_use", "id": "agent", "name": "Agent",
                "input": { "description": "Find callers" }
            }),
        ));
        let mut child = assistant(
            "inner",
            &json!({
                "type": "tool_use", "id": "read", "name": "Read",
                "input": { "file_path": "/w/src/main.rs" }
            }),
        );
        child["parent_tool_use_id"] = json!("agent");
        assert_eq!(
            n.observe(&child),
            [Observation::ItemStarted {
                item_id: "agent".to_owned(),
                item: SessionItem::ToolCall {
                    name: "Agent".to_owned(),
                    status: ItemStatus::InProgress,
                    detail: Some("Find callers · Read src/main.rs".to_owned()),
                }
            }]
        );
        let progress = json!({ "type": "system", "subtype": "task_progress",
            "task_id": "task", "tool_use_id": "agent", "description": "Find callers",
            "last_tool_name": "Grep", "usage": { "tool_uses": 3, "duration_ms": 12000,
                "total_tokens": 1500 } });
        assert_eq!(
            n.observe(&progress),
            [Observation::ItemStarted {
                item_id: "agent".to_owned(),
                item: SessionItem::ToolCall {
                    name: "Agent".to_owned(),
                    status: ItemStatus::InProgress,
                    detail: Some("Find callers · Grep · 3 tools · 12s".to_owned()),
                }
            }]
        );
        // Neither child answers nor results may finish the parent's turn.
        child["message"]["content"] = json!([{ "type": "text", "text": "inner answer" }]);
        assert!(n.observe(&child).is_empty());
        assert!(n.observe(&result(&json!({}))).iter().all(|o| !matches!(
            o,
            Observation::Item {
                item: SessionItem::AgentMessage { .. },
                ..
            }
        )));
        // Late progress must not revive a finished tool.
        assert!(n.observe(&progress).is_empty());
    }

    #[test]
    fn commands_keep_the_agents_own_description() {
        let mut n = Normalizer::new("/w");
        let started = |n: &mut Normalizer, id: &str, input: Value| {
            let observed = n.observe(&assistant(
                "m1",
                &json!({ "type": "tool_use", "id": id, "name": "Bash", "input": input }),
            ));
            match observed.as_slice() {
                [
                    Observation::ItemStarted {
                        item: SessionItem::Command { description, .. },
                        ..
                    },
                ] => description.clone(),
                other => panic!("expected a started command: {other:?}"),
            }
        };
        assert_eq!(
            started(
                &mut n,
                "t1",
                json!({ "command": "cargo test", "description": "Run the tests" })
            ),
            Some("Run the tests".to_owned())
        );
        assert_eq!(started(&mut n, "t2", json!({ "command": "ls" })), None);
        assert_eq!(
            started(
                &mut n,
                "t3",
                json!({ "command": "ls", "description": "  " })
            ),
            None,
            "a blank description is no description"
        );
    }

    #[test]
    fn denied_tools_and_failed_turns_say_so() {
        let mut n = Normalizer::new("/w");
        let _started = n.observe(&assistant(
            "m1",
            &json!({ "type": "tool_use", "id": "t1", "name": "Bash",
            "input": { "command": "git push" } }),
        ));
        let _denied = n.observe(&json!({ "type": "user", "message": { "content": [{
            "type": "tool_result", "tool_use_id": "t1", "is_error": true,
            "content": "Permission to use Bash has been denied." }] } }));
        let _hanging = n.observe(&assistant(
            "m2",
            &json!({ "type": "tool_use", "id": "t2", "name": "Read",
            "input": { "file_path": "/w/a" } }),
        ));
        let ended = n.observe(
            &json!({ "type": "result", "subtype": "success", "is_error": true,
            "result": "API Error: 529 overloaded",
            "permission_denials": [{ "tool_name": "Bash", "tool_use_id": "t1" }] }),
        );
        assert!(ended.contains(&Observation::Item {
            item_id: "t1".to_owned(),
            item: SessionItem::Command {
                command: "git push".to_owned(),
                description: None,
                cwd: "/w".to_owned(),
                status: ItemStatus::Declined,
                exit_code: None,
                output: "Permission to use Bash has been denied.".to_owned(),
                output_truncated: false
            }
        }));
        assert!(ended.contains(&Observation::Item {
            item_id: "t2".to_owned(),
            item: SessionItem::ToolCall {
                name: "Read".to_owned(),
                status: ItemStatus::Failed,
                detail: Some("a".to_owned()),
            }
        }));
        assert_eq!(
            ended.last(),
            Some(&Observation::TurnEnded {
                status: TurnStatus::Failed,
                error: Some("API Error: 529 overloaded".to_owned()),
                usage: HashMap::new()
            })
        );
    }

    #[test]
    fn tool_image_guardrails_reject_unsafe_or_invalid_payloads_and_error_results() {
        let image_part = |mime: &str, data: &str| {
            json!({
                "type": "image",
                "source": { "type": "base64", "media_type": mime, "data": data }
            })
        };

        for mime in ["image/png", "image/jpeg", "image/gif", "image/webp"] {
            assert_eq!(
                tool_image("t1", 0, &image_part(mime, "c2hvdA==")),
                Some(Observation::Item {
                    item_id: "tool-image:t1:0".to_owned(),
                    item: SessionItem::ToolImage {
                        source: "tool-image:t1:0".to_owned(),
                        data_url: format!("data:{mime};base64,c2hvdA=="),
                    },
                }),
                "expected {mime} to be accepted"
            );
        }

        // Unsupported MIME types (especially SVG) must be rejected.
        for mime in ["image/svg+xml", "text/html", "application/octet-stream"] {
            assert_eq!(
                tool_image("t1", 0, &image_part(mime, "PHN2Zz48L3N2Zz4=")),
                None,
                "expected {mime} to be rejected"
            );
        }

        // Empty and oversized (> 8 MiB) base64 payloads must be rejected.
        assert_eq!(tool_image("t1", 0, &image_part("image/png", "")), None);
        let oversized = "A".repeat(8 * 1024 * 1024 + 1);
        assert_eq!(
            tool_image("t1", 0, &image_part("image/png", &oversized)),
            None
        );

        // Error tool results must not emit tool images even when the image block is valid.
        let mut n = Normalizer::new("/w");
        let _started = n.observe(&assistant(
            "m1",
            &json!({
                "type": "tool_use",
                "id": "t-err",
                "name": "mcp__browser__screenshot",
                "input": {}
            }),
        ));
        let observations = n.observe(&json!({
            "type": "user",
            "message": {
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": "t-err",
                    "is_error": true,
                    "content": [
                        { "type": "text", "text": "capture failed" },
                        image_part("image/png", "c2hvdA==")
                    ]
                }]
            }
        }));
        assert!(
            observations.iter().all(|obs| !matches!(
                obs,
                Observation::Item {
                    item: SessionItem::ToolImage { .. },
                    ..
                }
            )),
            "errored tool result must not emit ToolImage: {observations:?}"
        );
    }

    #[test]
    fn background_tasks_changed_reports_active_task_count() {
        let mut n = Normalizer::new("/w");
        assert_eq!(
            n.observe(&json!({
                "type": "system",
                "subtype": "background_tasks_changed",
                "tasks": [
                    { "task_id": "t1", "task_type": "local_bash", "description": "Watch deploy" }
                ]
            })),
            [Observation::BackgroundTasks { count: 1 }]
        );
        assert_eq!(
            n.observe(&json!({
                "type": "system",
                "subtype": "background_tasks_changed",
                "tasks": []
            })),
            [Observation::BackgroundTasks { count: 0 }]
        );
        assert!(
            n.observe(&json!({
                "type": "system",
                "subtype": "background_tasks_changed",
                "tasks": "unexpected"
            }))
            .is_empty()
        );
    }
}
