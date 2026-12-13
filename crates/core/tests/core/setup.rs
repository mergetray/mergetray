//! Setup terminals: a shell outside any stream, with an agent's install command typed in.

use std::sync::atomic::Ordering;

use mergetray_core::ids::TerminalId;
use mergetray_core::sessions::SessionProvider;

use super::environments::Viewer;
use super::*;

impl Harness {
    fn open_setup_terminal(&self, agent: SessionProvider) -> (TerminalId, String) {
        match self
            .dispatch(Action::OpenSetupTerminal {
                agent,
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
    let (terminal, command) = h.open_setup_terminal(SessionProvider::Codex);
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
fn an_agent_installed_after_startup_is_found_without_a_restart() {
    use std::os::unix::fs::PermissionsExt;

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

    std::fs::write(&codex, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    let found = core.agent_tools();
    assert_eq!(found.codex, Some(codex.display().to_string()));
    // The agent found at startup is still reported.
    assert!(found.claude.is_some());
    core.shutdown();
}
