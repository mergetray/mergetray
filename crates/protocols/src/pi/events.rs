//! Reads Pi's RPC session events into MergeTray's session shape.
//!
//! One [`Normalizer`] per process turns each event into the same
//! [`Observation`]s Claude Code's stream-json becomes:
//! - `message_update` text deltas stream the agent message being written
//!   (`<message>-<contentIndex>`, the id its finished text gets);
//! - `message_end` is the authoritative assistant message: its text, thinking,
//!   the model that wrote it, and that response's usage;
//! - `tool_execution_start`/`_end` bracket a tool call. A call that ends as an
//!   error without `durationMs` never ran: an extension blocked it (the person
//!   declined it in MergeTray, or another extension refused it);
//! - `agent_settled` is the only sign Pi won't continue on its own (retries,
//!   steering, and queued messages come before it), so it ends the turn.
//!
//! Pi reports a provider failure as an assistant message with `stopReason:
//! "error"`; a later successful message (an automatic retry) clears it.
//! Unknown events and fields are ignored, so newer Pi versions degrade to
//! fewer updates rather than errors.

use std::collections::HashMap;

use mergetray_types::sessions::{
    FileChangeKind, FileChangeSummary, ItemStatus, SessionItem, TokenCounts, TurnStatus,
};
use serde_json::Value;

use crate::claude::stream::{Observation, tail};
use crate::{diffs, tools};

/// Command output kept in the transcript, from the end.
const OUTPUT_LIMIT: usize = 4000;

/// A tool call waiting for its result.
#[derive(Debug, Clone)]
struct PendingTool {
    name: String,
    input: Value,
}

#[derive(Debug, Default)]
pub struct Normalizer {
    /// The session's worktree; Pi's tools resolve relative paths against it.
    cwd: String,
    /// The assistant message being written now: the prefix of its item ids.
    message: Option<String>,
    tools: HashMap<String, PendingTool>,
    /// The latest agent text with no tool call after it: the turn's answer so far.
    answer: Option<(String, String)>,
    /// Why the turn is failing, unless something after it succeeds.
    error: Option<String>,
    aborted: bool,
    /// This turn's counts for each `provider/model`.
    usage: HashMap<String, TokenCounts>,
}

fn text<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str)
}

fn number(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// The `provider/model` an assistant message names, as `--model` takes it.
pub fn model_id(provider: Option<&str>, model: Option<&str>) -> Option<String> {
    let model = model.filter(|model| !model.is_empty())?;
    Some(match provider.filter(|provider| !provider.is_empty()) {
        Some(provider) => format!("{provider}/{model}"),
        None => model.to_owned(),
    })
}

/// A tool result's text blocks.
fn result_text(result: &Value) -> String {
    result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|block| text(block, "/text"))
        .collect::<Vec<_>>()
        .join("\n")
}

impl Normalizer {
    pub fn new(cwd: &str) -> Self {
        Self {
            cwd: cwd.to_owned(),
            ..Self::default()
        }
    }

    pub fn observe(&mut self, event: &Value) -> Vec<Observation> {
        // A call another tool made (a codemode script): its caller stands for it.
        if event
            .get("parentToolCallId")
            .is_some_and(|parent| !parent.is_null())
        {
            return Vec::new();
        }
        match text(event, "/type").unwrap_or_default() {
            "message_start" if text(event, "/message/role") == Some("assistant") => {
                self.message = Some(format!("pi-{}", uuid::Uuid::now_v7().simple()));
                Vec::new()
            }
            "message_update" => self.update(event),
            "message_end" if text(event, "/message/role") == Some("assistant") => {
                self.assistant(event.get("message").unwrap_or(&Value::Null))
            }
            "tool_execution_start" => self.tool_started(event).into_iter().collect(),
            "tool_execution_end" => self.tool_ended(event).into_iter().collect(),
            "auto_retry_end" if event.get("success").and_then(Value::as_bool) == Some(false) => {
                self.error = text(event, "/finalError")
                    .map(ToOwned::to_owned)
                    .or_else(|| self.error.take());
                Vec::new()
            }
            "agent_settled" => {
                self.aborted |= event.get("aborted").and_then(Value::as_bool) == Some(true);
                self.settled()
            }
            _ => Vec::new(),
        }
    }

    fn update(&self, event: &Value) -> Vec<Observation> {
        let update = event.get("assistantMessageEvent").unwrap_or(&Value::Null);
        if text(update, "/type") != Some("text_delta") {
            return Vec::new();
        }
        let (Some(message), Some(delta)) = (
            self.message.as_deref(),
            text(update, "/delta").filter(|delta| !delta.is_empty()),
        ) else {
            return Vec::new();
        };
        let index = update
            .get("contentIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        vec![Observation::Delta {
            item_id: format!("{message}-{index}"),
            delta: delta.to_owned(),
        }]
    }

    fn assistant(&mut self, message: &Value) -> Vec<Observation> {
        let prefix = self
            .message
            .take()
            .unwrap_or_else(|| format!("pi-{}", uuid::Uuid::now_v7().simple()));
        let mut observations = Vec::new();
        let blocks = message
            .get("content")
            .and_then(Value::as_array)
            .map_or_default(Vec::as_slice);
        for (index, block) in blocks.iter().enumerate() {
            let item_id = format!("{prefix}-{index}");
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
                "toolCall" => self.answer = None,
                _ => {}
            }
        }
        if let (Some(model), Some(usage)) = (
            model_id(text(message, "/provider"), text(message, "/model")),
            message.get("usage"),
        ) {
            let cache_read = number(usage, "cacheRead");
            let counts = TokenCounts {
                input: number(usage, "input")
                    .saturating_add(number(usage, "cacheWrite"))
                    .saturating_add(cache_read),
                cached_input: cache_read,
                output: number(usage, "output"),
                reasoning: number(usage, "reasoning"),
            };
            let total = self.usage.entry(model).or_default();
            *total = TokenCounts {
                input: total.input.saturating_add(counts.input),
                cached_input: total.cached_input.saturating_add(counts.cached_input),
                output: total.output.saturating_add(counts.output),
                reasoning: total.reasoning.saturating_add(counts.reasoning),
            };
        }
        match text(message, "/stopReason") {
            Some("error") => {
                self.error = Some(
                    text(message, "/errorMessage")
                        .filter(|error| !error.trim().is_empty())
                        .unwrap_or("Pi's model request failed.")
                        .to_owned(),
                );
            }
            Some("aborted") => self.aborted = true,
            _ => self.error = None,
        }
        observations
    }

    fn tool_started(&mut self, event: &Value) -> Option<Observation> {
        let id = text(event, "/toolCallId")?.to_owned();
        let name = text(event, "/toolName").unwrap_or("a tool").to_owned();
        // The question form represents this tool call in the transcript.
        if name == "mergetray_ask_user" {
            return None;
        }
        let input = event.get("args").cloned().unwrap_or(Value::Null);
        let tool = PendingTool { name, input };
        let item = self.tool_item(&tool, ItemStatus::InProgress, &Value::Null);
        let _previous = self.tools.insert(id.clone(), tool);
        Some(Observation::ItemStarted { item_id: id, item })
    }

    fn tool_ended(&mut self, event: &Value) -> Option<Observation> {
        let id = text(event, "/toolCallId")?;
        let tool = self.tools.remove(id)?;
        let result = event.get("result").unwrap_or(&Value::Null);
        let status = if event.get("isError").and_then(Value::as_bool) != Some(true) {
            ItemStatus::Completed
        } else if event.get("durationMs").is_none_or(Value::is_null) {
            ItemStatus::Declined
        } else {
            ItemStatus::Failed
        };
        Some(Observation::Item {
            item_id: id.to_owned(),
            item: self.tool_item(&tool, status, result),
        })
    }

    /// The transcript item for a tool, by what it does; `result` is Pi's
    /// result for it once it has one.
    fn tool_item(&self, tool: &PendingTool, status: ItemStatus, result: &Value) -> SessionItem {
        let input = &tool.input;
        let path = text(input, "/path").unwrap_or_default();
        let changed = |kind, diff: String| {
            let (additions, deletions) = diffs::counts(&diff);
            SessionItem::FileChange {
                changes: vec![FileChangeSummary {
                    path: tools::relative(path, &self.cwd),
                    kind,
                    additions,
                    deletions,
                    diff: diffs::keep(&diff),
                }],
                status,
            }
        };
        // A failed or blocked change changed nothing.
        let unchanged = matches!(status, ItemStatus::Failed | ItemStatus::Declined);
        match tool.name.as_str() {
            // `mergetray_run` is MergeTray's sandboxed stand-in for `bash`.
            "bash" | "mergetray_run" => {
                let (output, output_truncated) = tail(&result_text(result), OUTPUT_LIMIT);
                let exit_code = result
                    .pointer("/structuredContent/exit_code")
                    .or_else(|| result.pointer("/details/exitCode"))
                    .and_then(Value::as_i64)
                    .and_then(|code| i32::try_from(code).ok());
                // The extension always reports a code for a command that ran
                // to its end; without one it never started or was stopped.
                let unfinished = tool.name == "mergetray_run"
                    && status == ItemStatus::Completed
                    && exit_code.is_none();
                SessionItem::Command {
                    command: text(input, "/command").unwrap_or_default().to_owned(),
                    description: None,
                    cwd: self.cwd.clone(),
                    status: if unfinished {
                        ItemStatus::Failed
                    } else {
                        status
                    },
                    exit_code,
                    output,
                    output_truncated,
                }
            }
            "edit" if !path.is_empty() => changed(
                FileChangeKind::Update,
                if unchanged {
                    String::new()
                } else {
                    text(result, "/details/patch").map_or_else(
                        || {
                            input
                                .get("edits")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .map(|edit| {
                                    diffs::replacement(
                                        text(edit, "/oldText").unwrap_or_default(),
                                        text(edit, "/newText").unwrap_or_default(),
                                    )
                                })
                                .collect()
                        },
                        ToOwned::to_owned,
                    )
                },
            ),
            // Pi doesn't say whether a write created the file; the turn's Git diff does.
            "write" if !path.is_empty() => changed(
                FileChangeKind::Update,
                if unchanged {
                    String::new()
                } else {
                    diffs::replacement("", text(input, "/content").unwrap_or_default())
                },
            ),
            name => SessionItem::ToolCall {
                name: name.to_owned(),
                status,
                detail: tools::detail(Some(input), &self.cwd),
            },
        }
    }

    /// A process exit or the end of a turn ends tools that never reported a result.
    pub fn finish_pending_tools(&mut self) -> Vec<Observation> {
        let unfinished: Vec<(String, PendingTool)> = self.tools.drain().collect();
        unfinished
            .into_iter()
            .map(|(id, tool)| Observation::Item {
                item_id: id,
                item: self.tool_item(&tool, ItemStatus::Failed, &Value::Null),
            })
            .collect()
    }

    fn settled(&mut self) -> Vec<Observation> {
        let mut observations = self.finish_pending_tools();
        let status = if self.aborted {
            TurnStatus::Interrupted
        } else if self.error.is_some() {
            TurnStatus::Failed
        } else {
            TurnStatus::Completed
        };
        if let (TurnStatus::Completed, Some((item_id, answer))) = (status, self.answer.take()) {
            observations.push(Observation::Item {
                item_id,
                item: SessionItem::AgentMessage {
                    text: answer,
                    final_answer: true,
                },
            });
        }
        observations.push(Observation::TurnEnded {
            status,
            error: self.error.take().filter(|_| status == TurnStatus::Failed),
            usage: std::mem::take(&mut self.usage),
        });
        self.answer = None;
        self.aborted = false;
        self.message = None;
        observations
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn sandboxed_commands_read_like_commands_with_their_exit_code() {
        let mut normalizer = Normalizer::new("/work");
        let _started = normalizer.observe(&json!({ "type": "tool_execution_start",
            "toolCallId": "t1", "toolName": "mergetray_run", "args": { "command": "cargo test" } }));
        let ended = normalizer.observe(&json!({ "type": "tool_execution_end",
            "toolCallId": "t1", "toolName": "mergetray_run", "durationMs": 5, "isError": false,
            "result": { "content": [{ "type": "text", "text": "failed\nExit code 101" }],
                "details": { "exitCode": 101 } } }));
        let [
            Observation::Item {
                item:
                    SessionItem::Command {
                        command,
                        exit_code,
                        output,
                        ..
                    },
                ..
            },
        ] = ended.as_slice()
        else {
            panic!("expected a command: {ended:?}");
        };
        assert_eq!(command, "cargo test");
        assert_eq!(*exit_code, Some(101));
        assert!(output.contains("Exit code 101"), "{output}");
    }

    #[test]
    fn a_sandboxed_command_without_an_exit_code_failed() {
        let mut normalizer = Normalizer::new("/work");
        let started = normalizer.observe(&json!({ "type": "tool_execution_start",
            "toolCallId": "t1", "toolName": "mergetray_run", "args": { "command": "cargo test" } }));
        // It never started, or was stopped: the extension has no code to give.
        let ended = normalizer.observe(&json!({ "type": "tool_execution_end",
            "toolCallId": "t1", "toolName": "mergetray_run", "durationMs": 5, "isError": false,
            "result": { "content": [{ "type": "text", "text": "The command was stopped." }],
                "details": { "exitCode": null } } }));
        let status = |observations: &[Observation]| match observations {
            [
                Observation::ItemStarted {
                    item: SessionItem::Command { status, .. },
                    ..
                }
                | Observation::Item {
                    item: SessionItem::Command { status, .. },
                    ..
                },
            ] => *status,
            other => panic!("expected a command: {other:?}"),
        };
        assert_eq!(status(&started), ItemStatus::InProgress);
        assert_eq!(status(&ended), ItemStatus::Failed);
    }
}
