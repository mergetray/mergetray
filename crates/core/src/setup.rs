//! Setting up a coding agent: a shell in the home folder, outside any stream,
//! with the agent's official install command typed in for the person to run.
//!
//! A setup terminal isn't recorded like a stream's terminal. It lives only
//! while its shell runs; the action log keeps that it was opened and closed.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::domain::TerminalEndReason;
use crate::error::CoreError;
use crate::ids::{ActionId, TerminalId};
use crate::service::Core;
use crate::sessions::SessionProvider;
use crate::terminals::SpawnRequest;
use crate::tools::env;

/// What a setup terminal types for each agent. Tests replace these so they
/// never install anything.
#[derive(Debug, Clone)]
pub struct AgentSetupCommands {
    pub codex: String,
    pub claude_code: String,
    pub pi: String,
    pub antigravity: String,
}

impl Default for AgentSetupCommands {
    fn default() -> Self {
        Self {
            // https://developers.openai.com/codex/cli/
            codex: "curl -fsSL https://chatgpt.com/codex/install.sh | sh".to_owned(),
            // https://code.claude.com/docs/en/quickstart
            claude_code: "curl -fsSL https://claude.ai/install.sh | bash".to_owned(),
            // https://pi.dev
            antigravity: "curl -fsSL https://antigravity.google/cli/install.sh | bash".to_owned(),
            pi: "curl -fsSL https://pi.dev/install.sh | sh".to_owned(),
        }
    }
}

impl AgentSetupCommands {
    pub fn for_agent(&self, agent: SessionProvider) -> &str {
        match agent {
            SessionProvider::Codex => &self.codex,
            SessionProvider::ClaudeCode => &self.claude_code,
            SessionProvider::Pi => &self.pi,
            SessionProvider::Antigravity => &self.antigravity,
        }
    }
}

/// Where each coding agent is now, or `None` when it isn't installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentTools {
    pub codex: Option<String>,
    pub claude: Option<String>,
    pub pi: Option<String>,
    pub agy: Option<String>,
}

impl Core {
    /// Looks for every agent using at most one fresh login-shell PATH.
    pub fn agent_tools(&self) -> AgentTools {
        let tools = &self.deps.tools;
        let current = env::ToolPaths::from_path_env(
            &tools.path_env,
            tools.path_source,
            tools.path_note.clone(),
        );
        let valid = |path: &Option<PathBuf>| {
            path.as_ref()
                .filter(|path| env::is_executable(path))
                .cloned()
        };
        let mut codex = valid(&tools.codex).or(current.codex);
        let mut claude = valid(&tools.claude).or(current.claude);
        let mut pi = valid(&tools.pi).or(current.pi);
        let mut agy = valid(&tools.agy).or(current.agy);
        if (codex.is_none() || claude.is_none() || pi.is_none() || agy.is_none())
            && let Ok(path) = env::login_shell_path(&tools.path_env)
        {
            let fresh = env::ToolPaths::from_path_env(&path, tools.path_source, None);
            codex = codex.or(fresh.codex);
            claude = claude.or(fresh.claude);
            pi = pi.or(fresh.pi);
            agy = agy.or(fresh.agy);
        }
        AgentTools {
            codex: codex.map(|path| path.display().to_string()),
            claude: claude.map(|path| path.display().to_string()),
            pi: pi.map(|path| path.display().to_string()),
            agy: agy.map(|path| path.display().to_string()),
        }
    }

    /// Setup terminals whose shell is still running.
    pub fn running_setup_terminals(&self) -> Result<Vec<TerminalId>, CoreError> {
        self.terminals.running_setup()
    }

    pub(crate) fn open_setup_terminal(
        &self,
        id: ActionId,
        agent: SessionProvider,
        rows: u16,
        cols: u16,
    ) -> Result<ActionOutcome, CoreError> {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
            CoreError::invalid("HOME isn't set, so there's no folder to start in.")
        })?;
        let command = self.deps.setup_commands.for_agent(agent).to_owned();
        let terminal_id = TerminalId::generate();
        self.terminals.spawn(
            terminal_id,
            None,
            &SpawnRequest {
                program: &self.deps.shell,
                args: vec!["-l".to_owned()],
                cwd: &home,
                env: vec![
                    ("PATH", self.deps.tools.path_env.clone()),
                    ("TERM", "xterm-256color".to_owned()),
                    ("COLORTERM", "truecolor".to_owned()),
                ],
                rows,
                cols,
                input: Some(&command),
            },
        )?;
        let outcome = self.commit(id, |_| {
            Ok(ActionOutcome::SetupTerminalOpened {
                terminal_id,
                agent,
                command: command.clone(),
            })
        });
        if outcome.is_err() {
            // The shell started but the action didn't complete; don't leave it orphaned.
            let _ended = self.terminals.end(terminal_id, TerminalEndReason::Closed);
        }
        outcome
    }

    pub(crate) fn close_setup_terminal(
        &self,
        id: ActionId,
        terminal_id: TerminalId,
    ) -> Result<ActionOutcome, CoreError> {
        if !self.terminals.is_setup(terminal_id)? {
            return Err(CoreError::invalid("This isn't a running setup terminal."));
        }
        self.terminals.end(terminal_id, TerminalEndReason::Closed)?;
        self.commit(id, |_| {
            Ok(ActionOutcome::SetupTerminalClosed { terminal_id })
        })
    }
}
