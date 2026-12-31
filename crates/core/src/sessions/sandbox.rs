//! Commands for automatic (`WorktreeOnly`) Claude Code and Pi sessions.
//!
//! Neither agent has a sandbox MergeTray can turn on and check, so
//! MergeTray runs each of their commands under macOS's `sandbox-exec` with a
//! profile of its own. A command can:
//!
//! - write only inside the worktree (not its `.git`), a private temporary
//!   folder for the session, and Cargo's lock files in its own Cargo home;
//! - read the system, the worktree, its repository's Git folder, and the
//!   toolchains (Cargo, rustup, Node managers, `PATH` folders…), and nothing
//!   else: not the rest of the home folder, other drives, logs, or caches;
//! - not inherit environment variables that look like secrets. It can still
//!   ask macOS for another process's (`kern.procargs2`), which `sandbox-exec`
//!   has no rule for;
//! - not use the network, and not reach other apps' services (`open`,
//!   Apple events), which would run outside the sandbox;
//! - not make symlinks or hard links, nor move existing ones. MergeTray checks
//!   the paths of an agent's file tools (no links on the way) before the
//!   agent, outside the sandbox, opens them. A command running at the same
//!   time, or one left running, could otherwise swap a checked folder for a
//!   link in between and send an edit outside the worktree. Builds still work:
//!   Cargo copies where it can't hard-link;
//! - not outlive its command, as far as the sandbox's shell gets to clean up:
//!   once the command ends, or times out, every process in its sandbox is
//!   stopped, however it detached. A `SIGKILL` of that shell (MergeTray or
//!   the agent stopping a command, or the command itself) skips the cleanup;
//!   what's left can still only do what the sandbox allows.
//!
//! Cargo gets a home folder of its own beside the session's temporary folder,
//! which links to the real one's contents except its lock and usage-tracking
//! files. The person's own Cargo trusts those files, so commands keep their
//! hands off the real ones. Commands can write only those files in it, so its
//! links stay where MergeTray put them.
//!
//! Codex brings its own sandbox for the same policy, and Antigravity's runs
//! with the access its step was given, so neither comes through here.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::Session;
use crate::domain::Environment;
use crate::error::CoreError;
use crate::service::Core;

/// Runs one command in the sandbox: `$1` is how many seconds it may run, `$2`
/// the command, run by `zsh -f` (`-f` skips the user's startup files, which
/// live in the home folder the sandbox can't read; `+o bgnice` keeps zsh from
/// lowering background jobs' priority, which the sandbox refuses).
///
/// Afterwards it stops every other process in the sandbox. A sandboxed process
/// may signal only processes in its own sandbox, so the ones `kill -0`
/// reaches are exactly those the command started, including any that
/// detached with `setsid` or `nohup`. That it can't signal its parent,
/// outside the sandbox, is checked first: without that confinement it would
/// reach every process of the person's, so the command doesn't run at all.
///
/// macOS's `kill -9 -1` also stops the process that sends it, and misses
/// processes forked while it runs, so the sweep instead goes through the
/// process ids handed out since this shell started (they're given out in
/// order), round after round until a round finds nothing left. Only then
/// does `kill -9 -1` end this shell, after it has written the command's exit
/// code to file descriptor 3, which [`REPORT`] reads.
///
/// The timeout lives here too, so the sandbox, not the agent, stops a command
/// that runs too long, and cleans up after it.
const RUN: &str = r#"if [[ $PPID -le 1 ]] || kill -0 $PPID 2>/dev/null; then
  print -u2 "MergeTray couldn't confine this command's processes to its sandbox, so it didn't run it."
  print -u3 125
  exit 125
fi
sweep() {
  local found=1 pid=$$ last
  /usr/bin/true & last=$!
  wait $last 2>/dev/null
  while (( pid != last )); do
    (( pid = pid >= 99999 ? 2 : pid + 1 ))
    (( pid == $$ )) && continue
    kill -0 $pid 2>/dev/null || continue
    kill -9 $pid 2>/dev/null
    found=0
  done
  return $found
}
finish() {
  trap - TERM INT HUP
  local round=0
  while sweep && (( ++round < 100 )); do wait 2>/dev/null; done
  print -u3 $1
  exec 3>&-
  kill -9 -1
}
trap 'finish 143' TERM INT HUP
/bin/zsh -f +o bgnice -c "$2" 3>&- &
run=$!
{ sleep "$1"; print -u2 "The command timed out after $1 seconds."; kill -9 $run; } 3>&- &
wait $run
finish $?"#;

/// Runs [`RUN`], given as its arguments, outside the sandbox, and ends with
/// the exit code it reports on file descriptor 3. [`RUN`] itself is stopped by
/// its last `kill -9 -1`, so its own exit status says nothing.
///
/// First it drops environment variables that look like secrets, by name or
/// because they hold a URL with a password. That's done out here so no process
/// in the sandbox starts with them. (zsh itself drops variables whose names it
/// can't use, such as npm's `npm_config_//registry…:_authToken`.)
const REPORT: &str = r#"for name in ${(k)parameters[(R)*export*]}; do
  if [[ ${(U)name} =~ '(TOKEN|SECRET|PASSWORD|PASSWD|PASSPHRASE|CREDENTIALS?|API_?KEY|_KEY|_AUTH|_PAT)(_|$)' ||
        ${(P)name} =~ '://[^/@]*:[^/@]+@' ]]; then
    unset $name
  fi
done
exec 4>&1
code=$("$@" 3>&1 1>&4 4>&-)
exec 4>&-
if [[ $code != <-> ]]; then
  print -u2 "MergeTray's sandbox ended without saying how the command did."
  exit 125
fi
exit $code"#;

/// The shell that runs [`REPORT`] outside the sandbox; its `$0` names it in
/// error messages.
const OUTSIDE: [&str; 5] = ["/bin/zsh", "-f", "-c", REPORT, "mergetray-sandbox"];

/// The shell that runs [`RUN`] inside it.
const SHELL: [&str; 6] = ["/bin/zsh", "-f", "+o", "bgnice", "-c", RUN];

/// Cargo's lock and usage-tracking files in its home folder, which every
/// build takes or updates, even offline with everything downloaded. The
/// person's own Cargo trusts them (it follows the lock file and deletes what
/// the usage database says is unused), so commands get their own, in the
/// session's Cargo home, rather than links to the real ones.
const CARGO_LOCKS: &[&str] = &[
    ".package-cache",
    ".package-cache-mutate",
    ".global-cache",
    ".global-cache-journal",
    ".global-cache-wal",
    ".global-cache-shm",
];

/// Cargo's credentials, which stay unreadable.
const CARGO_SECRETS: &[&str] = &["credentials", "credentials.toml"];

/// Claude Code's default and longest `Bash` timeouts, in milliseconds.
const CLAUDE_DEFAULT_TIMEOUT_MS: u64 = 120_000;
const CLAUDE_MAX_TIMEOUT_MS: u64 = 600_000;
/// How much longer Claude Code waits than the sandbox's own timeout, so the
/// sandbox stops a slow command, and everything it started, first.
const CLAUDE_TIMEOUT_GRACE_MS: u64 = 10_000;
/// The longest the sandbox lets a Claude Code command run.
const CLAUDE_SANDBOX_MAX_MS: u64 = CLAUDE_MAX_TIMEOUT_MS - CLAUDE_TIMEOUT_GRACE_MS;

/// Toolchains under the home folder that builds, tests, and linters read.
const HOME_TOOLCHAINS: &[&str] = &[
    ".cargo",
    ".rustup",
    ".nvm",
    ".volta",
    ".fnm",
    ".bun",
    ".deno",
    ".asdf",
    ".pyenv",
    ".rbenv",
    "go",
    ".local/bin",
    ".local/share/pnpm",
    ".local/share/mise",
    ".local/share/fnm",
    "Library/pnpm",
    ".gitconfig",
    ".config/git",
    // The package managers Corepack downloaded, which its `pnpm` and `yarn` run.
    ".cache/node/corepack",
];

/// Variables naming a toolchain's folder, for one kept outside the home folder.
const TOOLCHAIN_VARS: &[&str] = &[
    "RUSTUP_HOME",
    "COREPACK_HOME",
    "DEVELOPER_DIR",
    "GOPATH",
    "GOROOT",
    "JAVA_HOME",
    "NVM_DIR",
    "PNPM_HOME",
    "VOLTA_HOME",
];

/// Where macOS and what's installed for everyone live. Commands read these,
/// and of the rest only what a session's [`SandboxPaths`] name, so a place
/// nobody thought of stays unreadable.
const SYSTEM_READS: &[&str] = &[
    "/Applications",
    "/Library/Apple",
    "/Library/Developer",
    "/Library/Frameworks",
    "/Library/Java",
    "/Library/Perl",
    "/Library/Preferences",
    "/Library/Python",
    "/Library/Ruby",
    "/System",
    "/bin",
    "/dev",
    "/nix/store",
    "/opt",
    "/private/etc",
    "/private/var/db/dyld",
    "/private/var/db/oah",
    "/private/var/db/timezone",
    "/private/var/db/xcode_select_link",
    "/private/var/select",
    "/sbin",
    "/usr",
];

/// What services installed there keep, such as local databases.
const SYSTEM_DATA: &[&str] = &["/opt/homebrew/var", "/opt/local/var", "/usr/local/var"];

/// Credentials inside those toolchains, which stay unreadable. The last is
/// where Git's `store` helper can save passwords.
const HOME_SECRETS: &[&str] = &[
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".config/git/credentials",
];

/// What any process needs to start, find users, and use a terminal. Other
/// services stay out of reach: `open`, Apple events, and the like run their
/// work in another process, outside the sandbox.
const BASE: &str = r#"(version 1)
(deny default)
(allow process-exec process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow user-preference-read)
(allow sysctl-read)
(allow ipc-posix-sem)
(allow pseudo-tty)
(allow mach-lookup
  (global-name "com.apple.system.opendirectoryd.libinfo")
  (global-name "com.apple.system.notification_center")
  (global-name "com.apple.PowerManagement.control")
  (global-name "com.apple.logd"))
(allow file-read* file-write* file-ioctl
  (literal "/dev/null")
  (literal "/dev/zero")
  (literal "/dev/tty")
  (literal "/dev/ptmx")
  (literal "/dev/dtracehelper")
  (regex #"^/dev/fd/")
  (regex #"^/dev/ttys[0-9]+$"))
(allow file-read-metadata)
(allow file-read* (literal "/"))
"#;

/// No symlinks or hard links: creating one, copying one in, or renaming an
/// existing one (a rename creates the link at its new name). Nor cloning a
/// folder or a link: `clonefile` copies a whole folder, links and all, in one
/// step. Files can still be cloned, which is how Rust's `fs::copy`, and so
/// Cargo, copies on APFS.
const NO_LINKS: &str = "(deny file-write-create (vnode-type SYMLINK))\n(deny file-link)\n\
(deny file-clone (vnode-type DIRECTORY) (vnode-type SYMLINK))\n";

/// Where a session's commands may read and write.
#[derive(Debug, Clone)]
pub(crate) struct SandboxPaths<'a> {
    pub(crate) worktree: &'a Path,
    /// The session's own temporary folder, given to commands as `TMPDIR`.
    pub(crate) temp: &'a Path,
    pub(crate) home: Option<&'a Path>,
    /// `CARGO_HOME`, when it's set; otherwise `.cargo` in the home folder.
    pub(crate) cargo_home: Option<&'a Path>,
    /// The `PATH` commands get, whose folders are readable.
    pub(crate) path_env: &'a str,
    /// Toolchain folders named by [`TOOLCHAIN_VARS`], also readable.
    pub(crate) toolchains: &'a [PathBuf],
    /// Temporary folders other programs share, kept unreadable.
    pub(crate) shared_temp: &'a [PathBuf],
}

/// A session's command sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sandbox {
    prefix: Vec<String>,
}

impl Sandbox {
    pub(crate) fn new(exe: &Path, paths: &SandboxPaths<'_>) -> Result<Self, CoreError> {
        // The sandbox matches real paths, so every rule names one.
        let worktree = real(paths.worktree)?;
        let temp = real(paths.temp)?;
        let home = paths.home.map(real).transpose()?;
        let mut readable = vec![worktree.clone(), temp.clone()];
        readable.extend(git_dir(&worktree));
        let mut secrets = Vec::new();
        let mut hidden: Vec<PathBuf> = paths
            .shared_temp
            .iter()
            .filter_map(|dir| dir.canonicalize().ok())
            .collect();
        if let Some(home) = &home {
            hidden.push(home.clone());
            readable.extend(
                HOME_TOOLCHAINS
                    .iter()
                    .filter_map(|dir| home.join(dir).canonicalize().ok()),
            );
            secrets.extend(HOME_SECRETS.iter().map(|file| home.join(file)));
        }
        // One as broad as the home folder, or that holds it, opens too much.
        readable.extend(
            std::env::split_paths(paths.path_env)
                .chain(paths.toolchains.iter().cloned())
                .filter(|dir| dir.is_absolute())
                .filter_map(|dir| dir.canonicalize().ok())
                .filter(|dir| {
                    dir.parent().is_some()
                        && home.as_ref().is_none_or(|home| !home.starts_with(dir))
                }),
        );
        let cargo_home = paths
            .cargo_home
            .map(Path::to_path_buf)
            .or_else(|| home.as_ref().map(|home| home.join(".cargo")))
            .and_then(|dir| dir.canonicalize().ok());
        let mut session_cargo = None;
        let mut cargo_locks = Vec::new();
        if let Some(cargo) = &cargo_home {
            readable.push(cargo.clone());
            secrets.extend(CARGO_SECRETS.iter().map(|file| cargo.join(file)));
            let own = session_cargo_home(cargo, &temp)?;
            readable.push(own.clone());
            cargo_locks.extend(CARGO_LOCKS.iter().map(|file| own.join(file)));
            session_cargo = Some(own);
        }
        // The sandbox matches real paths, so a link's own name doesn't cover
        // the file it leads to.
        let targets: Vec<PathBuf> = secrets
            .iter()
            .filter_map(|file| file.canonicalize().ok())
            .collect();
        secrets.extend(targets);
        let mut profile = BASE.to_owned();
        hidden.extend(SYSTEM_DATA.iter().map(PathBuf::from));
        let system: Vec<PathBuf> = SYSTEM_READS.iter().map(PathBuf::from).collect();
        rule(&mut profile, "allow file-read*", "subpath", &system)?;
        rule(&mut profile, "deny file-read*", "subpath", &hidden)?;
        rule(&mut profile, "allow file-read*", "subpath", &readable)?;
        rule(&mut profile, "deny file-read*", "literal", &secrets)?;
        rule(
            &mut profile,
            "allow file-write*",
            "subpath",
            &[worktree.clone(), temp.clone()],
        )?;
        rule(
            &mut profile,
            "deny file-write*",
            "subpath",
            &[worktree.join(".git")],
        )?;
        // In the session's Cargo home, only the files Cargo itself writes:
        // the folder and its links can't be moved, removed, or replaced.
        rule(&mut profile, "allow file-write*", "literal", &cargo_locks)?;
        // Last, so no write rule above lets a command make a link.
        profile.push_str(NO_LINKS);
        let mut prefix: Vec<String> = OUTSIDE.map(str::to_owned).into();
        prefix.extend([
            exe.display().to_string(),
            "-p".to_owned(),
            profile,
            "/usr/bin/env".to_owned(),
            // A target folder set for the whole computer is outside the
            // worktree, where builds can't write; they use the worktree's.
            "-u".to_owned(),
            "CARGO_TARGET_DIR".to_owned(),
            // A compiler cache set in Cargo's configuration, such as sccache,
            // works through a server commands can't reach. Empty turns it off.
            "RUSTC_WRAPPER=".to_owned(),
            format!("TMPDIR={}/", temp.display()),
            // npm's cache is in the home folder; it gets one of its own.
            format!("npm_config_cache={}", temp.join("npm").display()),
        ]);
        if let Some(cargo) = &session_cargo {
            prefix.extend([
                format!("CARGO_HOME={}", cargo.display()),
                // Its cleanup would delete from the real registry, which
                // commands can't write; the person's own Cargo does it.
                "CARGO_CACHE_AUTO_CLEAN_FREQUENCY=never".to_owned(),
            ]);
        }
        prefix.extend(SHELL.map(str::to_owned));
        // `RUN`'s `$0`, which names it in error messages.
        prefix.push("mergetray-sandbox".to_owned());
        Ok(Self { prefix })
    }

    /// The program and arguments that run a shell command in the sandbox.
    /// Two arguments follow: how many seconds the command may run, then the
    /// command itself.
    pub(crate) fn prefix(&self) -> &[String] {
        &self.prefix
    }

    /// One shell command line that runs `command` in the sandbox, for at most
    /// `seconds`.
    pub(crate) fn wrap(&self, command: &str, seconds: u64) -> String {
        let seconds = seconds.to_string();
        self.prefix
            .iter()
            .map(String::as_str)
            .chain([seconds.as_str(), command])
            .map(shell_quote)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl Core {
    /// Whether `session` can run commands on this computer.
    pub(crate) fn session_commands(&self, session: &Session) -> super::policy::SessionCommands {
        super::policy::commands(
            &session.execution_policy,
            session.provider,
            self.deps.tools.sandbox_exec.is_some(),
        )
    }

    /// The sandbox an automatic Claude Code or Pi session runs its commands
    /// in. `None` when the session's commands don't come through MergeTray,
    /// or this computer has no `sandbox-exec` (the session then has none).
    pub(super) fn command_sandbox(
        &self,
        session: &Session,
        environment: &Environment,
    ) -> Result<Option<Sandbox>, CoreError> {
        if !super::policy::sandboxes_commands(&session.execution_policy, session.provider) {
            return Ok(None);
        }
        let Some(exe) = &self.deps.tools.sandbox_exec else {
            return Ok(None);
        };
        let temp = self
            .deps
            .chats_root
            .with_file_name("sandbox")
            .join(session.id.to_string());
        crate::fs_security::ensure_private_dir(&temp)?;
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let toolchains: Vec<PathBuf> = TOOLCHAIN_VARS
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect();
        let shared = [std::env::temp_dir(), PathBuf::from("/private/tmp")];
        Sandbox::new(
            exe,
            &SandboxPaths {
                worktree: Path::new(&environment.path),
                temp: &temp,
                home: home.as_deref(),
                cargo_home: cargo_home.as_deref(),
                path_env: &self.agent_path.value,
                toolchains: &toolchains,
                shared_temp: &shared,
            },
        )
        .map(Some)
    }
}

/// Claude Code's answer to an automatic session's `Bash` request: run the
/// command, in the sandbox and in the foreground (the session has no tools to
/// read a background command's output, and the sandbox stops whatever a
/// command leaves running). The sandbox keeps the command's timeout, and
/// Claude Code waits a little longer, so the sandbox's cleanup runs first.
pub(super) fn claude_bash(sandbox: &Sandbox, request: &Value) -> Option<Value> {
    let mut input = request.get("input")?.as_object()?.clone();
    let command = input.get("command")?.as_str()?;
    let requested = input
        .get("timeout")
        .and_then(Value::as_u64)
        .unwrap_or(CLAUDE_DEFAULT_TIMEOUT_MS)
        .min(CLAUDE_SANDBOX_MAX_MS);
    let seconds = requested.div_ceil(1000).max(1);
    let wrapped = sandbox.wrap(command, seconds);
    let _command = input.insert("command".to_owned(), json!(wrapped));
    let _timeout = input.insert(
        "timeout".to_owned(),
        json!(
            seconds
                .saturating_mul(1000)
                .saturating_add(CLAUDE_TIMEOUT_GRACE_MS)
        ),
    );
    let _background = input.insert("run_in_background".to_owned(), json!(false));
    let _unsandboxed = input.remove("dangerouslyDisableSandbox");
    Some(json!({ "behavior": "allow", "updatedInput": input }))
}

fn real(path: &Path) -> Result<PathBuf, CoreError> {
    path.canonicalize().map_err(|error| {
        CoreError::invalid(format!(
            "Couldn't set up the command sandbox for {}: {error}",
            path.display()
        ))
    })
}

/// The session's Cargo home, beside its temporary folder `temp`.
fn session_cargo_dir(temp: &Path) -> PathBuf {
    let mut name = temp.file_name().unwrap_or_default().to_os_string();
    name.push(".cargo");
    temp.with_file_name(name)
}

/// Removes `path`, whatever it is, without following a link.
fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        // `remove_dir_all` doesn't follow links inside it.
        Ok(found) if found.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Sets up the Cargo home a session's commands use, beside its temporary
/// folder: links to everything in the real one, `real`, except its
/// credentials and the files in [`CARGO_LOCKS`], which Cargo then creates
/// there. MergeTray makes the links, outside the sandbox. The folder is
/// outside what commands can write, apart from those files, so they can't
/// move it, or a link in it, into the worktree, where a file tool's checked
/// path could then lead through a link into the real Cargo home.
fn session_cargo_home(real: &Path, temp: &Path) -> Result<PathBuf, CoreError> {
    let dir = session_cargo_dir(temp);
    let set_up = || -> std::io::Result<()> {
        // Where it used to be, inside the folder commands can write.
        remove(&temp.join("cargo"))?;
        // Commands may have left lock files; start from nothing.
        remove(&dir)?;
        std::fs::create_dir(&dir)?;
        for entry in std::fs::read_dir(real)? {
            let name = entry?.file_name();
            let own = name
                .to_str()
                .is_some_and(|name| CARGO_LOCKS.contains(&name) || CARGO_SECRETS.contains(&name));
            if !own {
                std::os::unix::fs::symlink(real.join(&name), dir.join(&name))?;
            }
        }
        Ok(())
    };
    set_up().map_err(|error| {
        CoreError::invalid(format!(
            "Couldn't set up Cargo's folder for the command sandbox in {}: {error}",
            dir.display()
        ))
    })?;
    Ok(dir)
}

/// The Git folder a linked worktree's `.git` file points into: the clone's
/// own, which holds the objects and refs `git status` and `git diff` read.
fn git_dir(worktree: &Path) -> Option<PathBuf> {
    let link = std::fs::read_to_string(worktree.join(".git")).ok()?;
    let gitdir = PathBuf::from(link.strip_prefix("gitdir:")?.trim());
    let gitdir = worktree.join(gitdir);
    let common = std::fs::read_to_string(gitdir.join("commondir"))
        .map_or_else(|_missing| gitdir.clone(), |dir| gitdir.join(dir.trim()));
    common.canonicalize().ok()
}

/// Adds `(<action> (<filter> "path") …)` for `paths`, if there are any.
fn rule(
    profile: &mut String,
    action: &str,
    filter: &str,
    paths: &[PathBuf],
) -> Result<(), CoreError> {
    if paths.is_empty() {
        return Ok(());
    }
    profile.push('(');
    profile.push_str(action);
    for path in paths {
        let text = path
            .to_str()
            .filter(|text| !text.chars().any(char::is_control));
        let Some(text) = text else {
            return Err(CoreError::invalid(format!(
                "The command sandbox can't name {}.",
                path.display()
            )));
        };
        profile.push_str(" (");
        profile.push_str(filter);
        profile.push_str(" \"");
        profile.push_str(&text.replace('\\', "\\\\").replace('"', "\\\""));
        profile.push_str("\")");
    }
    profile.push_str(")\n");
    Ok(())
}

pub(super) fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    use crate::tools::process::{CommandOutput, Invocation};

    struct Fixture {
        _root: tempfile::TempDir,
        home: PathBuf,
        worktree: PathBuf,
        temp: PathBuf,
        shared: PathBuf,
        /// Somewhere else on the computer, such as an external drive, with
        /// a `PATH` folder in it.
        drive: PathBuf,
    }

    /// A home folder with a secret, a toolchain, a worktree whose Git folder
    /// lives in a clone beside it, and a shared temporary folder.
    fn fixture() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let root_path = root.path().canonicalize().unwrap();
        let home = root_path.join("home");
        let clone = home.join("clone");
        let worktree = home.join("worktrees").join("feature");
        let temp = home.join("data").join("sandbox").join("session");
        let shared = root_path.join("shared-tmp");
        let drive = root_path.join("drive");
        for dir in [
            &clone.join(".git").join("worktrees").join("feature"),
            &worktree,
            &temp,
            &shared,
            &home.join(".ssh"),
            &home.join(".cargo").join("bin"),
            &home.join("tools").join("bin"),
            &home.join(".cache").join("node").join("corepack"),
            &drive.join("bin"),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(home.join(".ssh").join("id_ed25519"), "secret").unwrap();
        std::fs::write(home.join(".cargo").join("credentials.toml"), "token").unwrap();
        std::fs::write(home.join(".cargo").join("config.toml"), "[build]").unwrap();
        std::fs::write(home.join(".cargo").join(".package-cache"), "").unwrap();
        std::fs::write(home.join(".cargo").join(".global-cache"), "").unwrap();
        std::fs::write(home.join("tools").join("bin").join("tool"), "tool").unwrap();
        std::fs::write(shared.join("other-app"), "private").unwrap();
        std::fs::write(drive.join("photo"), "private").unwrap();
        std::fs::write(drive.join("bin").join("tool"), "drive tool").unwrap();
        let gitdir = clone.join(".git").join("worktrees").join("feature");
        std::fs::write(gitdir.join("commondir"), "../..").unwrap();
        std::fs::write(clone.join(".git").join("config"), "[core]").unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", gitdir.display()),
        )
        .unwrap();
        std::fs::write(worktree.join("code.rs"), "fn main() {}").unwrap();
        Fixture {
            _root: root,
            home,
            worktree,
            temp,
            shared,
            drive,
        }
    }

    fn sandbox(fixture: &Fixture, exe: &Path) -> Sandbox {
        let path_env = format!(
            "{}:{}:/usr/bin:/bin",
            fixture.home.join("tools").join("bin").display(),
            fixture.drive.join("bin").display()
        );
        Sandbox::new(
            exe,
            &SandboxPaths {
                worktree: &fixture.worktree,
                temp: &fixture.temp,
                home: Some(&fixture.home),
                cargo_home: None,
                path_env: &path_env,
                toolchains: &[],
                shared_temp: std::slice::from_ref(&fixture.shared),
            },
        )
        .unwrap()
    }

    fn profile(sandbox: &Sandbox) -> &str {
        let flag = sandbox.prefix().iter().position(|arg| arg == "-p").unwrap();
        sandbox.prefix().get(flag + 1).unwrap()
    }

    #[test]
    fn the_prefix_runs_a_shell_in_the_sandbox_with_the_session_temp_folder() {
        let fixture = fixture();
        let sandbox = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        let prefix = sandbox.prefix();
        assert_eq!(prefix.get(..5).unwrap(), OUTSIDE.map(str::to_owned));
        assert_eq!(
            prefix.get(5).map(String::as_str),
            Some("/usr/bin/sandbox-exec")
        );
        assert_eq!(prefix.get(6).map(String::as_str), Some("-p"));
        assert_eq!(
            prefix.get(8..).unwrap(),
            [
                "/usr/bin/env".to_owned(),
                "-u".to_owned(),
                "CARGO_TARGET_DIR".to_owned(),
                "RUSTC_WRAPPER=".to_owned(),
                format!("TMPDIR={}/", fixture.temp.display()),
                format!("npm_config_cache={}/npm", fixture.temp.display()),
                format!("CARGO_HOME={}.cargo", fixture.temp.display()),
                "CARGO_CACHE_AUTO_CLEAN_FREQUENCY=never".to_owned(),
                "/bin/zsh".to_owned(),
                "-f".to_owned(),
                "+o".to_owned(),
                "bgnice".to_owned(),
                "-c".to_owned(),
                RUN.to_owned(),
                "mergetray-sandbox".to_owned(),
            ]
        );
    }

    #[test]
    fn the_profile_denies_by_default_and_allows_writes_only_to_the_worktree_and_temp() {
        let fixture = fixture();
        let sandbox = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        let profile = profile(&sandbox);
        assert!(profile.contains("(deny default)"), "{profile}");
        assert!(!profile.contains("network"), "{profile}");
        let worktree = fixture.worktree.display().to_string();
        assert!(
            profile.contains(&format!("(allow file-write* (subpath \"{worktree}\")")),
            "{profile}"
        );
        assert!(
            profile.contains(&format!("(deny file-write* (subpath \"{worktree}/.git\"))")),
            "{profile}"
        );
        // The repository's Git folder is readable, for `git status` and `git diff`.
        let git = fixture.home.join("clone").join(".git");
        assert!(
            profile.contains(&format!("(subpath \"{}\")", git.display())),
            "{profile}"
        );
        // Reads are allowed only by place.
        assert!(!profile.contains("(allow file-read*)"), "{profile}");
        // Nothing in Cargo's real home is writable, not even its lock files.
        let cargo = fixture.home.join(".cargo").display().to_string();
        assert!(
            !profile
                .lines()
                .any(|line| line.starts_with("(allow file-write*") && line.contains(&cargo)),
            "{profile}"
        );
        // Links are denied last, after every rule that allows a write.
        assert!(profile.ends_with(NO_LINKS), "{profile}");
    }

    #[test]
    fn commands_get_a_cargo_home_of_their_own_that_links_to_the_real_one() {
        let fixture = fixture();
        // Where it used to be, inside the folder commands write: a command
        // made it a link out of there.
        let legacy = fixture.temp.join("cargo");
        std::os::unix::fs::symlink(&fixture.worktree, &legacy).unwrap();
        let made = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        assert!(std::fs::symlink_metadata(&legacy).is_err());
        assert!(
            fixture.worktree.join("code.rs").exists(),
            "followed the link"
        );
        // It's beside the temporary folder now, and commands write only
        // Cargo's own files in it.
        let cargo = fixture
            .home
            .join("data")
            .join("sandbox")
            .join("session.cargo");
        assert!(std::fs::symlink_metadata(&cargo).unwrap().is_dir());
        let profile = profile(&made);
        assert!(
            profile.contains(&format!(
                "(allow file-write* (literal \"{}\")",
                cargo.join(".package-cache").display()
            )),
            "{profile}"
        );
        assert!(!cargo.starts_with(&fixture.temp));
        assert!(
            !profile.contains(&format!("file-write* (subpath \"{}\")", cargo.display())),
            "{profile}"
        );
        let real = fixture.home.join(".cargo");
        for linked in ["bin", "config.toml"] {
            assert_eq!(
                std::fs::read_link(cargo.join(linked)).unwrap(),
                real.join(linked)
            );
        }
        for own in [".package-cache", ".global-cache", "credentials.toml"] {
            assert!(
                std::fs::symlink_metadata(cargo.join(own)).is_err(),
                "{own} is linked"
            );
        }
        // Made afresh each time: what commands left there goes.
        std::fs::write(cargo.join("left-over"), "x").unwrap();
        let _again = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        assert!(!cargo.join("left-over").exists());
        assert!(cargo.join("bin").exists());
    }

    #[test]
    fn the_profile_refuses_paths_it_cannot_quote() {
        let fixture = fixture();
        let worktree = fixture.home.join("bad\nname");
        std::fs::create_dir_all(&worktree).unwrap();
        let error = Sandbox::new(
            Path::new("/usr/bin/sandbox-exec"),
            &SandboxPaths {
                worktree: &worktree,
                temp: &fixture.temp,
                home: Some(&fixture.home),
                cargo_home: None,
                path_env: "/usr/bin",
                toolchains: &[],
                shared_temp: &[],
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("sandbox"), "{error}");
    }

    #[test]
    fn claude_bash_runs_the_command_in_the_sandbox_in_the_foreground() {
        let fixture = fixture();
        let sandbox = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        let request = json!({ "tool_name": "Bash", "input": {
            "command": "cargo test", "description": "Run tests", "timeout": 600_000,
            "run_in_background": true, "dangerouslyDisableSandbox": true,
        } });
        // The sandbox times the command out before Claude Code would.
        assert_eq!(
            claude_bash(&sandbox, &request),
            Some(json!({ "behavior": "allow", "updatedInput": {
                "command": sandbox.wrap("cargo test", 590), "description": "Run tests",
                "timeout": 600_000, "run_in_background": false,
            } }))
        );
        let default = json!({ "tool_name": "Bash", "input": { "command": "ls" } });
        assert_eq!(
            claude_bash(&sandbox, &default),
            Some(json!({ "behavior": "allow", "updatedInput": {
                "command": sandbox.wrap("ls", 120), "timeout": 130_000,
                "run_in_background": false,
            } }))
        );
        let short = json!({ "tool_name": "Bash", "input": { "command": "ls", "timeout": 1500 } });
        assert_eq!(
            claude_bash(&sandbox, &short).unwrap()["updatedInput"]["command"],
            json!(sandbox.wrap("ls", 2))
        );
        for malformed in [
            json!({ "tool_name": "Bash" }),
            json!({ "tool_name": "Bash", "input": { "command": 7 } }),
            json!({ "tool_name": "Bash", "input": "cargo test" }),
        ] {
            assert_eq!(claude_bash(&sandbox, &malformed), None, "{malformed}");
        }
    }

    /// `wrap` starts `/bin/zsh`, which only macOS is sure to have; the
    /// sandbox exists only there.
    #[cfg(target_os = "macos")]
    #[test]
    fn wrap_quotes_each_argument_as_one() {
        let fixture = fixture();
        // Stands in for `sandbox-exec`: prints the arguments it was given.
        let fake = fixture.temp.join("fake-sandbox-exec");
        crate::test_support::write_executable(&fake, "#!/bin/sh\nprintf '%s\\0' \"$@\"\n").unwrap();
        let sandbox = sandbox(&fixture, &fake);
        let command = r#"printf '%s|' "it's" "$TMPDIR" ; echo "done""#;
        let output = Invocation::new(Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", &sandbox.wrap(command, 7)])
            .output()
            .unwrap();
        let received: Vec<&str> = output.stdout.split_terminator('\0').collect();
        let expected: Vec<&str> = sandbox
            .prefix()
            .iter()
            .skip(OUTSIDE.len() + 1)
            .map(String::as_str)
            .chain(["7", command])
            .collect();
        assert_eq!(received, expected);
    }

    /// Runs `command` in the real sandbox from the worktree, for at most
    /// `seconds`.
    #[cfg(target_os = "macos")]
    fn run_for(fixture: &Fixture, seconds: u64, command: &str) -> CommandOutput {
        let sandbox = sandbox(fixture, Path::new("/usr/bin/sandbox-exec"));
        run_in(
            &sandbox,
            &fixture.worktree,
            "/usr/bin:/bin",
            seconds,
            command,
        )
    }

    #[cfg(target_os = "macos")]
    fn run(fixture: &Fixture, command: &str) -> CommandOutput {
        run_for(fixture, 20, command)
    }

    #[cfg(target_os = "macos")]
    fn run_in(
        sandbox: &Sandbox,
        cwd: &Path,
        path_env: &str,
        seconds: u64,
        command: &str,
    ) -> CommandOutput {
        let (program, args) = sandbox.prefix().split_first().unwrap();
        Invocation::new(Path::new(program), path_env)
            .args(args)
            .arg(seconds.to_string())
            .arg(command)
            .cwd(cwd)
            .timeout(std::time::Duration::from_secs(seconds.saturating_add(30)))
            .output()
            .unwrap()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_keep_their_output_and_exit_code_and_time_out_in_the_sandbox() {
        let fixture = fixture();
        let output = run(&fixture, "echo out; echo err >&2; exit 3");
        assert_eq!(output.code, Some(3), "{output:?}");
        assert_eq!(output.stdout, "out\n");
        assert_eq!(output.stderr, "err\n");
        let slow = run_for(&fixture, 1, "sleep 10; echo late");
        assert!(!slow.success, "{slow:?}");
        assert!(!slow.stdout.contains("late"), "{slow:?}");
        assert!(
            slow.stderr.contains("timed out after 1 seconds"),
            "{slow:?}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn nothing_a_command_starts_outlives_it() {
        let fixture = fixture();
        // Each would write a file a second after its command returned: in the
        // background, detached into its own session, and ignoring hangups.
        let output = run(
            &fixture,
            "(sleep 1; echo x > background) >/dev/null 2>&1 &\n\
             /usr/bin/perl -MPOSIX -e 'exit if fork; POSIX::setsid(); sleep 1; open my $f, \">\", \"detached\"' >/dev/null 2>&1 &\n\
             /usr/bin/nohup /bin/sh -c 'sleep 1; echo x > nohup' >/dev/null 2>&1 &\n\
             echo started",
        );
        assert!(output.success, "{output:?}");
        assert_eq!(output.stdout, "started\n");
        std::thread::sleep(std::time::Duration::from_secs(2));
        for name in ["background", "detached", "nohup"] {
            assert!(
                !fixture.worktree.join(name).exists(),
                "{name} kept running after its command"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn processes_that_keep_forking_dont_outlive_their_command() {
        let fixture = fixture();
        // Keeps starting processes that would each write a file a second later.
        let output = run(
            &fixture,
            "(while :; do (/bin/sleep 1; echo x > respawned) & /bin/sleep 0.02; done) >/dev/null 2>&1 &\n\
             /bin/sleep 0.3; echo started",
        );
        assert_eq!(output.code, Some(0), "{output:?}");
        assert_eq!(output.stderr, "", "{output:?}");
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(!fixture.worktree.join("respawned").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_cleanup_leaves_processes_outside_the_sandbox_running() {
        let fixture = fixture();
        let mut outside =
            crate::tools::process::spawn_group(std::process::Command::new("/bin/sleep").arg("30"))
                .unwrap();
        let output = run(&fixture, "/bin/sleep 30 &\necho done");
        assert!(output.success, "{output:?}");
        let still_running = outside.try_wait().unwrap().is_none();
        crate::tools::process::kill_group(&outside);
        let _reaped = outside.wait();
        assert!(
            still_running,
            "the sandbox's cleanup stopped a process outside it"
        );
    }

    /// The point of the sandbox: review fixes run the repository's checks.
    /// Cargo takes locks in its home folder even offline, so a real build is
    /// the test.
    #[cfg(target_os = "macos")]
    #[test]
    fn cargo_checks_a_crate_in_the_sandbox() {
        let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
            return;
        };
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("crate");
        let temp = root.path().join("temp");
        std::fs::create_dir_all(worktree.join("src")).unwrap();
        std::fs::create_dir_all(&temp).unwrap();
        std::fs::write(
            worktree.join("Cargo.toml"),
            "[package]\nname = \"sandboxed\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(worktree.join("src").join("lib.rs"), "pub fn f() {}\n").unwrap();
        // Stands in for `sccache`, whose server the sandbox can't reach.
        std::fs::create_dir(worktree.join(".cargo")).unwrap();
        std::fs::write(
            worktree.join(".cargo").join("config.toml"),
            "[build]\nrustc-wrapper = \"/usr/bin/false\"\n",
        )
        .unwrap();
        let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        let path_env = std::env::var("PATH").unwrap_or_default();
        let sandbox = Sandbox::new(
            Path::new("/usr/bin/sandbox-exec"),
            &SandboxPaths {
                worktree: &worktree,
                temp: &temp,
                home: Some(&home),
                cargo_home: cargo_home.as_deref(),
                path_env: &path_env,
                toolchains: &[],
                shared_temp: &[],
            },
        )
        .unwrap();
        let cargo = env!("CARGO");
        let output = run_in(
            &sandbox,
            &worktree,
            &path_env,
            120,
            &format!(
                "{0} check --offline && {0} test --offline",
                shell_quote(cargo)
            ),
        );
        assert!(output.success, "{output:?}");
        assert!(worktree.join("target").is_dir());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_write_their_own_cargo_locks_but_not_the_real_ones() {
        let fixture = fixture();
        let real = fixture.home.join(".cargo");
        let own = run(
            &fixture,
            "echo x > \"$CARGO_HOME/.package-cache\" && cat \"$CARGO_HOME/config.toml\"",
        );
        assert!(own.success, "{own:?}");
        assert_eq!(own.stdout, "[build]");
        for name in [".package-cache", ".global-cache"] {
            let path = real.join(name);
            for command in [
                format!("/bin/ln -sf /etc/passwd '{}'", path.display()),
                format!("echo x > '{}'", path.display()),
                format!("/bin/rm '{}'", path.display()),
            ] {
                let output = run(&fixture, &command);
                assert!(!output.success, "{command}: {output:?}");
            }
            let left = std::fs::symlink_metadata(&path).unwrap();
            assert!(left.is_file() && left.len() == 0, "{name} changed");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_write_inside_the_worktree_and_temp_but_nowhere_else() {
        let fixture = fixture();
        let inside = run(
            &fixture,
            "echo built > target.txt && mkdir -p out && echo x > out/y && echo t > \"$TMPDIR/t\"",
        );
        assert!(inside.success, "{inside:?}");
        assert_eq!(
            std::fs::read_to_string(fixture.worktree.join("target.txt")).unwrap(),
            "built\n"
        );
        assert!(fixture.temp.join("t").exists());

        for outside in [
            fixture.home.join("escaped"),
            fixture.shared.join("escaped"),
            fixture.worktree.join(".git"),
            fixture.home.join("clone").join(".git").join("config"),
        ] {
            let output = run(&fixture, &format!("echo x >> '{}'", outside.display()));
            assert!(!output.success, "wrote {}", outside.display());
        }
        assert_eq!(
            std::fs::read_to_string(fixture.home.join("clone").join(".git").join("config"))
                .unwrap(),
            "[core]"
        );
        // A symlink in the worktree doesn't lead out of it.
        std::os::unix::fs::symlink(&fixture.home, fixture.worktree.join("home-link")).unwrap();
        let through_link = run(&fixture, "echo x > home-link/escaped");
        assert!(!through_link.success, "{through_link:?}");
        assert!(!fixture.home.join("escaped").exists());
    }

    /// What the file-tool checks rely on: nothing a command does, now or
    /// left running later, puts a link where a checked path was.
    #[cfg(target_os = "macos")]
    #[test]
    fn commands_cannot_make_or_move_links() {
        let fixture = fixture();
        let home = fixture.home.display().to_string();
        std::os::unix::fs::symlink(&fixture.home, fixture.worktree.join("existing-link")).unwrap();
        std::fs::write(fixture.worktree.join("file"), "x").unwrap();
        for command in [
            format!("/bin/ln -s '{home}' out"),
            "/bin/ln -s code.rs relative".to_owned(),
            "/bin/ln file hard".to_owned(),
            "/bin/mv existing-link moved".to_owned(),
            "/bin/cp -R existing-link copied".to_owned(),
            "/usr/bin/tar -cf - existing-link | (mkdir t && cd t && /usr/bin/tar -xf -)".to_owned(),
            format!("/bin/ln -s '{home}' \"$TMPDIR/out\""),
        ] {
            let output = run(&fixture, &command);
            assert!(!output.success, "{command}: {output:?}");
        }
        for made in [
            "out",
            "relative",
            "hard",
            "moved",
            "copied",
            "t/existing-link",
        ] {
            assert!(
                std::fs::symlink_metadata(fixture.worktree.join(made)).is_err(),
                "{made} was made"
            );
        }
        // Ordinary work goes on: files, folders, and renaming them.
        let work = run(
            &fixture,
            "mkdir -p a/b && echo y > a/b/f && mv a c && mv file renamed",
        );
        assert!(work.success, "{work:?}");
        assert_eq!(
            std::fs::read_to_string(fixture.worktree.join("c/b/f")).unwrap(),
            "y\n"
        );
    }

    /// Every link under `dir`, not following any.
    #[cfg(target_os = "macos")]
    fn links_under(dir: &Path) -> Vec<PathBuf> {
        let mut links = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
            if kind.is_symlink() {
                links.push(path);
            } else if kind.is_dir() {
                links.extend(links_under(&path));
            }
        }
        links
    }

    /// The session's Cargo home is full of links MergeTray made into the real
    /// one. Moved or cloned into the worktree, a file tool's path checked
    /// while the folder there was still real would lead through one.
    #[cfg(target_os = "macos")]
    #[test]
    fn commands_cannot_bring_the_cargo_home_links_into_the_worktree() {
        let fixture = fixture();
        for command in [
            "mkdir -p d/bin && rm -rf d && /bin/mv \"$CARGO_HOME\" d",
            "/bin/mv \"$CARGO_HOME/bin\" moved-bin",
            "/bin/rm \"$CARGO_HOME/config.toml\"",
            "/bin/cp -c -R \"$CARGO_HOME\" cloned",
            "/bin/cp -c -R \"$CARGO_HOME/bin\" cloned-bin",
            "/bin/cp -R \"$CARGO_HOME\" copied",
        ] {
            let output = run(&fixture, command);
            assert!(!output.success, "{command}: {output:?}");
        }
        // `cp -c -R` clones only files, making folders and links itself, so
        // it never reaches a folder `clonefile`; call it directly. Python
        // prints the result and errno, so a Python that didn't run can't pass.
        let python = Path::new("/usr/bin/python3");
        let has_python = Invocation::new(python, "/usr/bin:/bin")
            .args(["-c", "import ctypes"])
            .output()
            .is_ok_and(|output| output.success);
        if has_python {
            let clone = run(
                &fixture,
                r#"/usr/bin/python3 -c 'import ctypes,os;c=ctypes.CDLL(None,use_errno=True);r=c.clonefile(os.environb[b"CARGO_HOME"],b"cloned-dir",0);print(r,ctypes.get_errno())'"#,
            );
            assert!(clone.stdout.starts_with("-1 "), "{clone:?}");
            assert!(
                std::fs::symlink_metadata(fixture.worktree.join("cloned-dir")).is_err(),
                "{clone:?}"
            );
        }
        assert_eq!(links_under(&fixture.worktree), Vec::<PathBuf>::new());
        let cargo = fixture
            .home
            .join("data")
            .join("sandbox")
            .join("session.cargo");
        assert!(
            std::fs::symlink_metadata(cargo.join("bin"))
                .unwrap()
                .is_symlink()
        );
        assert!(cargo.join("config.toml").exists());
        // Cloning a file, as `fs::copy` and so Cargo do, still works.
        let clone = run(&fixture, "/bin/cp -c code.rs cloned.rs");
        assert!(clone.success, "{clone:?}");
        assert_eq!(
            std::fs::read_to_string(fixture.worktree.join("cloned.rs")).unwrap(),
            "fn main() {}"
        );
    }

    /// The race from review: a process the command left behind, its cleanup
    /// skipped by a `SIGKILL`, tries to swap a folder for a link afterwards.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_leftover_process_cannot_swap_a_folder_for_a_link() {
        let fixture = fixture();
        std::fs::create_dir(fixture.worktree.join("out")).unwrap();
        let sandbox = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        let (program, args) = sandbox.prefix().split_first().unwrap();
        let mut command = std::process::Command::new(program);
        let _configured = command
            .args(args)
            .arg("30")
            .arg(format!(
                "/usr/bin/perl -MPOSIX -e 'exit if fork; POSIX::setsid(); sleep 1; \
                 system(q{{rm -rf out; ln -s {} out; touch swapped}})' </dev/null >/dev/null 2>&1 &\n\
                 /bin/sleep 30",
                fixture.home.display()
            ))
            .current_dir(&fixture.worktree)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let mut prefix = crate::tools::process::spawn_group(&mut command).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        // As MergeTray stops a session's process: `SIGKILL`, no cleanup.
        crate::tools::process::kill_group(&prefix);
        let _reaped = prefix.wait();
        let swapped = fixture.worktree.join("swapped");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !swapped.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(swapped.exists(), "the leftover process never ran");
        let out = std::fs::symlink_metadata(fixture.worktree.join("out"));
        assert!(
            out.as_ref()
                .map_or(true, |out| !out.file_type().is_symlink()),
            "the leftover process made a link: {out:?}"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_read_the_worktree_git_and_toolchains_but_not_home_secrets() {
        let fixture = fixture();
        let readable = run(
            &fixture,
            &format!(
                "cat code.rs '{}' '{}' '{}'",
                fixture.home.join("clone/.git/config").display(),
                fixture.home.join(".cargo/config.toml").display(),
                fixture.home.join("tools/bin/tool").display(),
            ),
        );
        assert!(readable.success, "{readable:?}");
        assert_eq!(readable.stdout, "fn main() {}[core][build]tool");
        for secret in [
            fixture.home.join(".ssh/id_ed25519"),
            fixture.home.join(".cargo/credentials.toml"),
            fixture.shared.join("other-app"),
        ] {
            let output = run(&fixture, &format!("cat '{}'", secret.display()));
            assert!(!output.success, "read {}", secret.display());
            assert!(output.stdout.is_empty());
        }
    }

    /// Reads are allowed place by place, so somewhere nobody thought of is
    /// unreadable.
    #[cfg(target_os = "macos")]
    #[test]
    fn commands_read_only_the_system_the_project_and_toolchains() {
        let fixture = fixture();
        std::fs::write(fixture.home.join(".cache").join("app"), "private").unwrap();
        let corepack = fixture.home.join(".cache").join("node").join("corepack");
        std::fs::write(corepack.join("lastKnownGood.json"), "{}").unwrap();
        for private in [
            fixture.drive.join("photo"),
            fixture.home.join(".cache").join("app"),
        ] {
            let output = run(&fixture, &format!("cat '{}'", private.display()));
            assert!(!output.success, "read {}", private.display());
            assert!(output.stdout.is_empty(), "{output:?}");
        }
        for folder in ["/Users", "/Volumes", "/private/var/log", "/private/var/tmp"] {
            let output = run(&fixture, &format!("/bin/ls {folder}"));
            assert!(!output.success, "listed {folder}");
        }
        for (readable, text) in [
            (fixture.drive.join("bin").join("tool"), "drive tool"),
            (corepack.join("lastKnownGood.json"), "{}"),
        ] {
            let output = run(&fixture, &format!("cat '{}'", readable.display()));
            assert_eq!(output.stdout, text, "{output:?}");
        }
        let system = run(
            &fixture,
            "/bin/ls / /usr/lib >/dev/null && /bin/cat /etc/hosts >/dev/null && \
             /usr/bin/head -c 4 /dev/urandom >/dev/null && /usr/bin/perl -MPOSIX -e 'print 1'",
        );
        assert_eq!(system.stdout, "1", "{system:?}");
    }

    /// A `PATH` that names the home folder, or one holding it, opens neither.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_broad_path_folder_does_not_open_the_home_folder() {
        let fixture = fixture();
        let path_env = format!(
            "/:{}:{}:.",
            fixture.home.display(),
            fixture.home.parent().unwrap().display()
        );
        let sandbox = Sandbox::new(
            Path::new("/usr/bin/sandbox-exec"),
            &SandboxPaths {
                worktree: &fixture.worktree,
                temp: &fixture.temp,
                home: Some(&fixture.home),
                cargo_home: None,
                path_env: &path_env,
                toolchains: &[],
                shared_temp: &[],
            },
        )
        .unwrap();
        for private in [
            fixture.home.join(".ssh").join("id_ed25519"),
            fixture.drive.join("photo"),
        ] {
            let command = format!("cat '{}'", private.display());
            let output = run_in(&sandbox, &fixture.worktree, "/usr/bin:/bin", 20, &command);
            assert!(!output.success, "read {}", private.display());
        }
    }

    /// Dotfile setups link credentials to a file under another name.
    #[cfg(target_os = "macos")]
    #[test]
    fn commands_cannot_read_saved_logins_by_any_name() {
        let fixture = fixture();
        let cargo = fixture.home.join(".cargo");
        let login = cargo.join("credentials.toml");
        std::fs::rename(&login, cargo.join("my-login")).unwrap();
        std::os::unix::fs::symlink("my-login", &login).unwrap();
        let git = fixture.home.join(".config").join("git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("ignore"), "target").unwrap();
        std::fs::write(git.join("my-git-login"), "token").unwrap();
        std::os::unix::fs::symlink("my-git-login", git.join("credentials")).unwrap();
        for secret in [
            login.display().to_string(),
            cargo.join("my-login").display().to_string(),
            "$CARGO_HOME/my-login".to_owned(),
            git.join("credentials").display().to_string(),
            git.join("my-git-login").display().to_string(),
        ] {
            let output = run(&fixture, &format!("cat \"{secret}\""));
            assert!(!output.success, "read {secret}");
            assert!(output.stdout.is_empty(), "{secret}: {output:?}");
        }
        let settings = run(&fixture, &format!("cat '{}'", git.join("ignore").display()));
        assert_eq!(settings.stdout, "target", "{settings:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_get_no_secrets_from_the_environment() {
        let fixture = fixture();
        let secrets = [
            ("GITHUB_TOKEN", "hidden"),
            ("ANTHROPIC_API_KEY", "hidden"),
            ("AWS_SECRET_ACCESS_KEY", "hidden"),
            ("aws_session_token", "hidden"),
            ("PGPASSWORD", "hidden"),
            ("GOOGLE_APPLICATION_CREDENTIALS", "hidden"),
            ("DATABASE_URL", "postgres://me:hidden@db.example/app"),
            ("SIGNING_KEY", "several\nlines of hidden"),
        ];
        let ordinary = [
            ("TOKENIZERS_PARALLELISM", "false"),
            ("GIT_AUTHOR_NAME", "Ada"),
            ("DOCS_URL", "https://example.com/docs"),
        ];
        let sandbox = sandbox(&fixture, Path::new("/usr/bin/sandbox-exec"));
        let (program, args) = sandbox.prefix().split_first().unwrap();
        let mut invocation = Invocation::new(Path::new(program), "/usr/bin:/bin")
            .args(args)
            .args(["20", "/usr/bin/env"])
            .cwd(&fixture.worktree);
        for (name, value) in secrets.into_iter().chain(ordinary) {
            invocation = invocation.env(name, value);
        }
        let output = invocation.output().unwrap();
        assert!(output.success, "{output:?}");
        assert!(!output.stdout.contains("hidden"), "{output:?}");
        for (name, _) in secrets {
            assert!(!output.stdout.contains(name), "{name}: {output:?}");
        }
        for (name, value) in ordinary {
            assert!(
                output.stdout.contains(&format!("{name}={value}\n")),
                "{name}: {output:?}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn commands_have_no_network_or_other_apps() {
        let fixture = fixture();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let connect = format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}");
        let unconfined = Invocation::new(Path::new("/bin/sh"), "/usr/bin:/bin")
            .args(["-c", &connect])
            .output()
            .unwrap();
        assert!(unconfined.success, "{unconfined:?}");
        let network = run(&fixture, &connect);
        assert!(!network.success, "{network:?}");
        let open = run(&fixture, "/usr/bin/open -a Finder");
        assert!(!open.success, "{open:?}");
    }
}
