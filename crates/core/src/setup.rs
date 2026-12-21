//! Setting up coding agents and Git / GitHub CLI prerequisites:
//! - Live status checks (binary availability and sign-in state)
//! - Setup terminals: a shell in the home folder, outside any stream, with an
//!   install or sign-in command typed in for the person to run.
//!
//! A setup terminal isn't recorded like a stream's terminal. It lives only
//! while its shell runs; the action log keeps that it was opened and closed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::domain::TerminalEndReason;
use crate::error::CoreError;
use crate::ids::{ActionId, TerminalId};
use crate::service::Core;
use crate::sessions::SessionProvider;
use crate::terminals::SpawnRequest;
use crate::tools::env;
use crate::tools::process::Invocation;

/// How long an auth status probe may run before falling back to `Unknown`.
const AUTH_PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// What a setup terminal is opened to install or sign in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SetupTarget {
    InstallAgent { agent: SessionProvider },
    SignInAgent { agent: SessionProvider },
    InstallGit,
    InstallGithubCli,
    SignInGithubCli,
}

/// Whether an installed tool is signed in (or configured with credentials).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ToolAuthStatus {
    SignedIn,
    SignedOut,
    Unknown,
}

/// Availability and sign-in state of one coding agent or CLI prerequisite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ToolSetupStatus {
    pub path: Option<String>,
    pub auth: Option<ToolAuthStatus>,
}

/// Live onboarding status of coding agents and Git / GitHub prerequisites.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SetupStatus {
    pub codex: ToolSetupStatus,
    pub claude: ToolSetupStatus,
    pub pi: ToolSetupStatus,
    pub agy: ToolSetupStatus,
    /// A usable Git executable (excluding the unresolved macOS Xcode stub).
    pub git: Option<String>,
    /// GitHub CLI path and authentication state.
    pub gh: ToolSetupStatus,
    /// Whether Homebrew is available to install `gh` from a setup terminal.
    pub can_install_gh: bool,
}

/// What a setup terminal types for each install or sign-in target. Tests replace
/// these so they never run real installers or OAuth flows.
#[derive(Debug, Clone)]
pub struct AgentSetupCommands {
    pub codex: String,
    pub claude_code: String,
    pub pi: String,
    pub antigravity: String,
    pub sign_in_codex: String,
    pub sign_in_claude_code: String,
    pub sign_in_pi: String,
    pub sign_in_antigravity: String,
    pub install_git: String,
    pub install_github_cli: String,
    pub sign_in_github_cli: String,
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
            sign_in_codex: "codex login".to_owned(),
            sign_in_claude_code: "claude auth login".to_owned(),
            sign_in_pi: "pi".to_owned(),
            sign_in_antigravity: "agy login".to_owned(),
            install_git: "xcode-select --install".to_owned(),
            install_github_cli: "brew install gh".to_owned(),
            sign_in_github_cli: "gh auth login".to_owned(),
        }
    }
}

impl AgentSetupCommands {
    pub fn for_target(&self, target: SetupTarget) -> &str {
        match target {
            SetupTarget::InstallAgent {
                agent: SessionProvider::Codex,
            } => &self.codex,
            SetupTarget::InstallAgent {
                agent: SessionProvider::ClaudeCode,
            } => &self.claude_code,
            SetupTarget::InstallAgent {
                agent: SessionProvider::Pi,
            } => &self.pi,
            SetupTarget::InstallAgent {
                agent: SessionProvider::Antigravity,
            } => &self.antigravity,
            SetupTarget::SignInAgent {
                agent: SessionProvider::Codex,
            } => &self.sign_in_codex,
            SetupTarget::SignInAgent {
                agent: SessionProvider::ClaudeCode,
            } => &self.sign_in_claude_code,
            SetupTarget::SignInAgent {
                agent: SessionProvider::Pi,
            } => &self.sign_in_pi,
            SetupTarget::SignInAgent {
                agent: SessionProvider::Antigravity,
            } => &self.sign_in_antigravity,
            SetupTarget::InstallGit => &self.install_git,
            SetupTarget::InstallGithubCli => &self.install_github_cli,
            SetupTarget::SignInGithubCli => &self.sign_in_github_cli,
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

struct DiscoveredTools {
    codex: Option<PathBuf>,
    claude: Option<PathBuf>,
    pi: Option<PathBuf>,
    agy: Option<PathBuf>,
    git: Option<PathBuf>,
    brew: Option<PathBuf>,
    path_env: String,
}

impl Core {
    fn discover_tools(&self) -> DiscoveredTools {
        let tools = &self.deps.tools;
        let current = env::ToolPaths::from_path_env(
            &tools.path_env,
            tools.path_source,
            tools.path_note.clone(),
        );
        let valid = |path: Option<&Path>| {
            path.filter(|path| env::is_executable(path))
                .map(Path::to_path_buf)
        };
        let current_git = current.git_path().map(Path::to_path_buf);
        let mut codex = valid(tools.codex.as_deref()).or(current.codex);
        let mut claude = valid(tools.claude.as_deref()).or(current.claude);
        let mut pi = valid(tools.pi.as_deref()).or(current.pi);
        let mut agy = valid(tools.agy.as_deref()).or(current.agy);
        let cached_git = tools
            .cached_git_path()
            .filter(|path| env::is_executable(path));
        let mut git = cached_git
            .clone()
            .or_else(|| {
                env::usable_git(valid(tools.git_path()), || {
                    env::xcode_developer_dir(&tools.path_env)
                })
            })
            .or(current_git);
        let mut git_path_env = tools.path_env.clone();
        let mut brew = env::find_executable(&tools.path_env, "brew");
        let mut effective_path = tools.path_env.clone();

        if (codex.is_none()
            || claude.is_none()
            || pi.is_none()
            || agy.is_none()
            || git.is_none()
            || brew.is_none())
            && let Ok(fresh_path) = env::login_shell_path_for(&self.deps.shell, &tools.path_env)
        {
            let fresh = env::ToolPaths::from_path_env(&fresh_path, tools.path_source, None);
            let fresh_git = fresh.git_path().map(Path::to_path_buf);
            codex = codex.or(fresh.codex);
            claude = claude.or(fresh.claude);
            pi = pi.or(fresh.pi);
            agy = agy.or(fresh.agy);
            if git.is_none()
                && let Some(fresh_git) = fresh_git
            {
                git = Some(fresh_git);
                git_path_env = fresh.path_env;
            }
            brew = brew.or_else(|| env::find_executable(&fresh_path, "brew"));
            effective_path = fresh_path;
        }

        if let Some(found_git) = &git {
            if cached_git.as_ref() != Some(found_git)
                && tools.git_path() != Some(found_git.as_path())
            {
                tools.cache_git(found_git.clone(), git_path_env);
            }
        } else {
            tools.clear_cached_git();
        }

        DiscoveredTools {
            codex,
            claude,
            pi,
            agy,
            git,
            brew,
            path_env: effective_path,
        }
    }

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

    /// Live onboarding status of coding agents, Git, and GitHub CLI, probing
    /// sign-in states in parallel.
    pub fn setup_status(&self) -> SetupStatus {
        let discovered = self.discover_tools();
        let path_env = &discovered.path_env;
        let github = &self.deps.github;

        let (codex, claude, pi, agy, gh) = std::thread::scope(|scope| {
            let codex_handle = scope.spawn(|| {
                probe_tool(discovered.codex.as_deref(), |exe| {
                    probe_codex_auth(exe, path_env)
                })
            });
            let claude_handle = scope.spawn(|| {
                probe_tool(discovered.claude.as_deref(), |exe| {
                    probe_claude_auth(exe, path_env)
                })
            });
            let pi_handle = scope
                .spawn(|| probe_tool(discovered.pi.as_deref(), |exe| probe_pi_auth(exe, path_env)));
            let agy_handle = scope.spawn(|| {
                probe_tool(discovered.agy.as_deref(), |exe| {
                    probe_agy_auth(exe, path_env)
                })
            });
            let gh_handle = scope.spawn(|| github.cli_status());

            let join = |handle: std::thread::ScopedJoinHandle<'_, ToolSetupStatus>,
                        fallback_path: Option<&Path>| {
                handle.join().unwrap_or_else(|_| ToolSetupStatus {
                    path: fallback_path.map(|path| path.display().to_string()),
                    auth: fallback_path.map(|_| ToolAuthStatus::Unknown),
                })
            };

            let codex = join(codex_handle, discovered.codex.as_deref());
            let claude = join(claude_handle, discovered.claude.as_deref());
            let pi = join(pi_handle, discovered.pi.as_deref());
            let agy = join(agy_handle, discovered.agy.as_deref());
            let gh = gh_handle.join().unwrap_or(ToolSetupStatus {
                path: None,
                auth: None,
            });
            (codex, claude, pi, agy, gh)
        });

        SetupStatus {
            codex,
            claude,
            pi,
            agy,
            git: discovered.git.map(|path| path.display().to_string()),
            gh,
            can_install_gh: discovered.brew.is_some(),
        }
    }

    /// Setup terminals whose shell is still running.
    pub fn running_setup_terminals(&self) -> Result<Vec<TerminalId>, CoreError> {
        self.terminals.running_setup()
    }

    fn setup_terminal_path(&self, target: SetupTarget) -> String {
        let mut path_env = env::login_shell_path_for(&self.deps.shell, &self.deps.tools.path_env)
            .unwrap_or_else(|_| self.deps.tools.path_env.clone());
        let binary = match target {
            SetupTarget::SignInAgent { agent } => {
                let tools = &self.deps.tools;
                let cached = match agent {
                    SessionProvider::Codex => tools.codex.as_deref(),
                    SessionProvider::ClaudeCode => tools.claude.as_deref(),
                    SessionProvider::Pi => tools.pi.as_deref(),
                    SessionProvider::Antigravity => tools.agy.as_deref(),
                };
                let name = match agent {
                    SessionProvider::Codex => "codex",
                    SessionProvider::ClaudeCode => "claude",
                    SessionProvider::Pi => "pi",
                    SessionProvider::Antigravity => "agy",
                };
                cached
                    .filter(|path| env::is_executable(path))
                    .map(Path::to_path_buf)
                    .or_else(|| env::find_executable(&path_env, name))
            }
            SetupTarget::SignInGithubCli => self
                .deps
                .tools
                .gh
                .as_deref()
                .filter(|path| env::is_executable(path))
                .map(Path::to_path_buf)
                .or_else(|| env::find_executable(&path_env, "gh")),
            SetupTarget::InstallAgent { .. }
            | SetupTarget::InstallGit
            | SetupTarget::InstallGithubCli => None,
        };
        if let Some(dir) = binary.as_deref().and_then(Path::parent) {
            path_env = prepend_path_dir(&path_env, dir);
        }
        path_env
    }

    pub(crate) fn open_setup_terminal(
        &self,
        id: ActionId,
        target: SetupTarget,
        rows: u16,
        cols: u16,
    ) -> Result<ActionOutcome, CoreError> {
        let home = std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| {
            CoreError::invalid("HOME isn't set, so there's no folder to start in.")
        })?;
        let command = self.deps.setup_commands.for_target(target).to_owned();
        let path_env = self.setup_terminal_path(target);
        let terminal_id = TerminalId::generate();
        self.terminals.spawn(
            terminal_id,
            None,
            &SpawnRequest {
                program: &self.deps.shell,
                args: vec!["-l".to_owned()],
                cwd: &home,
                env: vec![
                    ("PATH", path_env),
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
                target,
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

fn prepend_path_dir(path_env: &str, dir: &Path) -> String {
    let Some(dir_str) = dir.to_str() else {
        return path_env.to_owned();
    };
    if dir_str.is_empty() || path_env.split(':').any(|entry| entry == dir_str) {
        return path_env.to_owned();
    }
    if path_env.is_empty() {
        dir_str.to_owned()
    } else {
        format!("{dir_str}:{path_env}")
    }
}

fn probe_tool(path: Option<&Path>, check: impl FnOnce(&Path) -> ToolAuthStatus) -> ToolSetupStatus {
    let Some(exe) = path else {
        return ToolSetupStatus {
            path: None,
            auth: None,
        };
    };
    ToolSetupStatus {
        path: Some(exe.display().to_string()),
        auth: Some(check(exe)),
    }
}

fn probe_codex_auth(exe: &Path, path_env: &str) -> ToolAuthStatus {
    let Ok(output) = Invocation::new(exe, path_env)
        .args(["login", "status"])
        .timeout(AUTH_PROBE_TIMEOUT)
        .output()
    else {
        return ToolAuthStatus::Unknown;
    };
    classify_codex_auth(output.success, &output.stdout, &output.stderr)
}

fn classify_codex_auth(success: bool, stdout: &str, stderr: &str) -> ToolAuthStatus {
    if success {
        return ToolAuthStatus::SignedIn;
    }
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if combined.contains("not logged in") {
        ToolAuthStatus::SignedOut
    } else {
        ToolAuthStatus::Unknown
    }
}

fn probe_claude_auth(exe: &Path, path_env: &str) -> ToolAuthStatus {
    let Ok(output) = Invocation::new(exe, path_env)
        .args(["auth", "status"])
        .timeout(AUTH_PROBE_TIMEOUT)
        .output()
    else {
        return ToolAuthStatus::Unknown;
    };
    classify_claude_auth(&output.stdout)
}

fn classify_claude_auth(stdout: &str) -> ToolAuthStatus {
    match serde_json::from_str::<Value>(stdout.trim())
        .ok()
        .and_then(|value| value.get("loggedIn").and_then(Value::as_bool))
    {
        Some(true) => ToolAuthStatus::SignedIn,
        Some(false) => ToolAuthStatus::SignedOut,
        None => ToolAuthStatus::Unknown,
    }
}

fn probe_pi_auth(exe: &Path, path_env: &str) -> ToolAuthStatus {
    let Ok(scratch) = crate::fs_security::private_tempdir() else {
        return ToolAuthStatus::Unknown;
    };
    let Ok(output) = Invocation::new(exe, path_env)
        .args(["--mode", "rpc", "--no-session", "--no-approve"])
        .cwd(scratch.path())
        .stdin("{\"id\":\"m\",\"type\":\"get_available_models\"}\n")
        .timeout(AUTH_PROBE_TIMEOUT)
        .output()
    else {
        return ToolAuthStatus::Unknown;
    };
    classify_pi_auth(&output.stdout)
}

fn classify_pi_auth(stdout: &str) -> ToolAuthStatus {
    for line in stdout.split('\n') {
        let Ok(record) = serde_json::from_str::<Value>(line.trim_end_matches('\r')) else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) == Some("response")
            && record.get("id").and_then(Value::as_str) == Some("m")
        {
            if record.get("success").and_then(Value::as_bool) != Some(true) {
                return ToolAuthStatus::Unknown;
            }
            return match record.pointer("/data/models").and_then(Value::as_array) {
                Some(models) if !models.is_empty() => ToolAuthStatus::SignedIn,
                Some(_) => ToolAuthStatus::SignedOut,
                None => ToolAuthStatus::Unknown,
            };
        }
    }
    ToolAuthStatus::Unknown
}

fn probe_agy_auth(exe: &Path, path_env: &str) -> ToolAuthStatus {
    let Ok(output) = Invocation::new(exe, path_env)
        .args(["login", "--status"])
        .timeout(AUTH_PROBE_TIMEOUT)
        .output()
    else {
        return ToolAuthStatus::Unknown;
    };
    classify_agy_auth(output.success, &output.stdout, &output.stderr)
}

fn classify_agy_auth(success: bool, stdout: &str, stderr: &str) -> ToolAuthStatus {
    if success {
        return ToolAuthStatus::SignedIn;
    }
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if combined.contains("not signed in") || combined.contains("not logged in") {
        ToolAuthStatus::SignedOut
    } else {
        ToolAuthStatus::Unknown
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn agent_auth_classifiers_handle_signed_in_signed_out_and_unknown() {
        assert_eq!(
            classify_codex_auth(true, "Logged in using ChatGPT\n", ""),
            ToolAuthStatus::SignedIn
        );
        assert_eq!(
            classify_codex_auth(false, "Not logged in\n", ""),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(
            classify_codex_auth(false, "", "unknown subcommand 'status'"),
            ToolAuthStatus::Unknown
        );

        assert_eq!(
            classify_claude_auth(r#"{"loggedIn":true,"authMethod":"claude.ai"}"#),
            ToolAuthStatus::SignedIn
        );
        assert_eq!(
            classify_claude_auth(r#"{"loggedIn":false,"authMethod":"none"}"#),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(classify_claude_auth("not json"), ToolAuthStatus::Unknown);

        assert_eq!(
            classify_pi_auth(
                r#"{"id":"m","type":"response","command":"get_available_models","success":true,"data":{"models":[{"id":"sonnet"}]}}"#
            ),
            ToolAuthStatus::SignedIn
        );
        assert_eq!(
            classify_pi_auth(
                r#"{"id":"m","type":"response","command":"get_available_models","success":true,"data":{"models":[]}}"#
            ),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(classify_pi_auth(""), ToolAuthStatus::Unknown);

        assert_eq!(
            classify_agy_auth(true, "Signed in as dev@example.com\n", ""),
            ToolAuthStatus::SignedIn
        );
        assert_eq!(
            classify_agy_auth(
                false,
                "",
                "Error: not signed in; run 'agy login' to sign in\n"
            ),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(
            classify_agy_auth(false, "", "flag provided but not defined: -status"),
            ToolAuthStatus::Unknown
        );
    }

    #[test]
    fn usable_git_rejects_unresolved_xcode_stub_on_macos() {
        let dir = tempfile::tempdir().unwrap();
        let real_git = dir.path().join("usr/bin/git");
        std::fs::create_dir_all(real_git.parent().unwrap()).unwrap();
        std::fs::write(&real_git, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&real_git, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(
            env::usable_git(Some(real_git.clone()), || None),
            Some(real_git.clone())
        );
        assert_eq!(
            env::usable_git(None, || Some(dir.path().to_path_buf())),
            None
        );

        if cfg!(target_os = "macos") && env::is_executable(Path::new("/usr/bin/git")) {
            assert_eq!(
                env::usable_git(Some(PathBuf::from("/usr/bin/git")), || None),
                None
            );
            assert_eq!(
                env::usable_git(Some(PathBuf::from("/usr/bin/git")), || Some(
                    dir.path().to_path_buf()
                )),
                Some(real_git)
            );
        }
    }

    #[test]
    fn prepend_path_dir_deduplicates_existing_entries() {
        assert_eq!(
            prepend_path_dir("/usr/bin:/bin", Path::new("/opt/homebrew/bin")),
            "/opt/homebrew/bin:/usr/bin:/bin"
        );
        assert_eq!(
            prepend_path_dir("/opt/homebrew/bin:/usr/bin", Path::new("/opt/homebrew/bin")),
            "/opt/homebrew/bin:/usr/bin"
        );
    }
}
