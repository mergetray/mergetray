//! Tool-free, one-shot answers for background text generation.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::codex::{self, REQUEST_TIMEOUT, items};
use crate::error::CoreError;
use crate::service::Core;
use crate::tools::env;
use crate::tools::process::{Cancellation, Invocation};

use super::{SessionItem, SessionProvider, policy};

/// How long a one-shot answer may take, and how long a Codex turn for one may.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
const TURN_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
pub(crate) struct AnswerModel<'a> {
    pub(crate) provider: SessionProvider,
    pub(crate) model: Option<&'a str>,
    pub(crate) effort: Option<&'a str>,
}

impl Core {
    pub(crate) fn default_answer_model(&self) -> Result<AnswerModel<'static>, CoreError> {
        let provider = match crate::settings::default_agent(&*self.lock()?)? {
            SessionProvider::Antigravity => self.background_agent()?,
            provider @ (SessionProvider::Codex
            | SessionProvider::ClaudeCode
            | SessionProvider::Pi) => provider,
        };
        Ok(AnswerModel {
            provider,
            model: None,
            effort: (provider == SessionProvider::Codex).then_some("low"),
        })
    }

    /// Antigravity only runs interactive sessions, so background answers go
    /// to the first installed of the other agents, in the order the app lists them.
    fn background_agent(&self) -> Result<SessionProvider, CoreError> {
        let tools = &self.deps.tools;
        [
            (SessionProvider::Codex, tools.codex.as_deref(), "codex"),
            (
                SessionProvider::ClaudeCode,
                tools.claude.as_deref(),
                "claude",
            ),
            (SessionProvider::Pi, tools.pi.as_deref(), "pi"),
        ]
        .into_iter()
        .find(|(_, cached, name)| env::locate(*cached, name, &tools.path_env).is_ok())
        .map(|(provider, _, _)| provider)
        .ok_or_else(|| {
            CoreError::invalid(
                "Antigravity can't write background answers like stream titles and pull request \
                 descriptions. Install Codex, Claude Code or Pi.",
            )
        })
    }

    pub(crate) fn ephemeral_answer(
        &self,
        model: AnswerModel<'_>,
        instructions: &str,
        input: &str,
        what: &str,
        cancellation: Option<Cancellation>,
    ) -> Result<String, CoreError> {
        self.answer_with_timeouts(
            model,
            instructions,
            input,
            what,
            cancellation,
            (ANSWER_TIMEOUT, TURN_TIMEOUT),
        )
    }

    /// Like `ephemeral_answer`, for answers that take longer to write, such as a whole module.
    pub(crate) fn ephemeral_answer_within(
        &self,
        model: AnswerModel<'_>,
        instructions: &str,
        input: &str,
        what: &str,
        cancellation: Option<Cancellation>,
        timeout: Duration,
    ) -> Result<String, CoreError> {
        self.answer_with_timeouts(
            model,
            instructions,
            input,
            what,
            cancellation,
            (timeout, timeout),
        )
    }

    /// `timeouts` is how long a one-shot process may take, and how long a Codex turn may.
    fn answer_with_timeouts(
        &self,
        model: AnswerModel<'_>,
        instructions: &str,
        input: &str,
        what: &str,
        cancellation: Option<Cancellation>,
        (timeout, turn_timeout): (Duration, Duration),
    ) -> Result<String, CoreError> {
        let tools = &self.deps.tools;
        let (mut invocation, effort_flag) = match model.provider {
            SessionProvider::Codex => {
                return self.ephemeral_codex_answer(
                    instructions,
                    input,
                    what,
                    model.model,
                    model.effort,
                    turn_timeout,
                );
            }
            SessionProvider::ClaudeCode => (
                Invocation::new(&tools.claude()?, &tools.path_env).args([
                    "--print",
                    "--safe-mode",
                    "--no-session-persistence",
                    "--output-format",
                    "text",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--mcp-config",
                    r#"{"mcpServers":{}}"#,
                    "--settings",
                    r#"{"disableAllHooks":true}"#,
                    "--system-prompt",
                    instructions,
                ]),
                "--effort",
            ),
            SessionProvider::Antigravity => {
                return Err(CoreError::invalid(
                    "Antigravity is unavailable for read-only background answers.",
                ));
            }
            SessionProvider::Pi => (
                Invocation::new(&tools.pi()?, &tools.path_env).args([
                    "--print",
                    "--no-session",
                    "--no-tools",
                    "--no-mcp",
                    "--no-extensions",
                    "--no-skills",
                    "--no-prompt-templates",
                    "--no-context-files",
                    "--no-approve",
                    "--system-prompt",
                    instructions,
                ]),
                "--thinking",
            ),
        };
        if let Some(model) = model.model {
            invocation = invocation.args(["--model", model]);
        }
        if let Some(effort) = model.effort {
            invocation = invocation.args([effort_flag, effort]);
        }
        let scratch = crate::fs_security::private_tempdir()?;
        let mut invocation = invocation.cwd(scratch.path()).timeout(timeout).stdin(input);
        if let Some(cancellation) = cancellation {
            invocation = invocation.cancelled_by(cancellation);
        }
        Ok(invocation.run()?.stdout)
    }

    fn ephemeral_codex_answer(
        &self,
        instructions: &str,
        input: &str,
        what: &str,
        model: Option<&str>,
        effort: Option<&str>,
        turn_timeout: Duration,
    ) -> Result<String, CoreError> {
        let rpc = self.codex.connection()?;
        let scratch = crate::fs_security::private_tempdir()?;
        let cwd = scratch.path().display().to_string();
        let inherited = policy::effective_config(&rpc, None)?;
        let started = rpc.request(
            "thread/start",
            &json!({
                "cwd": cwd,
                "sandbox": "read-only",
                "approvalPolicy": "never",
                "ephemeral": true,
                "serviceName": "mergetray",
                "model": model,
                "config": policy::tool_free_config(&inherited)?,
                "developerInstructions": instructions,
            }),
            REQUEST_TIMEOUT,
        )?;
        let thread_id = codex::required_str(&started, "/thread/id")?;
        let (sender, receiver) = mpsc::channel();
        let _previous = self
            .sessions
            .title_threads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .insert(thread_id.clone(), sender);
        let result = rpc
            .request(
                "turn/start",
                &json!({
                    "threadId": thread_id,
                    "effort": effort,
                    "input": [{"type": "text", "text": input, "text_elements": []}],
                }),
                REQUEST_TIMEOUT,
            )
            .map_err(CoreError::from)
            .and_then(|_turn| read_codex_answer(&receiver, Instant::now() + turn_timeout, what));
        if let Ok(mut threads) = self.sessions.title_threads.lock() {
            let _removed = threads.remove(&thread_id);
        }
        result
    }
}

fn read_codex_answer(
    receiver: &mpsc::Receiver<(String, Value)>,
    deadline: Instant,
    what: &str,
) -> Result<String, CoreError> {
    let mut title = String::new();
    loop {
        let (method, params) = receiver
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => {
                    CoreError::invalid(format!("Codex didn't finish {what} in time."))
                }
                mpsc::RecvTimeoutError::Disconnected => {
                    CoreError::invalid(format!("Codex stopped before finishing {what}."))
                }
            })?;
        match method.as_str() {
            "item/completed" => {
                if let Some(item) = params.get("item")
                    && let Some((_, SessionItem::AgentMessage { text, .. })) =
                        items::normalize(item)
                {
                    title = text;
                }
            }
            "turn/completed" => {
                if params.pointer("/turn/status").and_then(Value::as_str) != Some("completed") {
                    return Err(CoreError::invalid(
                        items::turn_error(&params)
                            .unwrap_or_else(|| format!("Codex didn't finish {what}.")),
                    ));
                }
                return Ok(title);
            }
            _ => {}
        }
    }
}
