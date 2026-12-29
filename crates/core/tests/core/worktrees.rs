//! Worktree cleanup: retiring on done, and finding worktrees nothing uses.

use mergetray_core::domain::{Environment, EnvironmentState};
use mergetray_core::worktrees::{WorktreeEntry, WorktreeKind};

use super::*;

impl Harness {
    fn worktree_for(&self, stream: StreamId) -> Environment {
        match self
            .dispatch(Action::EnsureEnvironment { stream_id: stream })
            .unwrap()
        {
            ActionOutcome::EnvironmentReady { environment, .. } => *environment,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn mark_done(&self, stream: StreamId) {
        let _done = self
            .dispatch(Action::SetAttention {
                stream_id: stream,
                change: AttentionChange::Done,
            })
            .unwrap();
    }

    fn entry(&self, path: &Path) -> Option<WorktreeEntry> {
        let wanted = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.core
            .worktrees()
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| Path::new(&entry.path) == wanted)
    }
}

/// A worktree of the repository's clone that no stream knows about.
fn stray_worktree(fixture: &CloneFixture, dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    git(
        &fixture.clone,
        &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()],
    );
    path
}

fn state_of(h: &Harness, stream: StreamId) -> EnvironmentState {
    h.detail(stream).environment.unwrap().environment.state
}

#[test]
fn marking_done_retires_a_worktree_that_loses_nothing() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Finished work", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    let _sha = commit(
        Path::new(&environment.path),
        "the work, committed but not pushed",
    );

    h.mark_done(stream);
    assert_eq!(state_of(&h, stream), EnvironmentState::Retired);
    assert!(!Path::new(&environment.path).exists());
    // Its files are deleted in the background, from the trash.
    let trash = h.worktrees.path().join(".trash");
    wait_until("the trash to empty", || {
        std::fs::read_dir(&trash).map_or(true, |mut entries| entries.next().is_none())
    });
    assert!(
        h.core
            .worktrees()
            .unwrap()
            .entries
            .iter()
            .all(|entry| !entry.path.contains(".trash")),
        "the trash isn't listed"
    );
    // The branch, with its unpushed commit, stays.
    let branches = git_output(&fixture.clone, &["branch", "--list", &environment.branch]);
    assert!(branches.contains(&environment.branch), "{branches}");
    // Two actions in the log: marking done, then retiring.
    let kinds: Vec<String> = h
        .core
        .action_log(2)
        .unwrap()
        .into_iter()
        .map(|record| record.kind)
        .collect();
    assert_eq!(kinds, ["retire_environment", "set_attention"]);
}

#[test]
fn orphaned_worktrees_are_found_and_removed_only_when_clean() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("In use", Some(fixture.repository), None);
    let used = h.worktree_for(stream);
    let group = h.worktrees.path().join("acme-widgets");
    let orphan = stray_worktree(&fixture, &group, "orphan");

    assert_eq!(
        h.entry(Path::new(&used.path)).unwrap().kind,
        WorktreeKind::InUse
    );
    let entry = h.entry(&orphan).unwrap();
    assert_eq!(entry.kind, WorktreeKind::Orphaned);
    assert_eq!(entry.branch.as_deref(), Some("orphan"));
    assert_eq!(entry.blocker, None);

    // Uncommitted work blocks removal.
    std::fs::write(orphan.join("draft.txt"), "keep me").unwrap();
    let blocked = ApiError::from(
        h.dispatch(Action::RemoveWorktree {
            repository_id: fixture.repository,
            path: orphan.display().to_string(),
            force: false,
        })
        .unwrap_err(),
    );
    assert_eq!(blocked.kind, ApiErrorKind::Conflict);
    assert!(orphan.join("draft.txt").exists());

    std::fs::remove_file(orphan.join("draft.txt")).unwrap();
    let removed = h
        .dispatch(Action::RemoveWorktree {
            repository_id: fixture.repository,
            path: orphan.display().to_string(),
            force: false,
        })
        .unwrap();
    assert!(matches!(removed, ActionOutcome::WorktreeRemoved { .. }));
    assert!(!orphan.exists());
    assert!(h.entry(&orphan).is_none());
    // The branch stays.
    assert!(git_output(&fixture.clone, &["branch", "--list", "orphan"]).contains("orphan"));

    // A stream's worktree can't be removed this way.
    let refused = ApiError::from(
        h.dispatch(Action::RemoveWorktree {
            repository_id: fixture.repository,
            path: used.path.clone(),
            force: false,
        })
        .unwrap_err(),
    );
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
}

#[test]
fn worktrees_outside_mergetrays_folder_are_listed_but_never_removed() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = stray_worktree(&fixture, &elsewhere.path().join("folder\n\"é\t"), "mine");
    let path_env = std::env::var("PATH").unwrap();
    let paths = mergetray_core::tools::git::Git::new(Path::new("git"), &path_env)
        .with_isolated_config()
        .worktree_paths(&fixture.clone)
        .unwrap();
    assert!(
        paths.contains(&outside.canonicalize().unwrap()),
        "{paths:?}"
    );

    assert_eq!(h.entry(&outside).unwrap().kind, WorktreeKind::Outside);
    let refused = ApiError::from(
        h.dispatch(Action::RemoveWorktree {
            repository_id: fixture.repository,
            path: outside.display().to_string(),
            force: false,
        })
        .unwrap_err(),
    );
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
    assert!(outside.exists());
}

#[test]
fn cleanup_preserves_files_hidden_by_git_index_flags() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Hidden edits", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    let orphan = stray_worktree(&fixture, &h.worktrees.path().join("acme-widgets"), "hidden");

    for (path, flag, action) in [
        (
            Path::new(&environment.path),
            "--assume-unchanged",
            Action::RetireEnvironment {
                stream_id: stream,
                force: false,
            },
        ),
        (
            orphan.as_path(),
            "--skip-worktree",
            Action::RemoveWorktree {
                repository_id: fixture.repository,
                path: orphan.display().to_string(),
                force: false,
            },
        ),
    ] {
        std::fs::write(path.join("hidden.txt"), "committed").unwrap();
        git(path, &["add", "hidden.txt"]);
        let _sha = commit(path, "tracked file");
        git(path, &["update-index", flag, "hidden.txt"]);
        std::fs::write(path.join("hidden.txt"), "keep these edits").unwrap();
        assert!(git_output(path, &["status", "--porcelain"]).is_empty());

        let error = h.dispatch(action).unwrap_err();
        assert!(error.to_string().contains("index flags"), "{error}");
        assert!(
            h.entry(path)
                .unwrap()
                .blocker
                .unwrap()
                .contains("index flags")
        );
        assert_eq!(
            std::fs::read_to_string(path.join("hidden.txt")).unwrap(),
            "keep these edits"
        );
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
    }
}

#[test]
fn cleanup_preserves_detached_worktree_history_until_a_branch_is_created() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Detached work", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    let orphan = stray_worktree(
        &fixture,
        &h.worktrees.path().join("acme-widgets"),
        "detached",
    );

    for (path, action) in [
        (
            Path::new(&environment.path),
            Action::RetireEnvironment {
                stream_id: stream,
                force: false,
            },
        ),
        (
            orphan.as_path(),
            Action::RemoveWorktree {
                repository_id: fixture.repository,
                path: orphan.display().to_string(),
                force: false,
            },
        ),
    ] {
        git(path, &["checkout", "-q", "--detach"]);
        let sha = commit(path, &format!("only reachable from {}", path.display()));
        assert!(
            git_output(
                path,
                &[
                    "for-each-ref",
                    "--contains",
                    &sha,
                    "--format=%(refname)",
                    "refs/heads"
                ]
            )
            .is_empty()
        );

        let blocker = h.entry(path).unwrap().blocker.unwrap();
        assert!(blocker.contains("detached HEAD"), "{blocker}");
        let error = h.dispatch(action).unwrap_err();
        assert!(error.to_string().contains("detached HEAD"), "{error}");
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
        assert_eq!(git_output(path, &["rev-parse", "HEAD"]), sha);
        git(path, &["switch", "-q", "-c", &format!("keep-{sha}")]);
    }

    // Retirement requires the stream's recorded branch; the rescue branch stays.
    git(
        Path::new(&environment.path),
        &["switch", "-q", &environment.branch],
    );
    h.mark_done(stream);
    assert_eq!(state_of(&h, stream), EnvironmentState::Retired);
    assert!(matches!(
        h.dispatch(Action::CleanUpWorktrees { force: false })
            .unwrap(),
        ActionOutcome::WorktreesCleanedUp { cleaned: 1 }
    ));
    assert!(!orphan.exists());
}

#[test]
fn clean_up_all_removes_every_safe_worktree() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let group = h.worktrees.path().join("acme-widgets");

    let finished = h.create("Finished", Some(fixture.repository), None);
    let finished_environment = h.worktree_for(finished);
    let finished_draft = Path::new(&finished_environment.path).join("draft.txt");
    std::fs::write(&finished_draft, "keep until done").unwrap();
    h.mark_done(finished);
    std::fs::remove_file(finished_draft).unwrap();

    let blocked = h.create("Blocked", Some(fixture.repository), None);
    let blocked_environment = h.worktree_for(blocked);
    std::fs::write(
        Path::new(&blocked_environment.path).join("draft.txt"),
        "keep me",
    )
    .unwrap();
    h.mark_done(blocked);

    let orphan = stray_worktree(&fixture, &group, "orphan");
    let blocked_orphan = stray_worktree(&fixture, &group, "blocked-orphan");
    std::fs::write(blocked_orphan.join("draft.txt"), "keep me").unwrap();
    let missing = stray_worktree(&fixture, &group, "missing")
        .canonicalize()
        .unwrap();
    std::fs::remove_dir_all(&missing).unwrap();

    let outcome = h
        .dispatch(Action::CleanUpWorktrees { force: false })
        .unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::WorktreesCleanedUp { cleaned: 3 }
    ));
    assert_eq!(state_of(&h, finished), EnvironmentState::Retired);
    assert!(!orphan.exists());
    assert!(h.entry(&missing).is_none());
    assert_eq!(state_of(&h, blocked), EnvironmentState::Active);
    assert!(blocked_orphan.exists());

    let records = h.core.action_log(10).unwrap();
    for kind in [
        "clean_up_worktrees",
        "retire_environment",
        "remove_worktree",
        "prune_worktrees",
    ] {
        assert!(
            records
                .iter()
                .any(|record| { record.kind == kind && record.status == ActionStatus::Succeeded })
        );
    }
}

#[test]
fn force_clean_up_closes_terminals_and_discards_uncommitted_changes() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let group = h.worktrees.path().join("acme-widgets");

    // 1. A clean finished stream (removed by safe cleanup first).
    let clean = h.create("Clean finished", Some(fixture.repository), None);
    let clean_env = h.worktree_for(clean);
    let clean_draft = Path::new(&clean_env.path).join("temp.txt");
    std::fs::write(&clean_draft, "hold until done").unwrap();
    h.mark_done(clean);
    std::fs::remove_file(clean_draft).unwrap();

    // 2. A finished stream with uncommitted changes.
    let dirty = h.create("Dirty finished", Some(fixture.repository), None);
    let dirty_env = h.worktree_for(dirty);
    std::fs::write(
        Path::new(&dirty_env.path).join("untracked.txt"),
        "discard me",
    )
    .unwrap();
    h.mark_done(dirty);

    // 3. A finished stream with an open terminal AND uncommitted changes.
    let with_terminal = h.create("Terminal finished", Some(fixture.repository), None);
    let terminal_env = h.worktree_for(with_terminal);
    std::fs::write(Path::new(&terminal_env.path).join("wip.txt"), "discard me").unwrap();
    h.mark_done(with_terminal);
    // Archiving closed its terminals; this one was opened in the kept worktree since.
    let _opened = h
        .dispatch(Action::OpenTerminal {
            stream_id: with_terminal,
            rows: 24,
            cols: 100,
        })
        .unwrap();

    // 4. A dirty orphaned worktree.
    let dirty_orphan = stray_worktree(&fixture, &group, "dirty-orphan");
    std::fs::write(dirty_orphan.join("draft.txt"), "discard me").unwrap();

    // 5. A finished stream with a hard blocker (detached HEAD): never force-cleaned.
    let detached = h.create("Detached finished", Some(fixture.repository), None);
    let detached_env = h.worktree_for(detached);
    git(
        Path::new(&detached_env.path),
        &["checkout", "-q", "--detach"],
    );
    let _sha = commit(Path::new(&detached_env.path), "unreferenced commit");
    h.mark_done(detached);

    let dirty_entry = h.entry(Path::new(&dirty_env.path)).unwrap();
    assert!(dirty_entry.blocker.is_some());
    assert!(dirty_entry.force_cleanable);

    let terminal_entry = h.entry(Path::new(&terminal_env.path)).unwrap();
    assert!(terminal_entry.blocker.is_some());
    assert!(terminal_entry.force_cleanable);

    let orphan_entry = h.entry(&dirty_orphan).unwrap();
    assert!(orphan_entry.blocker.is_some());
    assert!(orphan_entry.force_cleanable);

    let detached_entry = h.entry(Path::new(&detached_env.path)).unwrap();
    assert!(detached_entry.blocker.is_some());
    assert!(!detached_entry.force_cleanable);

    // Safe cleanup removes only the clean finished stream.
    let safe = h
        .dispatch(Action::CleanUpWorktrees { force: false })
        .unwrap();
    assert!(matches!(
        safe,
        ActionOutcome::WorktreesCleanedUp { cleaned: 1 }
    ));
    assert_eq!(state_of(&h, clean), EnvironmentState::Retired);
    assert_eq!(state_of(&h, dirty), EnvironmentState::Active);
    assert_eq!(state_of(&h, with_terminal), EnvironmentState::Active);
    assert!(dirty_orphan.exists());

    // Force cleanup closes terminals and removes the dirty finished & orphaned worktrees,
    // keeping their branches, while leaving the hard-blocked detached-HEAD stream alone.
    let forced = h
        .dispatch(Action::CleanUpWorktrees { force: true })
        .unwrap();
    assert!(matches!(
        forced,
        ActionOutcome::WorktreesCleanedUp { cleaned: 3 }
    ));
    assert_eq!(state_of(&h, dirty), EnvironmentState::Retired);
    assert!(!Path::new(&dirty_env.path).exists());
    assert_eq!(state_of(&h, with_terminal), EnvironmentState::Retired);
    assert!(!Path::new(&terminal_env.path).exists());
    assert!(
        h.detail(with_terminal)
            .terminals
            .iter()
            .all(|terminal| !terminal.running),
        "running terminal should be closed"
    );
    assert!(!dirty_orphan.exists());
    assert_eq!(state_of(&h, detached), EnvironmentState::Active);
    assert!(Path::new(&detached_env.path).exists());

    // Branches stay.
    for branch in [&dirty_env.branch, &terminal_env.branch, "dirty-orphan"] {
        assert!(
            git_output(&fixture.clone, &["branch", "--list", branch]).contains(branch),
            "branch {branch} should remain"
        );
    }

    let records = h.core.action_log(20).unwrap();
    assert!(
        records
            .iter()
            .any(|r| r.kind == "close_terminal" && r.status == ActionStatus::Succeeded)
    );
}

#[test]
fn force_retire_respects_hard_blockers_and_policy() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Hard blocked", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    // Uncommitted work keeps the worktree when the stream is archived, which
    // closes its terminals; this one is opened in the kept worktree since.
    std::fs::write(Path::new(&environment.path).join("wip.txt"), "keep me").unwrap();
    h.mark_done(stream);
    let _opened = h
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 100,
        })
        .unwrap();
    git(
        Path::new(&environment.path),
        &["checkout", "-q", "--detach"],
    );
    let _sha = commit(Path::new(&environment.path), "detached commit");

    // Automation cannot force-retire.
    let denied = ApiError::from(
        h.core
            .dispatch(
                Actor::Automation,
                Action::RetireEnvironment {
                    stream_id: stream,
                    force: true,
                },
            )
            .unwrap_err(),
    );
    assert_eq!(denied.kind, ApiErrorKind::Invalid);

    // Even a human cannot force-retire past a hard blocker, and the running terminal stays open.
    let error = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: true,
        })
        .unwrap_err();
    assert!(error.to_string().contains("detached HEAD"), "{error}");
    assert!(
        h.detail(stream)
            .terminals
            .iter()
            .any(|terminal| terminal.running),
        "terminal should not be closed when a hard blocker prevents retirement"
    );
}

#[test]
fn retiring_a_worktree_with_read_only_directories_empties_trash() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Read-only deps", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    let wt = Path::new(&environment.path);
    std::fs::write(wt.join(".gitignore"), "node_modules/\n").unwrap();
    git(wt, &["add", ".gitignore"]);
    let _sha = commit(wt, "ignore node_modules");

    let pkg = wt.join("node_modules/pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("index.js"), "export {}").unwrap();
    std::fs::set_permissions(&pkg, Permissions::from_mode(0o555)).unwrap();
    std::fs::set_permissions(wt.join("node_modules"), Permissions::from_mode(0o555)).unwrap();

    h.mark_done(stream);
    assert_eq!(state_of(&h, stream), EnvironmentState::Retired);
    assert!(!wt.exists());

    let trash = h.worktrees.path().join(".trash");
    wait_until("the trash to empty", || {
        std::fs::read_dir(&trash).map_or(true, |mut entries| entries.next().is_none())
    });
}

#[cfg(target_os = "macos")]
#[test]
fn retiring_and_startup_empty_trash_with_deny_delete_acl_on_node_modules() {
    use mergetray_core::tools::process::Invocation;

    let user = nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .unwrap()
        .unwrap()
        .name;
    let acl = format!("{user} deny delete");

    // 1. Retiring a worktree whose node_modules has `deny delete` empties `.trash`.
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Protected node_modules", Some(fixture.repository), None);
    let environment = h.worktree_for(stream);
    let wt = Path::new(&environment.path);
    std::fs::write(wt.join(".gitignore"), "node_modules/\n").unwrap();
    git(wt, &["add", ".gitignore"]);
    let _sha = commit(wt, "ignore node_modules");

    let node_modules = wt.join("node_modules");
    let pkg = node_modules.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("index.js"), "export {}").unwrap();
    let _output = Invocation::new(Path::new("/bin/chmod"), "/usr/bin:/bin")
        .args(["+a", &acl, node_modules.to_str().unwrap()])
        .run()
        .unwrap();

    h.mark_done(stream);
    assert_eq!(state_of(&h, stream), EnvironmentState::Retired);
    assert!(!wt.exists());

    let trash = h.worktrees.path().join(".trash");
    wait_until("the retired worktree trash to empty", || {
        std::fs::read_dir(&trash).map_or(true, |mut entries| entries.next().is_none())
    });

    // 2. Startup empties leftover `.trash` entries whose node_modules have `deny delete`.
    let startup_worktrees = tempfile::tempdir().unwrap();
    let leftover = startup_worktrees.path().join(".trash/old-stream-abc");
    let leftover_nm = leftover.join("node_modules");
    std::fs::create_dir_all(leftover_nm.join("dep")).unwrap();
    std::fs::write(leftover_nm.join("dep/index.js"), "export {}").unwrap();
    let _output = Invocation::new(Path::new("/bin/chmod"), "/usr/bin:/bin")
        .args(["+a", &acl, leftover_nm.to_str().unwrap()])
        .run()
        .unwrap();

    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let _core = Core::open_in_memory(deps(github, clock, startup_worktrees.path())).unwrap();

    let startup_trash = startup_worktrees.path().join(".trash");
    wait_until("startup trash cleanup to empty leftover worktree", || {
        std::fs::read_dir(&startup_trash).map_or(true, |mut entries| entries.next().is_none())
    });
}

/// Builds a per-test `git` wrapper script that appends one line per invocation
/// to a private log file and execs the real `git` binary.
fn counting_git_wrapper(dir: &Path, real_git: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let log = dir.join("git-invocations.log");
    let wrapper = dir.join("git");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        log.display(),
        real_git.display(),
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    log
}

fn read_git_invocations(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(ToOwned::to_owned)
        .collect()
}

fn harness_with_git_counter() -> (Harness, TempDir, PathBuf) {
    let counter_dir = tempfile::tempdir().unwrap();
    let mut log_path = PathBuf::new();
    let h = harness_with_tools(|tools| {
        let real_git = tools.git_path().unwrap().to_path_buf();
        log_path = counting_git_wrapper(counter_dir.path(), &real_git);
        tools.set_git_executable(counter_dir.path().join("git"));
    });
    (h, counter_dir, log_path)
}

#[test]
fn worktrees_and_retirement_minimize_git_subprocesses() {
    let (h, _counter_dir, log_path) = harness_with_git_counter();
    let fixture = h.register_clone("widgets");
    let group = h.worktrees.path().join("acme-widgets");

    // Mix of worktree kinds and blockers: 6 active/finished stream worktrees,
    // 2 orphans, 1 outside worktree, and 1 missing folder.
    let in_use_paths: Vec<PathBuf> = (0..4)
        .map(|i| {
            let stream = h.create(&format!("Active {i}"), Some(fixture.repository), None);
            PathBuf::from(h.worktree_for(stream).path)
        })
        .collect();

    let finished_clean = h.create("Finished clean", Some(fixture.repository), None);
    let finished_clean_env = h.worktree_for(finished_clean);
    let temp_file = Path::new(&finished_clean_env.path).join("hold.txt");
    std::fs::write(&temp_file, "hold until done").unwrap();
    h.mark_done(finished_clean);
    std::fs::remove_file(&temp_file).unwrap();

    let finished_dirty = h.create("Finished dirty", Some(fixture.repository), None);
    let finished_dirty_env = h.worktree_for(finished_dirty);
    std::fs::write(Path::new(&finished_dirty_env.path).join("wip.txt"), "dirty").unwrap();
    h.mark_done(finished_dirty);
    let _terminal = h
        .dispatch(Action::OpenTerminal {
            stream_id: finished_dirty,
            rows: 24,
            cols: 80,
        })
        .unwrap();

    let orphan_clean = stray_worktree(&fixture, &group, "orphan-clean");
    let orphan_dirty = stray_worktree(&fixture, &group, "orphan-dirty");
    std::fs::write(orphan_dirty.join("draft.txt"), "wip").unwrap();

    let elsewhere = tempfile::tempdir().unwrap();
    let outside = stray_worktree(&fixture, elsewhere.path(), "outside");
    let missing = stray_worktree(&fixture, &group, "missing")
        .canonicalize()
        .unwrap();
    std::fs::remove_dir_all(&missing).unwrap();

    // Reset counter right before measuring `worktrees()`.
    std::fs::write(&log_path, "").unwrap();
    let started = Instant::now();
    let view = h.core.worktrees().unwrap();
    let elapsed = started.elapsed();
    let worktrees_calls = read_git_invocations(&log_path);

    let find = |path: &Path| {
        let wanted = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        view.entries
            .iter()
            .find(|entry| Path::new(&entry.path) == wanted)
            .cloned()
            .unwrap_or_else(|| panic!("missing worktree entry for {}", path.display()))
    };
    for path in &in_use_paths {
        let entry = find(path);
        assert_eq!(entry.kind, WorktreeKind::InUse);
        assert_eq!(entry.blocker, None);
        assert!(!entry.force_cleanable);
    }
    let clean_entry = find(Path::new(&finished_clean_env.path));
    assert_eq!(clean_entry.kind, WorktreeKind::Finished);
    assert_eq!(clean_entry.blocker, None);

    let dirty_entry = find(Path::new(&finished_dirty_env.path));
    assert_eq!(dirty_entry.kind, WorktreeKind::Finished);
    assert!(dirty_entry.blocker.as_deref().unwrap().contains("terminal"));
    assert!(
        dirty_entry
            .blocker
            .as_deref()
            .unwrap()
            .contains("1 uncommitted change")
    );
    assert!(dirty_entry.force_cleanable);

    assert_eq!(find(&orphan_clean).kind, WorktreeKind::Orphaned);
    assert_eq!(find(&orphan_clean).blocker, None);
    let orphan_dirty_entry = find(&orphan_dirty);
    assert_eq!(orphan_dirty_entry.kind, WorktreeKind::Orphaned);
    assert_eq!(orphan_dirty_entry.changed_paths, Some(1));
    assert!(orphan_dirty_entry.force_cleanable);
    assert_eq!(find(&outside).kind, WorktreeKind::Outside);
    assert_eq!(find(&missing).kind, WorktreeKind::Missing);

    // 1 `worktree list` + 1 `common_dir(clone)` + 8 inspected existing worktrees * 3
    // (`status`, combined `rev-parse`, combined `ls-files`) + 1 outside (`status`) = 27.
    assert!(
        worktrees_calls.len() <= 27,
        "worktrees() spawned {} git processes in {:?} (expected <= 27)",
        worktrees_calls.len(),
        elapsed,
    );

    // Measure archiving a stream (`retire_when_done` -> `retire_blocker` + `RetireEnvironment`).
    let archive_stream = h.create("Archive me", Some(fixture.repository), None);
    let _archive_env = h.worktree_for(archive_stream);
    std::fs::write(&log_path, "").unwrap();
    h.mark_done(archive_stream);
    let retire_calls = read_git_invocations(&log_path);
    assert_eq!(state_of(&h, archive_stream), EnvironmentState::Retired);
    assert!(
        retire_calls.len() <= 25,
        "archiving a stream spawned {} git processes (expected <= 25)",
        retire_calls.len(),
    );
}
