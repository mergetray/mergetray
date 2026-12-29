//! Locating external tools.
//!
//! macOS GUI applications do not inherit the login shell's `PATH`, so a
//! double-clicked app would not find Homebrew or nvm installs of `git`, `gh`,
//! `codex`, or `pi`. We ask the user's login shell for its `PATH` once at startup.
//! Agents, `gh`, and `git` can be installed or updated while the app runs,
//! so their paths are looked up again when the one found at startup is missing
//! or gone.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::process::{Invocation, ToolError};

/// Markers a running Claude Code session puts in its environment. If MergeTray
/// itself was started from inside one (for example by an agent running
/// `pnpm dev`), its children must not inherit them: Claude Code sessions in
/// MergeTray would think they're that session's children (and stop saving
/// transcripts), and could reach its messaging socket.
const PARENT_AGENT_MARKERS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_SESSION_ID",
];

/// Explicit environment for children running in a stream's worktree.
pub fn child_env(
    path: &str,
    stream_id: mergetray_types::ids::StreamId,
    branch: &str,
) -> Vec<(&'static str, String)> {
    vec![
        ("PATH", path.to_owned()),
        ("MERGETRAY_STREAM_ID", stream_id.to_string()),
        ("MERGETRAY_BRANCH", branch.to_owned()),
    ]
}

/// Variables `cargo run` (and so `pnpm dev`) puts in the app's environment:
/// the `[env]` table in `.cargo/config.toml`, resolved to the checkout the app
/// was built from, and the package's metadata. Children must not inherit them,
/// or work in a worktree writes its TypeScript bindings into that checkout.
/// The person's own Cargo settings (`CARGO_HOME`, `CARGO_TARGET_DIR`,
/// `CARGO_BUILD_*`, registry tokens, and so on) stay.
pub fn child_env_removals() -> impl Iterator<Item = std::ffi::OsString> {
    std::env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| key.to_str().is_some_and(is_build_variable))
        .chain(PARENT_AGENT_MARKERS.iter().map(std::ffi::OsString::from))
        .chain(
            [
                "MERGETRAY_CONTROL_SOCKET",
                "MERGETRAY_CONTROL_TOKEN",
                "MERGETRAY_CONTROL_TOKEN_FILE",
                "MERGETRAY_PI_MCP",
                "MERGETRAY_PI_MCP_FILE",
            ]
            .map(std::ffi::OsString::from),
        )
}

/// Whether `key` is one of the variables Cargo sets for the program it runs.
fn is_build_variable(key: &str) -> bool {
    matches!(
        key,
        "TS_RS_EXPORT_DIR"
            | "CARGO"
            | "CARGO_MANIFEST_DIR"
            | "CARGO_MANIFEST_PATH"
            | "CARGO_CRATE_NAME"
            | "CARGO_BIN_NAME"
            | "CARGO_PRIMARY_PACKAGE"
            | "CARGO_RUSTC_CURRENT_DIR"
    ) || key.starts_with("CARGO_PKG_")
}

const MARK_START: &str = "__MERGETRAY_VALUE_START__";
const MARK_END: &str = "__MERGETRAY_VALUE_END__";
const FALLBACK_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];
/// On macOS this is a stub that asks `xcrun` for the selected developer tools
/// on every call, about doubling the cost of each git command.
const XCODE_GIT_STUB: &str = "/usr/bin/git";
/// On macOS, Tailscale installed via the Mac App Store or standalone `.app`
/// exposes its CLI inside the app bundle even without a `PATH` wrapper.
#[cfg(target_os = "macos")]
const TAILSCALE_APP_CANDIDATES: &[&str] = &["/Applications/Tailscale.app/Contents/MacOS/Tailscale"];
#[cfg(not(target_os = "macos"))]
const TAILSCALE_APP_CANDIDATES: &[&str] = &[];

/// Where the `PATH` used for external tools came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PathSource {
    LoginShell,
    Fallback,
}

#[derive(Debug, Clone)]
struct ResolvedGit {
    exe: PathBuf,
    path_env: String,
}

/// Resolved locations of the external tools the app uses.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ToolPaths {
    git: Option<PathBuf>,
    #[serde(skip)]
    #[ts(skip)]
    git_cache: Arc<Mutex<Option<ResolvedGit>>>,
    #[serde(skip)]
    #[ts(skip)]
    discover_shell: Option<PathBuf>,
    #[serde(skip)]
    #[ts(skip)]
    isolate_git_config: bool,
    pub gh: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    pub claude: Option<PathBuf>,
    pub pi: Option<PathBuf>,
    pub path_env: String,
    pub path_source: PathSource,
    /// Why the login shell could not be used, when `path_source` is `fallback`.
    pub path_note: Option<String>,
    pub agy: Option<PathBuf>,
    pub tailscale: Option<PathBuf>,
    /// Runs Xcode's tools, chiefly `simctl` for iOS Simulator previews.
    pub xcrun: Option<PathBuf>,
    /// `AXe`, which taps, swipes, and types in a simulator for Design.
    pub axe: Option<PathBuf>,
    /// macOS's `sandbox-exec`, which confines the commands of automatic
    /// Claude Code and Pi steps to their worktree. `None` elsewhere.
    pub sandbox_exec: Option<PathBuf>,
}

impl ToolPaths {
    /// Resolves tools through the user's login shell, falling back to common
    /// install locations if the shell cannot be queried.
    pub fn resolve() -> Self {
        let inherited = std::env::var("PATH").unwrap_or_default();
        let mut tools = match login_shell_path(&inherited) {
            Ok(path_env) => Self::from_path_env(&path_env, PathSource::LoginShell, None),
            Err(error) => {
                tracing::warn!(%error, "falling back to a default PATH");
                Self::from_path_env(
                    &fallback_path(&inherited),
                    PathSource::Fallback,
                    Some(error.to_string()),
                )
            }
        };
        let bundle_paths: Vec<&Path> = TAILSCALE_APP_CANDIDATES.iter().map(Path::new).collect();
        tools.tailscale = tailscale_with_app_fallback(tools.tailscale, &bundle_paths);
        tools
    }

    /// Builds tool paths by searching the given `PATH` string.
    pub fn from_path_env(
        path_env: &str,
        path_source: PathSource,
        path_note: Option<String>,
    ) -> Self {
        let path_env = absolute_path_dirs(path_env).collect::<Vec<_>>().join(":");
        Self {
            git: find_usable_git(&path_env, || xcode_developer_dir(&path_env)),
            git_cache: Arc::new(Mutex::new(None)),
            discover_shell: None,
            isolate_git_config: false,
            gh: find_executable(&path_env, "gh"),
            codex: find_executable(&path_env, "codex"),
            claude: find_executable(&path_env, "claude"),
            pi: find_executable(&path_env, "pi"),
            agy: find_executable(&path_env, "agy"),
            tailscale: find_executable(&path_env, "tailscale"),
            xcrun: find_executable(&path_env, "xcrun"),
            axe: find_executable(&path_env, "axe"),
            sandbox_exec: system_sandbox_exec(),
            path_env,
            path_source,
            path_note,
        }
    }

    /// Allows `git()` to query `shell` for a refreshed `PATH` when Git was
    /// missing at startup or its executable was removed.
    pub fn enable_git_discovery(&mut self, shell: PathBuf) {
        self.discover_shell = Some(shell);
    }

    pub fn git(&self) -> Result<super::git::Git, ToolError> {
        let (exe, path_env) = self
            .resolve_git()
            .ok_or(ToolError::Missing { tool: "git" })?;
        let git = super::git::Git::owned(exe, path_env);
        Ok(if self.isolate_git_config {
            git.with_isolated_config()
        } else {
            git
        })
    }

    fn resolve_git(&self) -> Option<(PathBuf, String)> {
        let cached = self
            .git_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(resolved) = cached {
            if usable_git(Some(resolved.exe.clone()), || {
                xcode_developer_dir(&resolved.path_env)
            })
            .is_some_and(|usable| usable == resolved.exe)
            {
                return Some((resolved.exe, resolved.path_env));
            }
            self.clear_cached_git();
        }

        if let Some(startup) = self.git.as_deref()
            && let Some(usable) = usable_git(Some(startup.to_path_buf()), || {
                xcode_developer_dir(&self.path_env)
            })
        {
            if usable != startup {
                self.cache_git(usable.clone(), self.path_env.clone());
            }
            return Some((usable, self.path_env.clone()));
        }

        if let Some(found) = find_usable_git(&self.path_env, || xcode_developer_dir(&self.path_env))
        {
            tracing::info!(path = %found.display(), "found git after startup");
            self.cache_git(found.clone(), self.path_env.clone());
            return Some((found, self.path_env.clone()));
        }

        let shell = self.discover_shell.as_deref()?;
        let fresh_path = login_shell_path_for(shell, &self.path_env)
            .inspect_err(|error| {
                tracing::warn!(%error, name = "git", "couldn't ask the login shell for PATH");
            })
            .ok()?;
        let fresh_path = absolute_path_dirs(&fresh_path)
            .collect::<Vec<_>>()
            .join(":");
        let found = find_usable_git(&fresh_path, || xcode_developer_dir(&fresh_path))?;
        tracing::info!(path = %found.display(), "found git after startup via login shell");
        self.cache_git(found.clone(), fresh_path.clone());
        Some((found, fresh_path))
    }

    pub fn cached_git_path(&self) -> Option<PathBuf> {
        self.git_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|resolved| resolved.exe.clone())
    }

    pub fn cache_git(&self, exe: PathBuf, path_env: String) {
        *self
            .git_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(ResolvedGit { exe, path_env });
    }

    pub fn clear_cached_git(&self) {
        *self
            .git_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// A clone reflecting any dynamically discovered Git path (for diagnostics).
    #[must_use]
    pub fn snapshot(&self) -> Self {
        let mut copy = self.clone();
        let cached = self
            .git_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(resolved) = cached
            && is_executable(&resolved.exe)
        {
            copy.git = Some(resolved.exe);
            copy.path_env = resolved.path_env;
        }
        copy
    }

    #[must_use]
    pub fn git_path(&self) -> Option<&Path> {
        self.git.as_deref()
    }

    /// Ignore the user's global and system git config when invoking git (for tests).
    pub const fn isolate_git_config(&mut self) {
        self.isolate_git_config = true;
    }

    /// Override the resolved Git executable for injected tool configurations.
    pub fn set_git_executable(&mut self, exe: PathBuf) {
        self.git = Some(exe);
        self.clear_cached_git();
    }

    pub fn gh(&self) -> Result<&Path, ToolError> {
        self.gh.as_deref().ok_or(ToolError::Missing { tool: "gh" })
    }

    pub fn claude(&self) -> Result<PathBuf, ToolError> {
        locate(self.claude.as_deref(), "claude", &self.path_env)
    }

    pub fn agy(&self) -> Result<PathBuf, ToolError> {
        locate(self.agy.as_deref(), "agy", &self.path_env)
    }

    pub fn pi(&self) -> Result<PathBuf, ToolError> {
        locate(self.pi.as_deref(), "pi", &self.path_env)
    }

    pub fn xcrun(&self) -> Result<PathBuf, ToolError> {
        locate(self.xcrun.as_deref(), "xcrun", &self.path_env)
    }

    /// `AXe`, found again on `PATH` if it was installed after startup. Design
    /// asks often, so unlike `locate` this never starts a login shell.
    pub fn axe(&self) -> Result<PathBuf, ToolError> {
        self.axe
            .as_deref()
            .filter(|path| is_executable(path))
            .map(Path::to_path_buf)
            .or_else(|| find_executable(&self.path_env, "axe"))
            .ok_or(ToolError::Missing { tool: "axe" })
    }

    pub fn tailscale(&self) -> Result<super::tailscale::Tailscale<'_>, ToolError> {
        self.tailscale
            .as_deref()
            .map(|exe| super::tailscale::Tailscale::new(exe, &self.path_env))
            .ok_or(ToolError::Missing { tool: "tailscale" })
    }
}

/// The tool found at startup if it's still there; otherwise it's searched for
/// again on `path_env`, then on a fresh `PATH` from the login shell. Claude
/// Code's installer, for one, swaps its binary on every update, and a login
/// shell that was slow at startup leaves only the fallback `PATH`.
pub fn locate(
    cached: Option<&Path>,
    name: &'static str,
    path_env: &str,
) -> Result<PathBuf, ToolError> {
    if let Some(path) = cached.filter(|path| is_executable(path)) {
        return Ok(path.to_path_buf());
    }
    find_executable(path_env, name)
        .or_else(|| {
            let fresh = login_shell_path(path_env)
                .inspect_err(
                    |error| tracing::warn!(%error, name, "couldn't ask the login shell for PATH"),
                )
                .ok()?;
            find_executable(&fresh, name)
        })
        .inspect(|path| tracing::info!(name, path = %path.display(), "found a tool after startup"))
        .ok_or(ToolError::Missing { tool: name })
}

pub fn login_shell_path(inherited: &str) -> Result<String, ToolError> {
    login_shell_path_for(Path::new(&user_shell()), inherited)
}

pub fn login_shell_path_for(shell: &Path, inherited: &str) -> Result<String, ToolError> {
    login_shell_print(shell, inherited)?
        .filter(|path| absolute_path_dirs(path).next().is_some())
        .ok_or_else(|| ToolError::Output {
            program: shell.display().to_string(),
            detail: "login shell did not report any absolute PATH directories".to_owned(),
        })
}

#[cfg(target_os = "macos")]
const DEFAULT_SHELL: &str = "/bin/zsh";
#[cfg(not(target_os = "macos"))]
const DEFAULT_SHELL: &str = "/bin/sh";

pub fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| DEFAULT_SHELL.to_owned())
}

/// Arguments to ask `shell` to print its exported `PATH` between markers.
///
/// Using `/usr/bin/printenv PATH` avoids shell-specific `$PATH` expansion
/// differences: for example, `fish` expands `"$PATH"` as a space-separated
/// list, while exporting `PATH` to external commands always uses `:`.
fn login_shell_args(shell: &Path) -> Vec<String> {
    let script = format!(
        "/usr/bin/printf '%s' '{MARK_START}'; /usr/bin/printenv PATH; /usr/bin/printf '%s' '{MARK_END}'"
    );
    let name = shell
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default();
    match name {
        // fish accepts separate flags; interactive + login ensures config.fish
        // runs both `status is-login` and `status is-interactive` blocks.
        "fish" => vec!["-l".to_owned(), "-i".to_owned(), "-c".to_owned(), script],
        // Nushell and xonsh reject combined `-ilc`; `-l -c` loads login config.
        "nu" | "xonsh" => vec!["-l".to_owned(), "-c".to_owned(), script],
        // csh/tcsh reject `-l` combined with `-c`, and elvish has no `-l`/`-i` flags.
        "csh" | "tcsh" | "elvish" => vec!["-c".to_owned(), script],
        // POSIX-compatible shells (zsh, bash, sh, ksh, etc.).
        // Interactive + login so both .zprofile and .zshrc run, which is where
        // Homebrew and version managers usually extend PATH.
        _ => vec!["-ilc".to_owned(), script],
    }
}

/// Asks the login shell for its PATH.
fn login_shell_print(shell: &Path, inherited: &str) -> Result<Option<String>, ToolError> {
    let output = Invocation::new(shell, &fallback_path(inherited))
        .args(login_shell_args(shell))
        .timeout(Duration::from_secs(10))
        .run()?;
    if !output.stdout.contains(MARK_START) {
        return Err(ToolError::Output {
            program: shell.display().to_string(),
            detail: "login shell did not report PATH".to_owned(),
        });
    }
    Ok(extract_marked(&output.stdout))
}

fn extract_marked(stdout: &str) -> Option<String> {
    let (_, rest) = stdout.split_once(MARK_START)?;
    let (path, _) = rest.split_once(MARK_END)?;
    let path = path.trim_matches(['\r', '\n']);
    (!path.is_empty()).then(|| path.to_owned())
}

fn fallback_path(inherited: &str) -> String {
    let mut dirs: Vec<&str> = absolute_path_dirs(inherited).collect();
    for dir in FALLBACK_DIRS {
        if !dirs.contains(dir) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

fn absolute_path_dirs(path_env: &str) -> impl Iterator<Item = &str> {
    path_env
        .split(':')
        .filter(|dir| Path::new(dir).is_absolute())
}

/// A usable Git binary: resolves the macOS `/usr/bin/git` stub through the
/// selected developer tools folder and returns `None` when only the unresolved
/// stub exists (no Xcode or Command Line Tools installed).
pub fn usable_git(
    candidate: Option<PathBuf>,
    developer_dir: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let stub = cfg!(target_os = "macos").then(|| Path::new(XCODE_GIT_STUB));
    usable_git_for_stub(candidate, stub, developer_dir)
}

fn usable_git_for_stub(
    candidate: Option<PathBuf>,
    xcode_stub: Option<&Path>,
    developer_dir: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let git = candidate?;
    if !is_executable(&git) {
        return None;
    }
    if xcode_stub.is_some_and(|stub| git == stub) {
        return developer_dir()
            .map(|dir| dir.join("usr/bin/git"))
            .filter(|real| is_executable(real));
    }
    Some(git)
}

/// Searches `path_env` for the first usable Git executable, skipping an
/// unresolved macOS `/usr/bin/git` stub if a later `PATH` entry provides Git.
pub(crate) fn find_usable_git(
    path_env: &str,
    developer_dir: impl FnMut() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let stub = cfg!(target_os = "macos").then(|| Path::new(XCODE_GIT_STUB));
    find_usable_git_for_stub(path_env, stub, developer_dir)
}

fn find_usable_git_for_stub(
    path_env: &str,
    xcode_stub: Option<&Path>,
    mut developer_dir: impl FnMut() -> Option<PathBuf>,
) -> Option<PathBuf> {
    let mut resolved_dev_dir: Option<Option<PathBuf>> = None;
    absolute_path_dirs(path_env)
        .map(|dir| Path::new(dir).join("git"))
        .find_map(|candidate| {
            usable_git_for_stub(Some(candidate), xcode_stub, || {
                resolved_dev_dir
                    .get_or_insert_with(&mut developer_dir)
                    .clone()
            })
        })
}

/// The folder `xcode-select` points at (Xcode or the Command Line Tools).
/// `xcode-select` is not itself a stub, so this never prompts to install them.
#[cfg(target_os = "macos")]
pub fn xcode_developer_dir(path_env: &str) -> Option<PathBuf> {
    let output = Invocation::new(Path::new("/usr/bin/xcode-select"), path_env)
        .arg("-p")
        .timeout(Duration::from_secs(5))
        .run()
        .inspect_err(|error| tracing::debug!(%error, "no developer tools folder for git"))
        .ok()?;
    let dir = output.stdout.trim();
    (!dir.is_empty()).then(|| PathBuf::from(dir))
}

#[cfg(not(target_os = "macos"))]
pub fn xcode_developer_dir(_path_env: &str) -> Option<PathBuf> {
    None
}

pub fn find_executable(path_env: &str, name: &str) -> Option<PathBuf> {
    absolute_path_dirs(path_env)
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| is_executable(candidate))
}

fn tailscale_with_app_fallback(
    found_on_path: Option<PathBuf>,
    bundle_candidates: &[&Path],
) -> Option<PathBuf> {
    found_on_path.or_else(|| {
        bundle_candidates
            .iter()
            .copied()
            .find(|candidate| is_executable(candidate))
            .map(Path::to_path_buf)
    })
}

/// The system's own `sandbox-exec`, never one found on `PATH`.
fn system_sandbox_exec() -> Option<PathBuf> {
    let exe = Path::new(SANDBOX_EXEC);
    (cfg!(target_os = "macos") && is_executable(exe)).then(|| exe.to_path_buf())
}

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use crate::test_support::write_executable;
    #[test]
    fn only_the_variables_cargo_sets_for_a_run_are_dropped() {
        for injected in [
            "TS_RS_EXPORT_DIR",
            "CARGO",
            "CARGO_MANIFEST_DIR",
            "CARGO_PKG_NAME",
            "CARGO_PKG_VERSION_MAJOR",
            "CARGO_BIN_NAME",
        ] {
            assert!(is_build_variable(injected), "{injected}");
        }
        for setting in [
            "CARGO_HOME",
            "CARGO_TARGET_DIR",
            "CARGO_BUILD_TARGET",
            "CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER",
            "CARGO_REGISTRIES_ACME_TOKEN",
            "CARGO_NET_GIT_FETCH_WITH_CLI",
        ] {
            assert!(!is_build_variable(setting), "{setting}");
        }
    }

    use super::*;

    #[test]
    fn tool_paths_keep_only_absolute_path_entries() {
        let tools = ToolPaths::from_path_env(
            ".:/custom/bin::bin:/another/bin",
            PathSource::LoginShell,
            None,
        );
        assert_eq!(tools.path_env, "/custom/bin:/another/bin");
    }

    #[test]
    fn extract_marked_trims_newlines_while_preserving_spaces_in_paths() {
        let with_newline = format!(
            "Welcome to fish\n{MARK_START}/Applications/Visual Studio Code.app/Contents/Resources/app/bin:/opt/homebrew/bin\n{MARK_END}\n"
        );
        assert_eq!(
            extract_marked(&with_newline).as_deref(),
            Some(
                "/Applications/Visual Studio Code.app/Contents/Resources/app/bin:/opt/homebrew/bin"
            )
        );

        let empty = format!("{MARK_START}\n{MARK_END}");
        assert_eq!(extract_marked(&empty), None);
    }

    #[test]
    fn login_shell_path_handles_fish_and_other_non_posix_shells() {
        let dir = tempfile::tempdir().unwrap();
        let write_fake_shell = |name: &str, body: &str| {
            let path = dir.path().join(name);
            write_executable(&path, body).unwrap();
            path
        };

        // Fake `fish`: requires separate `-l -i -c` flags, rejects POSIX `"$PATH"`
        // (which fish would expand space-separated), prints a greeting banner, and
        // exports colon-separated PATH to external commands like `/usr/bin/printenv`.
        let fish = write_fake_shell(
            "fish",
            r#"#!/bin/sh
if [ "$1" != "-l" ] || [ "$2" != "-i" ] || [ "$3" != "-c" ]; then
  echo "unexpected fish flags: $*" >&2
  exit 2
fi
case "$4" in
  *'$PATH'*) echo "fish expands \$PATH with spaces, not colons" >&2; exit 3 ;;
esac
echo "Welcome to fish, the friendly interactive shell"
PATH="/custom/fish/bin:/opt/homebrew/bin" /bin/sh -c "$4"
"#,
        );
        assert_eq!(
            login_shell_path_for(&fish, "/usr/bin:/bin").unwrap(),
            "/custom/fish/bin:/opt/homebrew/bin"
        );

        // Fake `nu`: rejects combined `-ilc`, accepts `-l -c`, exports colon-separated PATH.
        let nu = write_fake_shell(
            "nu",
            r#"#!/bin/sh
if [ "$1" != "-l" ] || [ "$2" != "-c" ]; then
  echo "unexpected nu flags: $*" >&2
  exit 2
fi
PATH="/custom/nu/bin:/usr/bin" /bin/sh -c "$3"
"#,
        );
        assert_eq!(
            login_shell_path_for(&nu, "/usr/bin:/bin").unwrap(),
            "/custom/nu/bin:/usr/bin"
        );

        // Fake `tcsh`: rejects `-l` combined with `-c`, accepts `-c`.
        let tcsh = write_fake_shell(
            "tcsh",
            r#"#!/bin/sh
if [ "$1" != "-c" ]; then
  echo "unexpected tcsh flags: $*" >&2
  exit 2
fi
PATH="/custom/tcsh/bin:/usr/bin" /bin/sh -c "$2"
"#,
        );
        assert_eq!(
            login_shell_path_for(&tcsh, "/usr/bin:/bin").unwrap(),
            "/custom/tcsh/bin:/usr/bin"
        );

        // Fake `zsh`: keeps POSIX `-ilc`.
        let zsh = write_fake_shell(
            "zsh",
            r#"#!/bin/sh
if [ "$1" != "-ilc" ]; then
  echo "unexpected zsh flags: $*" >&2
  exit 2
fi
PATH="/custom/zsh/bin:/usr/bin" /bin/sh -c "$2"
"#,
        );
        assert_eq!(
            login_shell_path_for(&zsh, "/usr/bin:/bin").unwrap(),
            "/custom/zsh/bin:/usr/bin"
        );
    }

    #[test]
    fn default_shell_exists_on_this_platform() {
        assert!(is_executable(Path::new(DEFAULT_SHELL)), "{DEFAULT_SHELL}");
    }

    #[test]
    fn tailscale_falls_back_to_an_executable_app_bundle_only_when_missing_from_path() {
        let dir = tempfile::tempdir().unwrap();
        let on_path = dir.path().join("tailscale");
        write_executable(&on_path, "#!/bin/sh\n").unwrap();

        let non_exec_bundle = dir.path().join("non-exec-tailscale");
        std::fs::write(&non_exec_bundle, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&non_exec_bundle, std::fs::Permissions::from_mode(0o644)).unwrap();

        let exec_bundle = dir.path().join("Tailscale");
        write_executable(&exec_bundle, "#!/bin/sh\n").unwrap();

        let missing_bundle = dir.path().join("missing-tailscale");

        assert_eq!(
            tailscale_with_app_fallback(Some(on_path.clone()), &[&exec_bundle]),
            Some(on_path),
            "keeps the PATH executable over the app bundle"
        );
        assert_eq!(
            tailscale_with_app_fallback(None, &[&missing_bundle, &non_exec_bundle, &exec_bundle]),
            Some(exec_bundle),
            "falls back to the first executable app bundle"
        );
        assert_eq!(
            tailscale_with_app_fallback(None, &[&missing_bundle, &non_exec_bundle]),
            None,
            "ignores missing and non-executable app bundle candidates"
        );
    }

    #[test]
    fn find_usable_git_skips_unresolved_stub_and_resolves_developer_tools() {
        let stub_dir = tempfile::tempdir().unwrap();
        let homebrew_dir = tempfile::tempdir().unwrap();
        let developer = tempfile::tempdir().unwrap();

        let stub = stub_dir.path().join("git");
        write_executable(&stub, "#!/bin/sh\n").unwrap();

        let stub_only_path = stub_dir.path().display().to_string();
        let mut dev_calls = 0;
        assert_eq!(
            find_usable_git_for_stub(&stub_only_path, Some(&stub), || {
                dev_calls += 1;
                Some(developer.path().to_path_buf())
            }),
            None,
            "rejects the stub when the developer folder has no git"
        );
        assert_eq!(dev_calls, 1);

        // When a later PATH entry has a real git binary, skip the unresolved stub and pick it.
        let homebrew_git = homebrew_dir.path().join("git");
        write_executable(&homebrew_git, "#!/bin/sh\n").unwrap();
        let combined_path = format!(
            "{}:{}",
            stub_dir.path().display(),
            homebrew_dir.path().display()
        );
        assert_eq!(
            find_usable_git_for_stub(&combined_path, Some(&stub), || None),
            Some(homebrew_git),
            "skips unresolved stub and falls through to later PATH entries"
        );

        // Once developer tools provide git, the stub resolves to that binary.
        let real = developer.path().join("usr/bin/git");
        std::fs::create_dir_all(real.parent().unwrap()).unwrap();
        write_executable(&real, "#!/bin/sh\n").unwrap();
        assert_eq!(
            find_usable_git_for_stub(&combined_path, Some(&stub), || {
                Some(developer.path().to_path_buf())
            }),
            Some(real)
        );
    }

    #[test]
    fn git_re_resolves_when_installed_removed_or_replaced_after_startup() {
        let first_dir = tempfile::tempdir().unwrap();
        let second_dir = tempfile::tempdir().unwrap();
        let path_env = format!(
            "{}:{}",
            first_dir.path().display(),
            second_dir.path().display()
        );
        let tools = ToolPaths::from_path_env(&path_env, PathSource::Fallback, None);
        assert!(matches!(
            tools.git(),
            Err(ToolError::Missing { tool: "git" })
        ));

        // Install into first_dir after startup -> immediately discovered and cached.
        let first_git = first_dir.path().join("git");
        write_executable(&first_git, "#!/bin/sh\n").unwrap();
        assert!(tools.git().is_ok());
        assert_eq!(tools.snapshot().git_path(), Some(first_git.as_path()));

        // Remove first_git and install into second_dir -> re-discovers second_git.
        std::fs::remove_file(&first_git).unwrap();
        let second_git = second_dir.path().join("git");
        write_executable(&second_git, "#!/bin/sh\n").unwrap();
        assert!(tools.git().is_ok());
        assert_eq!(tools.snapshot().git_path(), Some(second_git.as_path()));

        // Remove second_git -> back to Missing and snapshot no longer reports stale path.
        std::fs::remove_file(&second_git).unwrap();
        assert!(matches!(
            tools.git(),
            Err(ToolError::Missing { tool: "git" })
        ));
        assert_eq!(tools.snapshot().git_path(), None);
    }
}
