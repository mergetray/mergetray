//! Working environments (git worktrees) and terminals.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use mergetray_core::domain::{Environment, EnvironmentState, TerminalEndReason, TerminalSession};
use mergetray_core::environments::EnvironmentHealth;
use mergetray_core::ids::TerminalId;
use mergetray_core::terminals::{TerminalEvent, TerminalSink};

use super::*;

impl Harness {
    pub(super) fn ensure(&self, stream_id: StreamId) -> Result<(Environment, bool), CoreError> {
        match self.dispatch(Action::EnsureEnvironment { stream_id })? {
            ActionOutcome::EnvironmentReady {
                environment,
                created,
                ..
            } => Ok((*environment, created)),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn open_terminal(&self, stream_id: StreamId) -> (TerminalSession, bool) {
        match self
            .dispatch(Action::OpenTerminal {
                stream_id,
                rows: 24,
                cols: 100,
            })
            .unwrap()
        {
            ActionOutcome::TerminalOpened {
                terminal,
                environment_created,
                ..
            } => (*terminal, environment_created),
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    pub(super) fn terminal(
        &self,
        stream_id: StreamId,
        id: TerminalId,
    ) -> mergetray_core::queries::TerminalSummary {
        self.detail(stream_id)
            .terminals
            .into_iter()
            .find(|terminal| terminal.session.id == id)
            .unwrap()
    }
}

/// Collects what a terminal viewer would receive.
#[derive(Default)]
pub(super) struct Viewer {
    output: Mutex<Vec<u8>>,
    pub(super) exited: std::sync::atomic::AtomicBool,
    pub(super) taken_over: Mutex<Vec<(mergetray_core::ids::DeviceId, String)>>,
}

impl Viewer {
    pub(super) fn sink(self: &Arc<Self>) -> TerminalSink {
        let viewer = Arc::clone(self);
        Arc::new(move |event| match event {
            TerminalEvent::Output { data } => viewer
                .output
                .lock()
                .unwrap()
                .extend(BASE64.decode(data).unwrap()),
            TerminalEvent::Exited { .. } => viewer
                .exited
                .store(true, std::sync::atomic::Ordering::SeqCst),
            TerminalEvent::TakenOver {
                device_id,
                device_name,
            } => viewer
                .taken_over
                .lock()
                .unwrap()
                .push((device_id, device_name)),
        })
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    pub(super) fn takeovers(&self) -> Vec<(mergetray_core::ids::DeviceId, String)> {
        self.taken_over.lock().unwrap().clone()
    }
}

#[test]
fn creates_the_worktree_lazily_from_freshly_fetched_origin() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    // A narrow fetch refspec must not leave the default branch stale.
    git(&fixture.clone, &["tag", "origin/main"]);
    git(
        &fixture.clone,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/other:refs/remotes/origin/other",
        ],
    );
    // Origin moves on after the clone was made; the clone's origin/main is now stale.
    let fresh = fixture.advance_origin("teammate's change");
    let stream = h.create("Fix checkout crash", Some(fixture.repository), None);
    assert!(h.detail(stream).environment.is_none());

    let (environment, created) = h.ensure(stream).unwrap();
    assert!(created);
    assert_eq!(environment.base_ref, "origin/main");
    assert_eq!(environment.base_commit, fresh);
    assert!(
        environment
            .branch
            .starts_with("mergetray/fix-checkout-crash-")
    );
    let path = Path::new(&environment.path);
    assert!(path.starts_with(h.worktrees.path().canonicalize().unwrap()));
    assert_eq!(git_output(path, &["rev-parse", "HEAD"]), fresh);
    assert_eq!(
        git_output(path, &["branch", "--show-current"]),
        environment.branch
    );
    // The branch must not track origin/main, or a pull would merge main into it.
    let upstream = git_command(path, &["rev-parse", "--abbrev-ref", "@{upstream}"]);
    assert!(!upstream.status.success());

    // Ensuring again reuses it.
    let (again, created_again) = h.ensure(stream).unwrap();
    assert!(!created_again);
    assert_eq!(again.id, environment.id);

    let detail = h.detail(stream);
    assert_eq!(detail.environment.unwrap().health, EnvironmentHealth::Ready);
    assert!(
        detail
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::EnvironmentCreated { .. }))
    );
}

#[test]
fn pulls_the_worktree_branch_from_its_upstream() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Review", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    let path = Path::new(&environment.path);
    let module = make_repo(None, false);
    git(
        path,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &path_of(&module),
            "module",
        ],
    );
    git(path, &["config", "submodule.module.ignore", "all"]);
    let _module_commit = commit(path, "add module");
    git(path, &["push", "-q", "-u", "origin", &environment.branch]);
    git(
        &fixture.seed,
        &["fetch", "-q", "origin", &environment.branch],
    );
    git(
        &fixture.seed,
        &[
            "checkout",
            "-q",
            "-b",
            &environment.branch,
            &format!("origin/{}", environment.branch),
        ],
    );
    let latest = commit(&fixture.seed, "new remote work");
    git(
        &fixture.seed,
        &["push", "-q", "origin", &environment.branch],
    );

    for local in [path.join("local.txt"), path.join("module/local.txt")] {
        std::fs::write(&local, "unfinished").unwrap();
        let error = h
            .dispatch(Action::PullLatest { stream_id: stream })
            .unwrap_err();
        assert!(error.to_string().contains("Commit or discard"));
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
        assert_ne!(git_output(path, &["rev-parse", "HEAD"]), latest);
        std::fs::remove_file(local).unwrap();
    }

    assert!(matches!(
        h.dispatch(Action::PullLatest { stream_id: stream })
            .unwrap(),
        ActionOutcome::EnvironmentPulled { .. }
    ));
    assert_eq!(git_output(path, &["rev-parse", "HEAD"]), latest);
    assert_eq!(h.core.action_log(1).unwrap()[0].kind, "pull_latest");
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::EnvironmentPulled { .. }))
    );
}

#[test]
fn retiring_keeps_the_branch_and_recreating_restores_the_work() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Refactor", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    // A same-named tag must not hide the branch's later, unpushed work.
    git(&fixture.clone, &["tag", &environment.branch]);
    let tip = commit(Path::new(&environment.path), "work in progress");

    let retired = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap();
    assert!(matches!(retired, ActionOutcome::EnvironmentRetired { .. }));
    assert!(!Path::new(&environment.path).exists());
    assert_eq!(
        git_output(
            &fixture.clone,
            &["rev-parse", &format!("refs/heads/{}", environment.branch)],
        ),
        tip
    );

    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert_eq!(inspection.health, EnvironmentHealth::Retired);
    assert_eq!(inspection.environment.state, EnvironmentState::Retired);
    assert_eq!(inspection.commits_ahead_of_base, Some(1));
    assert_eq!(inspection.unpushed_commits, Some(1));

    // Ensuring a retired environment doesn't silently rebuild it.
    assert!(
        h.ensure(stream)
            .unwrap_err()
            .to_string()
            .contains("retired")
    );

    let recreated = h
        .dispatch(Action::RecreateEnvironment { stream_id: stream })
        .unwrap();
    assert!(matches!(
        recreated,
        ActionOutcome::EnvironmentReady { created: true, .. }
    ));
    assert_eq!(
        git_output(Path::new(&environment.path), &["rev-parse", "HEAD"]),
        tip
    );
    assert_eq!(
        h.detail(stream).environment.unwrap().health,
        EnvironmentHealth::Ready
    );
}

#[test]
fn retiring_refuses_uncommitted_changes() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Draft", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    std::fs::write(Path::new(&environment.path).join("notes.txt"), "unsaved").unwrap();

    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert_eq!(inspection.changed_paths, Some(1));

    let error = ApiError::from(
        h.dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(error.message.contains("uncommitted"), "{}", error.message);
    assert!(Path::new(&environment.path).join("notes.txt").exists());
}

#[test]
fn a_missing_worktree_is_reported_not_replaced() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Fragile", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    std::fs::remove_dir_all(&environment.path).unwrap();

    assert_eq!(
        h.detail(stream).environment.unwrap().health,
        EnvironmentHealth::Missing
    );
    let error = h.ensure(stream).unwrap_err().to_string();
    assert!(
        error.contains("missing") && error.contains("Recreate"),
        "{error}"
    );

    let _recreated = h
        .dispatch(Action::RecreateEnvironment { stream_id: stream })
        .unwrap();
    assert_eq!(
        h.detail(stream).environment.unwrap().health,
        EnvironmentHealth::Ready
    );
}

#[test]
fn an_unrecognized_folder_is_never_removed() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Squatter", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    std::fs::remove_dir_all(&environment.path).unwrap();
    git(&fixture.clone, &["worktree", "prune"]);
    std::fs::create_dir_all(&environment.path).unwrap();
    std::fs::write(Path::new(&environment.path).join("precious.txt"), "keep").unwrap();

    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert!(matches!(
        inspection.health,
        EnvironmentHealth::Unrecognized { .. }
    ));
    assert!(
        h.dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .is_err()
    );
    assert!(
        h.dispatch(Action::RecreateEnvironment { stream_id: stream })
            .is_err()
    );
    assert!(Path::new(&environment.path).join("precious.txt").exists());
}

#[test]
fn a_terminal_runs_in_the_worktree_and_keeps_its_scrollback() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Shell work", Some(fixture.repository), None);

    let (terminal, environment_created) = h.open_terminal(stream);
    assert!(
        environment_created,
        "opening a terminal creates the worktree"
    );
    let environment = h.detail(stream).environment.unwrap().environment;
    assert_eq!(terminal.cwd, environment.path);

    // A stale detach (for example from a remounted view) must not cut off a newer viewer.
    let stale = Arc::new(Viewer::default());
    let stale_token = h
        .core
        .attach_terminal(terminal.id, &stale.sink())
        .unwrap()
        .unwrap();
    let viewer = Arc::new(Viewer::default());
    let token = h
        .core
        .attach_terminal(terminal.id, &viewer.sink())
        .unwrap()
        .unwrap();
    assert_ne!(token, stale_token);
    h.core.detach_terminal(terminal.id, stale_token).unwrap();
    h.core
        .write_terminal(
            terminal.id,
            b"pwd -P; echo \"build-[$TS_RS_EXPORT_DIR$CARGO_MANIFEST_DIR]\"; echo \"marker-$((40 + 2))\"; echo \"$MERGETRAY_BRANCH\"\n",
        )
        .unwrap();
    wait_until("terminal output", || viewer.text().contains("marker-42"));
    let text = viewer.text();
    // `cargo run` (like `cargo test` here) sets these for the app; a shell in
    // a worktree must not see them, or it writes into the app's checkout.
    assert!(std::env::var_os("TS_RS_EXPORT_DIR").is_some());
    assert!(text.contains("build-[]"), "{text}");
    assert!(text.contains(&environment.path), "{text}");
    assert!(text.contains(&environment.branch), "{text}");
    h.core.resize_terminal(terminal.id, 40, 120).unwrap();

    // The overview can show what happened while the shell is still running.
    let summary = h.terminal(stream, terminal.id);
    assert!(summary.running);
    assert!(
        summary.tail.iter().any(|line| line == "marker-42"),
        "{:?}",
        summary.tail
    );

    // Can't retire a worktree with a live shell in it.
    let error = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap_err();
    assert!(error.to_string().contains("terminal"), "{error}");

    let closed = h.dispatch(Action::CloseTerminal {
        terminal_id: terminal.id,
    });
    assert!(matches!(closed, Ok(ActionOutcome::TerminalClosed { .. })));
    wait_until("terminal end recorded", || {
        h.terminal(stream, terminal.id).session.ended_at.is_some()
    });
    let ended = h.terminal(stream, terminal.id);
    assert!(!ended.running);
    assert_eq!(ended.session.end_reason, Some(TerminalEndReason::Closed));
    assert!(ended.tail.iter().any(|line| line == "marker-42"));
    assert!(viewer.exited.load(std::sync::atomic::Ordering::SeqCst));

    // A new viewer of an ended terminal gets its saved scrollback and exit.
    let late = Arc::new(Viewer::default());
    assert_eq!(
        h.core.attach_terminal(terminal.id, &late.sink()).unwrap(),
        None
    );
    assert!(late.text().contains("marker-42"));
    assert!(late.exited.load(std::sync::atomic::Ordering::SeqCst));

    // With the shell gone, retiring works.
    assert!(
        h.dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .is_ok()
    );
}

#[test]
fn local_repositories_ask_to_commit_and_merge_instead_of_opening_a_pull_request() {
    use mergetray_core::readiness::{ReadinessTarget, RuleId};

    let h = harness();
    let dir = make_repo(None, false);
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&dir),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    assert_eq!(repository.repo, None);
    let stream = h.create("Local work", Some(repository.id), None);
    let (environment, _) = h.ensure(stream).unwrap();
    let path = Path::new(&environment.path);
    let readiness = || {
        let _probed = h.core.inspect_environment_and_probe(stream).unwrap();
        h.core
            .stream_detail_cached(stream)
            .unwrap()
            .summary
            .readiness
    };

    std::fs::write(path.join("idea.txt"), "draft\n").unwrap();
    let uncommitted = readiness();
    assert_eq!(
        (uncommitted.rule, uncommitted.next_action.as_str()),
        (
            RuleId::LocalReviewAvailable,
            "Review changes before committing"
        )
    );
    assert_eq!(uncommitted.target, ReadinessTarget::Worktree);
    assert!(
        !uncommitted
            .buttons()
            .contains(&mergetray_core::readiness::CallToAction::PreparePullRequest)
    );

    git(path, &["add", "idea.txt"]);
    git(path, &["commit", "-q", "-m", "Add idea"]);
    let committed = readiness();
    assert_eq!(
        (committed.rule, committed.next_action.as_str()),
        (
            RuleId::LocalReviewAvailable,
            "Review changes before merging"
        )
    );
    // Shorthand names an issue in the stream's own GitHub repository, which
    // this one doesn't have.
    for shorthand in ["#123", "123"] {
        assert_eq!(
            h.core
                .resolve_source(shorthand, Some(repository.id))
                .unwrap_err()
                .to_string(),
            "This repository has no GitHub remote, so name the issue's repository, like owner/repo#123, or paste its URL."
        );
    }
    // With no remote, nothing can be pushed, so nothing is "not pushed".
    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert_eq!(inspection.commits_ahead_of_base, Some(1));
    assert_eq!(inspection.unpushed_commits, None);
}

#[test]
fn local_repositories_register_and_create_worktrees_without_github() {
    let h = harness();
    let dir = make_repo(None, false);
    git(dir.path(), &["branch", "-m", "toy"]);
    let path = path_of(&dir);
    let inspection = h.core.inspect_repository(&path).unwrap();
    assert_eq!(inspection.repo, None);
    assert!(!inspection.has_origin_remote);
    assert_eq!(inspection.default_branch, "toy");
    assert_eq!(
        inspection.default_branch_source,
        DefaultBranchSource::LocalHead
    );
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository { path: path.clone() })
        .unwrap()
    else {
        panic!("expected repository");
    };
    assert_eq!(repository.repo, None);
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Succeeded
    );
    assert_eq!(
        h.core
            .inspect_repository(&path)
            .unwrap()
            .existing_repository_id,
        Some(repository.id)
    );
    assert!(h.dispatch(Action::RegisterRepository { path }).is_err());
    // Local identity is the path, so multiple repositories without remotes coexist.
    let second = tempfile::tempdir().unwrap();
    git(second.path(), &["init", "-q", "-b", "main"]);
    let ActionOutcome::RepositoryRegistered { repository: empty } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&second),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    let empty_stream = h.create("First commit", Some(empty.id), None);
    assert!(
        h.ensure(empty_stream)
            .unwrap_err()
            .to_string()
            .contains("Create a commit")
    );
    let stream = h.create("Local work", Some(repository.id), None);
    let (environment, _) = h.ensure(stream).unwrap();
    assert_eq!(environment.base_ref, "toy");
    assert_eq!(
        git_output(dir.path(), &["rev-parse", "toy"]),
        git_output(Path::new(&environment.path), &["rev-parse", "HEAD"])
    );
    assert!(h.core.sync_pull_requests().errors.is_empty());
    let error = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(1),
        })
        .unwrap_err();
    assert!(error.to_string().contains("no GitHub remote"));
}

#[test]
fn non_github_remotes_register_as_local_repositories_and_create_worktrees() {
    let h = harness();

    // Non-GitHub remotes with origin/HEAD (GitLab, Bitbucket, self-hosted, custom SSH alias)
    // inspect and register as local repositories, preferring origin/HEAD even on another branch.
    for remote in [
        "https://gitlab.com/acme/widgets.git",
        "git@bitbucket.org:acme/widgets.git",
        "https://git.internal.example/team/widgets.git",
        "git@github-work:acme/widgets.git",
    ] {
        let dir = make_repo(Some(remote), true);
        git(dir.path(), &["checkout", "-q", "-b", "feature"]);
        let path = path_of(&dir);
        let inspection = h.core.inspect_repository(&path).unwrap();
        assert_eq!(inspection.repo, None, "{remote}");
        assert!(inspection.has_origin_remote, "{remote}");
        assert_eq!(inspection.default_branch, "main", "{remote}");
        assert_eq!(
            inspection.default_branch_source,
            DefaultBranchSource::OriginHead,
            "{remote}"
        );
        let ActionOutcome::RepositoryRegistered { repository } = h
            .dispatch(Action::RegisterRepository { path: path.clone() })
            .unwrap()
        else {
            panic!("expected repository for {remote}");
        };
        assert_eq!(repository.repo, None);
        assert_eq!(repository.default_branch, "main");
        let stream = h.create(&format!("Work on {remote}"), Some(repository.id), None);
        let (environment, _) = h.ensure(stream).unwrap();
        assert_eq!(environment.base_ref, "main");
        assert_eq!(
            git_output(dir.path(), &["rev-parse", "main"]),
            git_output(Path::new(&environment.path), &["rev-parse", "HEAD"])
        );
    }

    // Without origin/HEAD, fall back to the checked-out local branch.
    let no_origin_head = make_repo(Some("git@github-work:acme/no-head.git"), false);
    git(no_origin_head.path(), &["branch", "-m", "develop"]);
    let no_head_path = path_of(&no_origin_head);
    let inspection = h.core.inspect_repository(&no_head_path).unwrap();
    assert_eq!(inspection.repo, None);
    assert!(inspection.has_origin_remote);
    assert_eq!(inspection.default_branch, "develop");
    assert_eq!(
        inspection.default_branch_source,
        DefaultBranchSource::LocalHead
    );

    // With origin/HEAD pointing to origin/main when no local `main` branch exists,
    // worktree creation falls back to `refs/remotes/origin/main` without hitting the network.
    let remote_only_default = make_repo(Some("https://gitlab.com/acme/remote-head.git"), true);
    git(
        remote_only_default.path(),
        &["checkout", "-q", "-b", "working"],
    );
    git(remote_only_default.path(), &["branch", "-D", "main"]);
    let remote_only_path = path_of(&remote_only_default);
    let inspection = h.core.inspect_repository(&remote_only_path).unwrap();
    assert_eq!(inspection.repo, None);
    assert!(inspection.has_origin_remote);
    assert_eq!(inspection.default_branch, "main");
    assert_eq!(
        inspection.default_branch_source,
        DefaultBranchSource::OriginHead
    );
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: remote_only_path,
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    let stream = h.create("From origin main", Some(repository.id), None);
    let (environment, _) = h.ensure(stream).unwrap();
    assert_eq!(environment.base_ref, "origin/main");
    assert_eq!(
        git_output(remote_only_default.path(), &["rev-parse", "origin/main"]),
        git_output(Path::new(&environment.path), &["rev-parse", "HEAD"])
    );
    assert!(h.core.sync_pull_requests().errors.is_empty());
    let error = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(1),
        })
        .unwrap_err();
    assert!(error.to_string().contains("no GitHub remote"));
}

fn git_logging_harness() -> (Harness, PathBuf) {
    use mergetray_core::test_support::write_executable;

    let wrapper_dir = tempfile::tempdir().unwrap();
    let log_path = wrapper_dir.path().join("git.log");
    let wrapper_path = wrapper_dir.path().join("git");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let mut core_deps = deps(github.clone(), clock.clone(), worktrees.path());
    let real_git = std::env::split_paths(&core_deps.tools.path_env)
        .map(|dir| dir.join("git"))
        .find(|candidate| candidate.is_file())
        .unwrap();
    write_executable(
        &wrapper_path,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log_path.display(),
            real_git.display(),
        ),
    )
    .unwrap();
    core_deps.tools.set_git_executable(wrapper_path);
    let core = Arc::new(Core::open_in_memory(core_deps).unwrap());
    let harness = Harness {
        core,
        github,
        clock,
        dirs: vec![wrapper_dir],
        worktrees,
    };
    (harness, log_path)
}

#[test]
fn stream_detail_cached_spawns_no_git_and_uses_probed_observations() {
    use mergetray_core::readiness::RuleId;
    use mergetray_core::sessions::SessionState;
    use mergetray_core::stream_workflow::StreamWorkflowStage as Stage;

    let (h, log_path) = git_logging_harness();
    let cached_without_git = |stream: StreamId| {
        let _removed = std::fs::remove_file(&log_path);
        let detail = h.core.stream_detail_cached(stream).unwrap();
        let calls = std::fs::read_to_string(&log_path).map_or(0, |text| text.lines().count());
        assert_eq!(calls, 0, "stream_detail_cached must not spawn git");
        detail
    };

    let fixture = h.register_clone("widgets");
    let stream = h.create("Decouple git", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    let path = Path::new(&environment.path);

    // 1. Before any probe, cached detail spawns zero git subprocesses.
    assert_eq!(cached_without_git(stream).summary.stream.id, stream);

    // 2. First probe populates the cache; repeat with unchanged git reports unchanged.
    let (inspection, changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert_eq!(
        (inspection.unwrap().changed_paths, changed),
        (Some(0), true)
    );
    let (inspection, changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert_eq!(
        (inspection.unwrap().changed_paths, changed),
        (Some(0), false)
    );

    // 3. Uncommitted file: cached read spawns zero git until probed, then reflects it.
    std::fs::write(path.join("idea.txt"), "draft\n").unwrap();
    assert_ne!(
        cached_without_git(stream).summary.readiness.rule,
        RuleId::LocalReviewAvailable
    );
    let (inspection, changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert_eq!(
        (inspection.unwrap().changed_paths, changed),
        (Some(1), true)
    );
    assert_eq!(
        cached_without_git(stream).summary.readiness.rule,
        RuleId::LocalReviewAvailable
    );

    // 4. Active session withholds local-change readiness from live SQLite with zero git.
    git(path, &["add", "idea.txt"]);
    git(path, &["commit", "-m", "Add idea"]);
    let gate = h.worktrees.path().join("hold-session");
    let (session, _) = h
        .start_session(stream, &format!("await {}", gate.display()))
        .unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let while_working = cached_without_git(stream);
    assert_eq!(while_working.summary.readiness.rule, RuleId::SessionWorking);
    assert!(
        !while_working
            .summary
            .status
            .pending_actions
            .iter()
            .any(|a| a.rule == RuleId::LocalReviewAvailable)
    );

    // 5. After session settles and Planning ends, probing updates cached stage & branch errors.
    std::fs::write(&gate, "reply done").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _set = h
        .dispatch(Action::SetStreamWorkflow {
            stream_id: stream,
            template: mergetray_core::stream_workflow::StreamWorkflowTemplate::Deliver,
            stage: Stage::Implement,
            expected_stage: Some(Stage::Planning),
            expected_head: None,
        })
        .unwrap();
    let (inspection, changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert_eq!(
        (inspection.unwrap().commits_ahead_of_base, changed),
        (Some(1), true)
    );
    assert_eq!(
        cached_without_git(stream).stream_workflow.current,
        Some(Stage::CreatePullRequest)
    );

    git(path, &["checkout", "-b", "stray"]);
    let (inspection, changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert_eq!(
        (inspection.unwrap().unexpected_branch.as_deref(), changed),
        (Some("stray"), true)
    );
    let wrong_branch = cached_without_git(stream);
    assert_eq!(wrong_branch.summary.readiness.rule, RuleId::WorktreeBroken);
    assert!(
        wrong_branch
            .summary
            .readiness
            .next_action
            .contains("different branch")
    );
}

#[test]
fn stream_detail_cached_preserves_workflow_session_activity_for_standalone_streams() {
    use mergetray_core::sessions::{SessionProvider, SessionState};
    use mergetray_core::settings::WorkflowClassifier;

    let (h, log_path) = git_logging_harness();
    let stream = h.create("Standalone plan", None, None);
    let mut settings = h.core.settings().unwrap();
    settings.workflow_classifier = Some(WorkflowClassifier {
        provider: SessionProvider::Codex,
        model: Some("fake-fast".to_owned()),
        effort: Some("low".to_owned()),
    });
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();

    let (session, _) = h
        .start_session(stream, "reply Implementing the agreed change")
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    h.core.classify_workflow_turns().unwrap();

    // Unprobed cached detail preserves classifier activity with git: None.
    let _removed = std::fs::remove_file(&log_path);
    let before_probe = h.core.stream_detail_cached(stream).unwrap();
    let calls = std::fs::read_to_string(&log_path).map_or(0, |text| text.lines().count());
    assert_eq!(calls, 0);
    assert_eq!(
        before_probe.stream_workflow.session_activity,
        Some(mergetray_core::stream_workflow::WorkflowSessionActivity::Implementing)
    );

    let live = h.core.stream_detail(stream).unwrap();
    assert_eq!(
        live.stream_workflow.session_activity,
        Some(mergetray_core::stream_workflow::WorkflowSessionActivity::Implementing)
    );

    // Inspecting a standalone environment keeps the cache aligned with current_env
    // and preserves workflow session activity with zero git subprocesses.
    let (_inspection, _changed) = h.core.inspect_environment_and_probe(stream).unwrap();
    let (_inspection, changed_again) = h.core.inspect_environment_and_probe(stream).unwrap();
    assert!(!changed_again);

    let _removed = std::fs::remove_file(&log_path);
    let cached = h.core.stream_detail_cached(stream).unwrap();
    let calls = std::fs::read_to_string(&log_path).map_or(0, |text| text.lines().count());
    assert_eq!(calls, 0);
    assert_eq!(
        cached.stream_workflow.session_activity,
        live.stream_workflow.session_activity
    );
    assert_eq!(
        cached.stream_workflow.session_activity_error,
        live.stream_workflow.session_activity_error
    );
}

#[test]
fn failed_terminal_spawn_leaves_no_orphan_row_and_instant_exit_is_recorded() {
    // 1. When PTY spawning fails, no terminal row or TerminalOpened event is left behind.
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let mut bad_deps = deps(github.clone(), clock.clone(), worktrees.path());
    bad_deps.shell = PathBuf::from("/nonexistent-mergetray-shell-binary");
    let bad = Harness {
        core: Arc::new(Core::open_in_memory(bad_deps).unwrap()),
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    };
    let fixture = bad.register_clone("widgets");
    let stream = bad.create("Broken shell", Some(fixture.repository), None);
    let err = bad
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 80,
        })
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("nonexistent-mergetray-shell-binary"),
        "{err}"
    );
    let detail = bad.detail(stream);
    assert!(
        detail.terminals.is_empty(),
        "failed PTY spawn must not leave a terminal row"
    );
    assert!(
        !detail
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::TerminalOpened { .. })),
        "failed PTY spawn must not emit TerminalOpened"
    );
    assert_eq!(
        bad.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );

    // 2. A command that exits immediately still has its terminal row and exit recorded.
    let h = harness();
    let fixture = h.register_clone("widgets");
    let _saved = h
        .dispatch(Action::SetRepositoryCommands {
            repository_id: fixture.repository,
            launch_command: "true".to_owned(),
            checks_command: String::new(),
        })
        .unwrap();
    let stream = h.create("Fast exit", Some(fixture.repository), None);
    let ActionOutcome::TerminalOpened { terminal, .. } = h
        .dispatch(Action::RunRepositoryCommand {
            stream_id: stream,
            command: mergetray_core::actions::RepositoryCommand::Launch,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    else {
        panic!("expected TerminalOpened");
    };
    wait_until("instant exit recorded", || {
        h.terminal(stream, terminal.id).session.ended_at.is_some()
    });
    let ended = h.terminal(stream, terminal.id);
    assert_eq!(ended.session.exit_code, Some(0));
    assert_eq!(ended.session.end_reason, Some(TerminalEndReason::Exited));
}

#[test]
fn a_viewer_that_left_before_attaching_takes_the_terminal_from_nobody() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Cancelled attach", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let current = Arc::new(Viewer::default());
    let _token = h
        .core
        .attach_terminal(terminal.id, &current.sink())
        .unwrap()
        .unwrap();

    let late = Arc::new(Viewer::default());
    let device = h.core.device_identity().unwrap();
    let attached = h
        .core
        .attach_terminal_as(terminal.id, device, false, &late.sink(), &|| false)
        .unwrap();

    assert_eq!(attached, None);
    assert!(current.takeovers().is_empty());
    h.core
        .write_terminal(terminal.id, b"echo still-$((40 + 2))\n")
        .unwrap();
    wait_until("the current viewer keeps its output", || {
        current.text().contains("still-42")
    });
    assert!(late.text().is_empty());
}

#[test]
fn attaching_a_new_terminal_viewer_reports_taken_over_with_device_identity() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Takeover test", Some(fixture.repository), None);
    let (terminal, _) = h.open_terminal(stream);
    let local_device = h.core.device_identity().unwrap();

    // Local viewer attaches first.
    let local_viewer = Arc::new(Viewer::default());
    let local_token = h
        .core
        .attach_terminal(terminal.id, &local_viewer.sink())
        .unwrap()
        .unwrap();
    assert!(local_viewer.takeovers().is_empty());

    // A remote viewer takes over: the local viewer receives TakenOver with the remote identity.
    let remote_device = mergetray_core::device::DeviceIdentity {
        id: mergetray_core::ids::DeviceId::generate(),
        name: "MacBook Pro".to_owned(),
    };
    let remote_viewer = Arc::new(Viewer::default());
    let remote_token = h
        .core
        .attach_terminal_as(
            terminal.id,
            remote_device.clone(),
            false,
            &remote_viewer.sink(),
            &|| true,
        )
        .unwrap()
        .unwrap();
    assert_ne!(local_token, remote_token);
    assert_eq!(
        local_viewer.takeovers(),
        vec![(remote_device.id, "MacBook Pro".to_owned())]
    );
    assert!(remote_viewer.takeovers().is_empty());

    // Subsequent output goes only to the remote viewer.
    h.core
        .write_terminal(terminal.id, b"echo remote-only-marker\n")
        .unwrap();
    wait_until("remote viewer receives output", || {
        remote_viewer.text().contains("remote-only-marker")
    });
    assert!(!local_viewer.text().contains("remote-only-marker"));

    // Local viewer takes the terminal back: remote viewer receives TakenOver with local identity.
    let resumed_local = Arc::new(Viewer::default());
    let _resumed_token = h
        .core
        .attach_terminal(terminal.id, &resumed_local.sink())
        .unwrap()
        .unwrap();
    assert_eq!(
        remote_viewer.takeovers(),
        vec![(local_device.id, local_device.name.clone())]
    );
    assert!(resumed_local.text().contains("remote-only-marker"));

    // A remote viewer that only reconnects leaves the terminal with whoever has it now.
    let reconnected = Arc::new(Viewer::default());
    let refused = h
        .core
        .attach_terminal_as(
            terminal.id,
            remote_device,
            true,
            &reconnected.sink(),
            &|| true,
        )
        .unwrap();
    assert_eq!(refused, None);
    assert_eq!(
        reconnected.takeovers(),
        vec![(local_device.id, local_device.name.clone())]
    );
    assert!(resumed_local.takeovers().is_empty());

    // The device that has it can reconnect to it.
    let same_device = Arc::new(Viewer::default());
    let resumed = h
        .core
        .attach_terminal_as(
            terminal.id,
            local_device,
            true,
            &same_device.sink(),
            &|| true,
        )
        .unwrap();
    assert!(resumed.is_some());
    assert!(same_device.text().contains("remote-only-marker"));

    let _closed = h
        .dispatch(Action::CloseTerminal {
            terminal_id: terminal.id,
        })
        .unwrap();
}
