//! Setup terminals and live onboarding checks for coding agents, Git, and GitHub CLI.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::Ordering;

use mergetray_core::ids::TerminalId;
use mergetray_core::sessions::SessionProvider;
use mergetray_core::setup::{SetupTarget, ToolAuthStatus};
use mergetray_core::tools::github::{GhCli, GitHub};

use super::environments::Viewer;
use super::*;

fn write_executable(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Harness {
    fn open_setup_terminal(&self, target: SetupTarget) -> (TerminalId, String) {
        match self
            .dispatch(Action::OpenSetupTerminal {
                target,
                rows: 24,
                cols: 100,
            })
            .unwrap()
        {
            ActionOutcome::SetupTerminalOpened {
                terminal_id,
                command,
                ..
            } => (terminal_id, command),
            other => panic!("unexpected outcome {other:?}"),
        }
    }
}

#[test]
fn a_setup_terminal_types_the_install_command_and_waits_for_return() {
    let h = harness();
    let (terminal, command) = h.open_setup_terminal(SetupTarget::InstallAgent {
        agent: SessionProvider::Codex,
    });
    assert_eq!(command, "echo \"codex-$((40 + 2))\"");
    let log = &h.core.action_log(1).unwrap()[0];
    assert_eq!(log.kind, "open_setup_terminal");
    assert_eq!(log.status, ActionStatus::Succeeded);
    assert_eq!(log.stream_id, None);

    let viewer = Arc::new(Viewer::default());
    let _token = h
        .core
        .attach_terminal(terminal, &viewer.sink())
        .unwrap()
        .unwrap();
    wait_until("the typed command", || {
        viewer.text().contains("codex-$((40 + 2))")
    });
    // Typed, not run: nothing happens until the person presses Return.
    std::thread::sleep(Duration::from_millis(300));
    assert!(!viewer.text().contains("codex-42"), "{}", viewer.text());
    h.core.write_terminal(terminal, b"\r").unwrap();
    wait_until("the command's output", || {
        viewer.text().contains("codex-42")
    });

    let _closed = h
        .dispatch(Action::CloseSetupTerminal {
            terminal_id: terminal,
        })
        .unwrap();
    wait_until("the shell to end", || viewer.exited.load(Ordering::SeqCst));
    assert_eq!(
        h.core.action_log(1).unwrap()[0].kind,
        "close_setup_terminal"
    );

    // Closing it again is an error the log records.
    assert!(
        h.dispatch(Action::CloseSetupTerminal {
            terminal_id: terminal,
        })
        .is_err()
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
}

#[test]
fn sign_in_setup_terminal_runs_newly_installed_cli_with_reloaded_path() {
    let installed_bin = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let mut startup = deps(github, clock, worktrees.path());
    // Codex was not on the startup PATH when MergeTray launched.
    startup.tools.codex = None;
    startup.tools.path_env = "/usr/bin:/bin".to_owned();
    // Simulate a newly installed CLI appearing in a directory only visible after PATH reloads.
    let fake_codex = installed_bin.path().join("codex");
    write_executable(
        &fake_codex,
        "#!/bin/sh\nif [ \"$1\" = \"login\" ]; then echo \"codex-signed-in-ok\"; fi\n",
    );
    // Point the shell wrapper at a fake login shell that reports the updated PATH for
    // `-ilc` and starts an isolated interactive `/bin/sh` (without reading the host's
    // ~/.profile) using the PATH passed by `open_setup_terminal`.
    let fake_shell = worktrees.path().join("fake-shell");
    write_executable(
        &fake_shell,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"-ilc\" ]; then\n  PATH=\"{}:/usr/bin:/bin\" exec /bin/sh -c \"$2\"\nfi\nexec /bin/sh -i\n",
            installed_bin.path().display()
        ),
    );
    startup.shell = fake_shell;
    startup.setup_commands.sign_in_codex = "codex login".to_owned();

    let core = Core::open_in_memory(startup).unwrap();
    let ActionOutcome::SetupTerminalOpened {
        terminal_id,
        target,
        command,
    } = core
        .dispatch(
            Actor::Human,
            Action::OpenSetupTerminal {
                target: SetupTarget::SignInAgent {
                    agent: SessionProvider::Codex,
                },
                rows: 24,
                cols: 100,
            },
        )
        .unwrap()
    else {
        panic!("expected SetupTerminalOpened");
    };
    assert_eq!(
        target,
        SetupTarget::SignInAgent {
            agent: SessionProvider::Codex
        }
    );
    assert_eq!(command, "codex login");

    let viewer = Arc::new(Viewer::default());
    let _token = core
        .attach_terminal(terminal_id, &viewer.sink())
        .unwrap()
        .unwrap();
    wait_until("sign-in command typed", || {
        viewer.text().contains("codex login")
    });
    core.write_terminal(terminal_id, b"\r").unwrap();
    wait_until("newly installed codex runs on reloaded PATH", || {
        viewer.text().contains("codex-signed-in-ok")
    });

    let _closed = core
        .dispatch(Actor::Human, Action::CloseSetupTerminal { terminal_id })
        .unwrap();
    core.shutdown();
}

#[test]
fn setup_terminal_supports_git_and_github_cli_targets() {
    let h = harness();
    for (target, expected) in [
        (SetupTarget::InstallGit, "echo install-git"),
        (SetupTarget::InstallGithubCli, "echo install-gh"),
        (SetupTarget::SignInGithubCli, "echo login-gh"),
    ] {
        let (terminal_id, command) = h.open_setup_terminal(target);
        assert_eq!(command, expected);
        let _closed = h
            .dispatch(Action::CloseSetupTerminal { terminal_id })
            .unwrap();
    }
}

#[test]
fn an_agent_installed_after_startup_is_found_without_a_restart() {
    let bin = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let mut startup = deps(github, clock, worktrees.path());
    startup.tools.codex = None;
    startup.tools.path_env = format!("{}:/usr/bin:/bin", bin.path().display());
    let core = Core::open_in_memory(startup).unwrap();
    let codex = bin.path().join("codex");
    assert_ne!(
        core.agent_tools().codex.as_deref(),
        Some(codex.to_str().unwrap())
    );

    write_executable(&codex, "#!/bin/sh\n");
    let found = core.agent_tools();
    assert_eq!(found.codex, Some(codex.display().to_string()));
    // The agent found at startup is still reported.
    assert!(found.claude.is_some());
    core.shutdown();
}

#[test]
fn setup_status_reports_agent_auth_git_and_github_cli_states() {
    let bin = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let path_env = format!("{}:/usr/bin:/bin", bin.path().display());

    let codex = bin.path().join("codex");
    write_executable(
        &codex,
        "#!/bin/sh\nif [ \"$1\" = \"login\" ] && [ \"$2\" = \"status\" ]; then\n  echo 'Logged in using ChatGPT'\n  exit 0\nfi\nexit 1\n",
    );

    let claude = bin.path().join("claude");
    write_executable(
        &claude,
        "#!/bin/sh\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then\n  echo '{\"loggedIn\":false,\"authMethod\":\"none\"}'\n  exit 1\nfi\nexit 1\n",
    );

    let pi = bin.path().join("pi");
    write_executable(
        &pi,
        "#!/bin/sh\ncat >/dev/null\necho '{\"id\":\"m\",\"type\":\"response\",\"command\":\"get_available_models\",\"success\":true,\"data\":{\"models\":[]}}'\n",
    );

    let agy = bin.path().join("agy");
    write_executable(
        &agy,
        "#!/bin/sh\nif [ \"$1\" = \"login\" ] && [ \"$2\" = \"--status\" ]; then\n  echo \"Error: not signed in; run 'agy login' to sign in\" >&2\n  exit 1\nfi\nexit 1\n",
    );

    let gh_state = worktrees.path().join("gh-signed-in");
    let gh = bin.path().join("gh");
    write_executable(
        &gh,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then\n  if [ -f \"{}\" ]; then\n    echo 'github.com'\n    exit 0\n  fi\n  echo 'You are not logged into any GitHub hosts. To log in, run: gh auth login' >&2\n  exit 1\nfi\nexit 1\n",
            gh_state.display()
        ),
    );

    let brew = bin.path().join("brew");
    write_executable(&brew, "#!/bin/sh\nexit 0\n");

    let mut startup = deps(Arc::new(FakeGitHub::default()), clock, worktrees.path());
    startup.tools.path_env = path_env.clone();
    startup.tools.codex = Some(codex.clone());
    startup.tools.claude = Some(claude.clone());
    startup.tools.pi = Some(pi.clone());
    startup.tools.agy = Some(agy.clone());
    startup.tools.gh = Some(gh.clone());
    startup.github = Arc::new(GhCli::new(Some(gh.clone()), path_env));

    let core = Core::open_in_memory(startup).unwrap();
    let status = core.setup_status();

    assert_eq!(status.codex.path.as_deref(), Some(codex.to_str().unwrap()));
    assert_eq!(status.codex.auth, Some(ToolAuthStatus::SignedIn));

    assert_eq!(
        status.claude.path.as_deref(),
        Some(claude.to_str().unwrap())
    );
    assert_eq!(status.claude.auth, Some(ToolAuthStatus::SignedOut));

    assert_eq!(status.pi.path.as_deref(), Some(pi.to_str().unwrap()));
    assert_eq!(status.pi.auth, Some(ToolAuthStatus::SignedOut));

    assert_eq!(status.agy.path.as_deref(), Some(agy.to_str().unwrap()));
    assert_eq!(status.agy.auth, Some(ToolAuthStatus::SignedOut));

    assert!(status.git.is_some());
    assert_eq!(status.gh.path.as_deref(), Some(gh.to_str().unwrap()));
    assert_eq!(status.gh.auth, Some(ToolAuthStatus::SignedOut));
    assert!(status.can_install_gh);

    // Once gh signs in, setup_status observes SignedIn without restart.
    std::fs::write(&gh_state, "ok").unwrap();
    let refreshed = core.setup_status();
    assert_eq!(refreshed.gh.auth, Some(ToolAuthStatus::SignedIn));

    core.shutdown();
}

#[test]
fn gh_cli_discovers_binary_installed_after_startup_without_restart() {
    let bin = tempfile::tempdir().unwrap();
    // Keep PATH scoped to the temp dir and use a failing shell so neither PATH
    // nor login_shell_path can leak a host-installed `gh` (e.g. `/usr/bin/gh` on Linux CI).
    let path_env = bin.path().display().to_string();
    let gh = GhCli::discovering(None, path_env, PathBuf::from("/usr/bin/false"));

    let initial = gh.cli_status();
    assert_eq!(initial.path, None);
    assert_eq!(initial.auth, None);
    assert!(gh.viewer_login().is_err());

    let fake_gh = bin.path().join("gh");
    write_executable(
        &fake_gh,
        "#!/bin/sh\nif [ \"$1\" = \"auth\" ] && [ \"$2\" = \"status\" ]; then\n  echo 'github.com'\n  exit 0\nfi\nif [ \"$1\" = \"api\" ] && [ \"$2\" = \"graphql\" ]; then\n  echo '{\"data\":{\"viewer\":{\"login\":\"octocat\"},\"rateLimit\":{\"remaining\":4999,\"limit\":5000}}}'\n  exit 0\nfi\nexit 1\n",
    );

    let after = gh.cli_status();
    assert_eq!(after.path.as_deref(), Some(fake_gh.to_str().unwrap()));
    assert_eq!(after.auth, Some(ToolAuthStatus::SignedIn));
    assert_eq!(gh.viewer_login().unwrap(), "octocat");
}

fn host_git_binary() -> PathBuf {
    let path_env = std::env::var("PATH").unwrap();
    std::env::split_paths(&path_env)
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap()
}

#[test]
fn git_installed_after_startup_on_existing_path_allows_inspect_and_register() {
    let bin = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let repo = make_repo(None, false);
    let repo_path = path_of(&repo);
    let real_git = host_git_binary();

    let failing_shell = worktrees.path().join("failing-shell");
    write_executable(&failing_shell, "#!/bin/sh\nexit 1\n");

    let mut startup = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000))),
        worktrees.path(),
    );
    startup.tools = ToolPaths::from_path_env(
        &bin.path().display().to_string(),
        PathSource::Fallback,
        None,
    );
    startup.tools.isolate_git_config();
    startup.shell = failing_shell;

    let core = Core::open_in_memory(startup).unwrap();
    assert_eq!(core.setup_status().git, None);
    assert!(matches!(
        core.inspect_repository(&repo_path),
        Err(CoreError::Tool(ToolError::Missing { tool: "git" }))
    ));
    assert!(
        core.dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: repo_path.clone(),
            },
        )
        .is_err()
    );
    assert_eq!(core.action_log(1).unwrap()[0].status, ActionStatus::Failed);

    // Simulate installing Git into an already-known PATH directory.
    let installed_git = bin.path().join("git");
    write_executable(
        &installed_git,
        &format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_git.display()),
    );

    // Inspect and register succeed immediately without restart or calling setup_status first.
    let inspection = core.inspect_repository(&repo_path).unwrap();
    assert_eq!(inspection.default_branch, "main");
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(Actor::Human, Action::RegisterRepository { path: repo_path })
        .unwrap()
    else {
        panic!("expected RepositoryRegistered");
    };
    assert_eq!(repository.default_branch, "main");
    assert_eq!(
        core.diagnostics().tools.git_path(),
        Some(installed_git.as_path())
    );
    core.shutdown();
}

#[test]
fn git_installed_after_startup_on_reloaded_login_shell_path_is_discovered_and_cached() {
    let startup_bin = tempfile::tempdir().unwrap();
    let installed_bin = tempfile::tempdir().unwrap();
    let worktrees = tempfile::tempdir().unwrap();
    let repo = make_repo(None, false);
    let repo_path = path_of(&repo);
    let real_git = host_git_binary();
    let shell_log = worktrees.path().join("shell.log");
    let git_path_log = worktrees.path().join("git-path.log");

    let fake_shell = worktrees.path().join("fake-shell");
    write_executable(
        &fake_shell,
        &format!(
            "#!/bin/sh\necho invoked >> '{}'\nPATH='{}' exec /bin/sh -c \"$2\"\n",
            shell_log.display(),
            installed_bin.path().display(),
        ),
    );

    let mut startup = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000))),
        worktrees.path(),
    );
    startup.tools = ToolPaths::from_path_env(
        &startup_bin.path().display().to_string(),
        PathSource::Fallback,
        None,
    );
    startup.tools.isolate_git_config();
    startup.shell = fake_shell;

    let core = Core::open_in_memory(startup).unwrap();
    assert!(matches!(
        core.inspect_repository(&repo_path),
        Err(CoreError::Tool(ToolError::Missing { tool: "git" }))
    ));

    // Reset log so we count only invocations after Git is installed.
    let _removed = std::fs::remove_file(&shell_log);

    // Simulate installing Git into a directory only exposed by the reloaded login shell PATH.
    let installed_git = installed_bin.path().join("git");
    write_executable(
        &installed_git,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$PATH\" > '{}'\nexec '{}' \"$@\"\n",
            git_path_log.display(),
            real_git.display(),
        ),
    );

    let inspection = core.inspect_repository(&repo_path).unwrap();
    assert_eq!(inspection.default_branch, "main");
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(Actor::Human, Action::RegisterRepository { path: repo_path })
        .unwrap()
    else {
        panic!("expected RepositoryRegistered");
    };
    assert_eq!(repository.default_branch, "main");

    // The login shell was queried once to discover Git and cached for subsequent calls.
    let invocations = std::fs::read_to_string(&shell_log).unwrap();
    assert_eq!(invocations.lines().count(), 1, "shell log: {invocations}");
    // Git runs with the refreshed PATH that includes the newly installed directory.
    let observed_path = std::fs::read_to_string(&git_path_log).unwrap();
    assert!(
        observed_path.contains(&installed_bin.path().display().to_string()),
        "git PATH did not include installed dir: {observed_path}"
    );
    core.shutdown();
}
