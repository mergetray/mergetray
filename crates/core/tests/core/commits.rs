//! Committing a stream's uncommitted changes from the Code tab: only the files
//! chosen, with the message given, as a core action over the worktree.
use super::*;
use mergetray_core::readiness::{ReadinessCategory, RuleId};
use mergetray_core::stream_code::CodeScope;

/// The fixture comes back too: dropping it deletes the clone.
fn worktree(h: &Harness, name: &str) -> (StreamId, PathBuf, CloneFixture) {
    let fixture = h.register_clone(name);
    let stream = h.create("Debounce refreshes", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    (stream, PathBuf::from(&environment.path), fixture)
}

fn commit_changes(
    h: &Harness,
    stream: StreamId,
    paths: &[&str],
    title: &str,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::CommitChanges {
        stream_id: stream,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        title: title.to_owned(),
        body: "- Add the debounce\n\nRefs #694".to_owned(),
        staged: false,
    })
}

/// Commits what's staged, as the Staged lens does: `paths` is what it showed.
fn commit_staged(
    h: &Harness,
    stream: StreamId,
    paths: &[&str],
    title: &str,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::CommitChanges {
        stream_id: stream,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        title: title.to_owned(),
        body: String::new(),
        staged: true,
    })
}

#[test]
fn commits_only_the_chosen_files_with_the_message_given() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-some");
    std::fs::write(path.join("debounce.ts"), "export const wait = 750;\n").unwrap();
    std::fs::write(path.join("notes.md"), "scratch\n").unwrap();

    let outcome =
        commit_changes(&h, stream, &["debounce.ts"], "Debounce webhook refreshes").unwrap();
    let ActionOutcome::ChangesCommitted { sha, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };

    assert_eq!(git_output(&path, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        git_output(&path, &["log", "-1", "--format=%s%n%n%b"]).trim(),
        "Debounce webhook refreshes\n\n- Add the debounce\n\nRefs #694"
    );
    assert_eq!(
        git_output(&path, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        "debounce.ts"
    );
    // What wasn't chosen stays uncommitted.
    let code = h
        .core
        .stream_code(stream, CodeScope::Uncommitted)
        .unwrap()
        .unwrap();
    assert_eq!(
        code.files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        vec!["notes.md"]
    );
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ChangesCommitted { title, files: 1, .. } if title == "Debounce webhook refreshes"
    )));
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "commit_changes");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

fn stage(h: &Harness, stream: StreamId, paths: &[&str]) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::StageFiles {
        stream_id: stream,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    })
}

fn unstage(h: &Harness, stream: StreamId, paths: &[&str]) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::UnstageFiles {
        stream_id: stream,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    })
}

fn listed(h: &Harness, stream: StreamId, scope: CodeScope) -> Vec<String> {
    let mut paths: Vec<String> = h
        .core
        .stream_code(stream, scope)
        .unwrap()
        .unwrap()
        .files
        .into_iter()
        .map(|file| file.path)
        .collect();
    paths.sort();
    paths
}

#[test]
fn committing_from_the_staged_lens_commits_the_index_as_it_is() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-staged");
    std::fs::write(path.join("tracked.ts"), "export const a = 1;\n").unwrap();
    let _first = commit_changes(&h, stream, &["tracked.ts"], "Add tracked").unwrap();
    // An unrelated tracked edit and a new file, neither staged.
    std::fs::write(path.join("tracked.ts"), "export const a = 2;\n").unwrap();
    std::fs::write(path.join("notes.md"), "scratch\n").unwrap();
    // Staged, then edited again: only the staged version is committed.
    std::fs::write(path.join("debounce.ts"), "export const wait = 750;\n").unwrap();
    let _staged = stage(&h, stream, &["debounce.ts"]).unwrap();
    std::fs::write(path.join("debounce.ts"), "export const wait = 900;\n").unwrap();

    let _committed = commit_staged(&h, stream, &["debounce.ts"], "Debounce").unwrap();

    assert_eq!(
        git_output(&path, &["show", "--name-only", "--format=", "HEAD"]).trim(),
        "debounce.ts"
    );
    assert_eq!(
        git_output(&path, &["show", "HEAD:debounce.ts"]),
        "export const wait = 750;"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("debounce.ts")).unwrap(),
        "export const wait = 900;\n"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("tracked.ts")).unwrap(),
        "export const a = 2;\n"
    );
    assert_eq!(
        listed(&h, stream, CodeScope::Unstaged),
        vec!["debounce.ts", "notes.md", "tracked.ts"]
    );
    assert!(listed(&h, stream, CodeScope::Staged).is_empty());
}

#[test]
fn selected_commit_failure_preserves_the_index_and_reports_the_git_error() {
    use mergetray_core::test_support::write_executable;
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-hook");
    std::fs::write(path.join("chosen.ts"), "base\n").unwrap();
    std::fs::write(path.join("other.ts"), "base\n").unwrap();
    git(&path, &["add", "."]);
    let head = commit(&path, "Base");
    for file in ["chosen.ts", "other.ts"] {
        std::fs::write(path.join(file), "staged\n").unwrap();
    }
    git(&path, &["add", "."]);
    std::fs::write(path.join("chosen.ts"), "working\n").unwrap();
    std::fs::write(path.join("new.ts"), "new\n").unwrap();
    let before = git_output(&path, &["diff", "--cached"]);
    let hooks = path.join("test-hooks");
    std::fs::create_dir(&hooks).unwrap();
    let hook = hooks.join("pre-commit");
    write_executable(
        &hook,
        "#!/bin/sh\necho 'hook rejected commit' >&2\nexit 1\n",
    )
    .unwrap();
    git(
        &path,
        &["config", "core.hooksPath", hooks.to_str().unwrap()],
    );

    let error =
        ApiError::from(commit_changes(&h, stream, &["chosen.ts", "new.ts"], "Fail").unwrap_err());
    assert!(error.message.contains("hook rejected commit"));
    assert_eq!(git_output(&path, &["rev-parse", "HEAD"]), head);
    assert_eq!(git_output(&path, &["diff", "--cached"]), before);
    assert_eq!(
        std::fs::read_to_string(path.join("chosen.ts")).unwrap(),
        "working\n"
    );
    assert!(
        !h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::ChangesCommitted { .. }))
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    // A failed commit releases the index lock so the person can try again.
    std::fs::remove_file(hook).unwrap();
    let _committed = commit_changes(&h, stream, &["chosen.ts", "new.ts"], "Retry").unwrap();
    assert_eq!(git_output(&path, &["show", ":other.ts"]), "staged");
    assert_eq!(git_output(&path, &["show", "HEAD:chosen.ts"]), "working");
}

#[test]
fn code_mutations_refuse_an_active_session_or_missing_worktree() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "stage-active");
    std::fs::write(path.join("new.ts"), "new\n").unwrap();
    let _staged = stage(&h, stream, &["new.ts"]).unwrap();
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, mergetray_core::sessions::SessionState::Working);
    for error in [
        stage(&h, stream, &["new.ts"]).unwrap_err(),
        unstage(&h, stream, &["new.ts"]).unwrap_err(),
        commit_changes(&h, stream, &["new.ts"], "Wait").unwrap_err(),
        commit_staged(&h, stream, &["new.ts"], "Wait").unwrap_err(),
    ] {
        assert!(ApiError::from(error).message.contains("session"));
    }
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _done = h.wait_for_state(
        session.id,
        mergetray_core::sessions::SessionState::Interrupted,
    );
    std::fs::remove_dir_all(path).unwrap();
    assert!(
        ApiError::from(unstage(&h, stream, &["new.ts"]).unwrap_err())
            .message
            .contains("missing")
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
}

#[test]
fn creating_a_pull_request_pushes_the_branch_and_attaches_it() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "create-pr");
    std::fs::write(path.join("debounce.ts"), "export const wait = 750;\n").unwrap();
    git(&path, &["add", "."]);
    let _sha = commit(&path, "Debounce webhook refreshes");
    let branch = git_output(&path, &["branch", "--show-current"]);

    let blank = ApiError::from(create_pr(&h, stream, " ").unwrap_err());
    assert!(blank.message.contains("title"), "{}", blank.message);

    let outcome = create_pr(&h, stream, "Debounce webhook refreshes").unwrap();
    let ActionOutcome::PullRequestRecorded { pull_request, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    assert_eq!(pull_request.snapshot.head_branch, branch);
    let created = h.github.created.lock().unwrap().clone();
    assert_eq!(
        created,
        vec![CreatedPullRequest {
            head: branch.clone(),
            base: "main".to_owned(),
            title: "Debounce webhook refreshes".to_owned(),
            body: "- Add the debounce".to_owned(),
            draft: false,
        }]
    );
    // The branch is on the remote.
    assert!(!git_output(&path, &["ls-remote", "origin", &branch]).is_empty());
    assert!(h.detail(stream).pull_request.is_some());
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "create_pull_request");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::PullRequestAttached { .. }))
    );

    // One stream, one pull request.
    let again = ApiError::from(create_pr(&h, stream, "Again").unwrap_err());
    assert!(again.message.contains("already"), "{}", again.message);
}

fn create_pr(h: &Harness, stream: StreamId, title: &str) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::CreatePullRequest {
        stream_id: stream,
        title: title.to_owned(),
        body: "- Add the debounce".to_owned(),
        draft: false,
        commit_remaining: false,
    })
}

#[test]
fn creating_a_pull_request_validates_the_checkout_and_reports_external_errors() {
    let h = harness();
    let (stream, path, fixture) = worktree(&h, "create-pr-errors");
    let empty = ApiError::from(create_pr(&h, stream, "Empty").unwrap_err());
    assert!(empty.message.contains("commit"), "{empty:?}");
    std::fs::write(path.join("new.txt"), "new\n").unwrap();
    git(&path, &["add", "."]);
    let _sha = commit(&path, "Add file");
    let branch = git_output(&path, &["branch", "--show-current"]);
    git(&path, &["checkout", "-b", "other-branch"]);
    let mismatch = ApiError::from(create_pr(&h, stream, "Wrong branch").unwrap_err());
    assert!(mismatch.message.contains("branch"), "{mismatch:?}");
    git(&path, &["checkout", &branch]);
    let remote = git_output(&path, &["config", "remote.origin.url"]);
    git(
        &path,
        &["remote", "set-url", "origin", "/missing/create-pr-remote"],
    );
    let push = ApiError::from(create_pr(&h, stream, "Push fails").unwrap_err());
    assert!(
        push.message.contains("/missing/create-pr-remote"),
        "{push:?}"
    );
    assert!(h.github.created.lock().unwrap().is_empty());
    git(&path, &["remote", "set-url", "origin", &remote]);
    *h.github.create_failure.lock().unwrap() = true;
    let create = ApiError::from(create_pr(&h, stream, "Create fails").unwrap_err());
    assert!(create.detail.unwrap().contains("create denied by GitHub"));
    assert!(h.detail(stream).pull_request.is_none());
    assert!(!git_output(&path, &["ls-remote", "origin", &branch]).is_empty());
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    *h.github.create_failure.lock().unwrap() = false;
    let existing = h
        .github
        .add_pull_request(&branch, "main", "Existing", false);
    let duplicate = ApiError::from(create_pr(&h, stream, "Duplicate").unwrap_err());
    assert!(
        duplicate.message.contains(&format!("#{existing}")),
        "{duplicate:?}"
    );
    std::fs::remove_dir_all(&path).unwrap();
    let missing = ApiError::from(create_pr(&h, stream, "Missing").unwrap_err());
    assert!(missing.message.contains("missing"), "{missing:?}");
    let no_tree = h.create("No worktree", Some(fixture.repository), None);
    assert!(
        ApiError::from(create_pr(&h, no_tree, "Missing").unwrap_err())
            .message
            .contains("worktree")
    );
}

#[test]
fn creating_a_pr_validates_before_committing_remaining_changes() {
    for scenario in ["base", "wrong-branch", "attached", "existing"] {
        let h = harness();
        let fixture = h.register_clone("create-pr-before-commit");
        let stream = h.create("Create PR", Some(fixture.repository), None);
        let path = if scenario == "base" {
            let _local = h
                .dispatch(Action::UseLocalCheckout { stream_id: stream })
                .unwrap();
            fixture.clone.clone()
        } else {
            PathBuf::from(h.environment(stream).path)
        };
        if scenario == "attached" {
            let _pull = h.open_pr(stream, "Already open").unwrap();
        } else if scenario == "existing" {
            let branch = git_output(&path, &["branch", "--show-current"]);
            let _number = h
                .github
                .add_pull_request(&branch, "main", "Already open", false);
        } else if scenario == "wrong-branch" {
            git(&path, &["checkout", "-b", "other-branch"]);
        }
        std::fs::write(path.join("new.txt"), "keep this uncommitted\n").unwrap();
        git(&path, &["add", "new.txt"]);
        let head = git_output(&path, &["rev-parse", "HEAD"]);
        let status = git_output(&path, &["status", "--porcelain"]);
        let error = h
            .dispatch(Action::CreatePullRequest {
                stream_id: stream,
                title: "Invalid".to_owned(),
                body: String::new(),
                draft: false,
                commit_remaining: true,
            })
            .unwrap_err()
            .to_string();
        let expected = if scenario == "base" {
            "base branch"
        } else if scenario == "wrong-branch" {
            "different branch"
        } else {
            "already"
        };
        assert!(error.contains(expected), "{scenario}: {error}");
        assert_eq!(
            git_output(&path, &["rev-parse", "HEAD"]),
            head,
            "{scenario}"
        );
        assert_eq!(
            git_output(&path, &["status", "--porcelain"]),
            status,
            "{scenario}"
        );
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
        assert!(h.github.created.lock().unwrap().is_empty());
    }
}

#[test]
fn commits_a_deletion_that_is_already_staged() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-staged-deletion");
    std::fs::write(path.join("old.test.ts"), "test('old', () => {});\n").unwrap();
    std::fs::write(path.join("debounce.ts"), "export const wait = 500;\n").unwrap();
    let _first = commit_changes(&h, stream, &["old.test.ts", "debounce.ts"], "Add").unwrap();
    // An agent removes the test with `git rm`, so its deletion is staged.
    git(&path, &["rm", "--quiet", "old.test.ts"]);
    assert_eq!(
        listed(&h, stream, CodeScope::Uncommitted),
        vec!["old.test.ts"]
    );

    let _alone = commit_changes(&h, stream, &["old.test.ts"], "Drop the old test").unwrap();

    assert_eq!(
        git_output(&path, &["show", "--name-status", "--format=", "HEAD"]).trim(),
        "D\told.test.ts"
    );
    assert!(listed(&h, stream, CodeScope::Uncommitted).is_empty());

    // Staged and unstaged changes together, as "Commit the uncommitted files first" does.
    std::fs::write(path.join("gone.ts"), "export {};\n").unwrap();
    let _second = commit_changes(&h, stream, &["gone.ts"], "Add gone").unwrap();
    git(&path, &["rm", "--quiet", "gone.ts"]);
    std::fs::write(path.join("debounce.ts"), "export const wait = 750;\n").unwrap();
    std::fs::write(path.join("notes.md"), "scratch\n").unwrap();

    let _together = commit_changes(
        &h,
        stream,
        &["debounce.ts", "gone.ts", "notes.md"],
        "Debounce",
    )
    .unwrap();

    assert_eq!(
        git_output(&path, &["show", "--name-status", "--format=", "HEAD"]).trim(),
        "M\tdebounce.ts\nD\tgone.ts\nA\tnotes.md"
    );
    assert!(listed(&h, stream, CodeScope::Uncommitted).is_empty());
}

#[test]
fn commits_a_staged_deletion_whose_file_is_still_on_disk() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-untracked-deletion");
    std::fs::write(path.join(".env"), "TOKEN=secret\n").unwrap();
    std::fs::write(path.join("notes.md"), "scratch\n").unwrap();
    let _first = commit_changes(&h, stream, &[".env", "notes.md"], "Add").unwrap();
    // `.env` is ignored from now on and untracked with `git rm --cached`.
    std::fs::write(path.join(".gitignore"), ".env\n").unwrap();
    git(&path, &["rm", "--cached", "--quiet", ".env"]);
    assert_eq!(
        listed(&h, stream, CodeScope::Uncommitted),
        vec![".env", ".gitignore"]
    );

    let _alone = commit_changes(&h, stream, &[".env"], "Stop tracking .env").unwrap();

    assert_eq!(
        git_output(&path, &["show", "--name-status", "--format=", "HEAD"]).trim(),
        "D\t.env"
    );
    assert_eq!(
        std::fs::read_to_string(path.join(".env")).unwrap(),
        "TOKEN=secret\n"
    );
    assert_eq!(
        listed(&h, stream, CodeScope::Uncommitted),
        vec![".gitignore"]
    );

    // Not ignored, together with other changes: the file stays, untracked.
    git(&path, &["rm", "--cached", "--quiet", "notes.md"]);
    let _together = commit_changes(&h, stream, &[".gitignore", "notes.md"], "Ignore .env").unwrap();

    assert_eq!(
        git_output(&path, &["show", "--name-status", "--format=", "HEAD"]).trim(),
        "A\t.gitignore\nD\tnotes.md"
    );
    assert_eq!(
        std::fs::read_to_string(path.join("notes.md")).unwrap(),
        "scratch\n"
    );
    assert_eq!(listed(&h, stream, CodeScope::Uncommitted), vec!["notes.md"]);
}

#[test]
fn commits_a_file_recreated_after_its_deletion_was_staged() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-recreated");
    std::fs::write(path.join("debounce.ts"), "export const wait = 500;\n").unwrap();
    std::fs::write(path.join("before.ts"), "export const a = 1;\n").unwrap();
    let _first = commit_changes(&h, stream, &["debounce.ts", "before.ts"], "Add").unwrap();
    // Removed with `git rm`, then written again with new content.
    git(&path, &["rm", "--quiet", "debounce.ts"]);
    std::fs::write(path.join("debounce.ts"), "export const wait = 750;\n").unwrap();
    // Renamed with `git mv`, then a new file written at the old path.
    git(&path, &["mv", "before.ts", "after.ts"]);
    std::fs::write(path.join("before.ts"), "export const b = 2;\n").unwrap();

    let _committed = commit_changes(
        &h,
        stream,
        &["after.ts", "before.ts", "debounce.ts"],
        "Rewrite",
    )
    .unwrap();

    assert_eq!(
        git_output(
            &path,
            &["show", "--name-status", "--no-renames", "--format=", "HEAD"]
        )
        .trim(),
        "A\tafter.ts\nM\tbefore.ts\nM\tdebounce.ts"
    );
    assert_eq!(
        git_output(&path, &["show", "HEAD:debounce.ts"]),
        "export const wait = 750;"
    );
    assert!(listed(&h, stream, CodeScope::Uncommitted).is_empty());
}

#[test]
fn commits_a_rename_that_is_already_staged() {
    let h = harness();
    let (stream, path, _fixture) = worktree(&h, "commit-staged-rename");
    std::fs::write(path.join("before.ts"), "export const wait = 750;\n").unwrap();
    let _first = commit_changes(&h, stream, &["before.ts"], "Add").unwrap();
    git(&path, &["mv", "before.ts", "after.ts"]);
    assert_eq!(
        listed(&h, stream, CodeScope::Uncommitted),
        vec!["after.ts", "before.ts"]
    );

    let _renamed = commit_changes(&h, stream, &["after.ts", "before.ts"], "Rename").unwrap();

    assert_eq!(
        git_output(
            &path,
            &["show", "--name-status", "--no-renames", "--format=", "HEAD"]
        )
        .trim(),
        "A\tafter.ts\nD\tbefore.ts"
    );
    assert!(listed(&h, stream, CodeScope::Uncommitted).is_empty());
}

/// What the stream shows as its next step.
fn shown(h: &Harness, stream: StreamId) -> (RuleId, ReadinessCategory, String) {
    let readiness = h.detail(stream).summary.readiness;
    (readiness.rule, readiness.category, readiness.next_action)
}

/// A commit on the stream's worktree, ready to open a pull request from.
fn ready_to_open(h: &Harness, fixture: &CloneFixture, title: &str) -> StreamId {
    let stream = h.create(title, Some(fixture.repository), None);
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(path.join(format!("{stream}.txt")), "new\n").unwrap();
    git(&path, &["add", "."]);
    let _sha = commit(&path, title);
    stream
}

/// GitHub opens a pull request before it queues its checks. In a repository
/// whose pull requests run checks, the new one waits for them straight away
/// instead of asking for something while GitHub catches up.
#[test]
fn a_new_pull_request_waits_for_its_checks_where_the_repository_runs_them() {
    use mergetray_core::pulls::{CheckRun, ChecksState, ChecksSummary};
    let h = harness();
    let fixture = h.register_clone("create-pr-waits-for-checks");
    let running = ChecksSummary {
        state: ChecksState::Pending,
        passed: 0,
        failed: 0,
        pending: 1,
        failing: Vec::new(),
        runs: vec![CheckRun {
            name: "test".to_owned(),
            state: ChecksState::Pending,
            url: None,
        }],
    };

    // No pull request here has run checks: nothing to wait for.
    let first = ready_to_open(&h, &fixture, "First change");
    let ActionOutcome::PullRequestRecorded { pull_request, .. } =
        create_pr(&h, first, "First change").unwrap()
    else {
        panic!("expected a pull request");
    };
    assert_ne!(shown(&h, first).1, ReadinessCategory::Waiting);

    // Once one has, the next new pull request waits for its checks to start.
    h.github
        .update_pull_request(pull_request.snapshot.number, |pr| {
            pr.checks = running.clone();
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_request.id,
        })
        .unwrap();
    let second = ready_to_open(&h, &fixture, "Second change");
    let ActionOutcome::PullRequestRecorded { pull_request, .. } =
        create_pr(&h, second, "Second change").unwrap()
    else {
        panic!("expected a pull request");
    };
    let number = pull_request.snapshot.number;
    assert_eq!(
        shown(&h, second),
        (
            RuleId::PrChecksPending,
            ReadinessCategory::Waiting,
            format!("Waiting for checks to start on #{number}")
        )
    );

    // GitHub queues them.
    h.github
        .update_pull_request(number, |pr| pr.checks = running.clone());
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_request.id,
        })
        .unwrap();
    assert_eq!(shown(&h, second).2, format!("Checks running on #{number}"));

    // Checks that never start stop holding a third one after a while.
    let third = ready_to_open(&h, &fixture, "Third change");
    let ActionOutcome::PullRequestRecorded { pull_request, .. } =
        create_pr(&h, third, "Third change").unwrap()
    else {
        panic!("expected a pull request");
    };
    assert_eq!(shown(&h, third).1, ReadinessCategory::Waiting);
    h.clock.advance_millis(3 * 60_000);
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_request.id,
        })
        .unwrap();
    assert_ne!(shown(&h, third).1, ReadinessCategory::Waiting);

    // Checks seen only long ago may be from CI the repository no longer runs.
    h.clock.advance_millis(31 * 24 * 60 * 60_000);
    let fourth = ready_to_open(&h, &fixture, "Fourth change");
    let _recorded = create_pr(&h, fourth, "Fourth change").unwrap();
    assert_ne!(shown(&h, fourth).1, ReadinessCategory::Waiting);
}

/// GitHub settles reviewers, auto-merge and checks a moment after a pull
/// request action, so sync looks at that pull request again within seconds
/// for a short while, even when it's out of view.
#[test]
fn sync_follows_up_on_a_pull_request_soon_after_an_action_on_it() {
    use std::sync::atomic::Ordering;
    let h = harness();
    let fixture = h.register_clone("create-pr-follow-up");
    let stream = ready_to_open(&h, &fixture, "Follow up");
    let _created = create_pr(&h, stream, "Follow up").unwrap();
    let fetches = || h.github.fetch_pull_request_calls.load(Ordering::SeqCst);
    let synced = |h: &Harness| {
        let before = fetches();
        let report = h.core.sync_due();
        assert!(report.errors.is_empty(), "{report:?}");
        fetches() > before
    };

    assert!(!synced(&h), "the action just checked it");
    h.clock.advance_millis(2_000);
    assert!(synced(&h), "followed up two seconds after the action");
    h.clock.advance_millis(1_000);
    assert!(!synced(&h), "not again straight away");
    h.clock.advance_millis(2_000);
    assert!(synced(&h), "and again a couple of seconds later");

    // After the follow-up window, the usual schedule applies.
    h.clock.advance_millis(20_000);
    assert!(synced(&h));
    h.clock.advance_millis(2_000);
    assert!(!synced(&h), "back to the usual schedule");
}

/// A new pull request whose checks never start stops waiting after three
/// minutes even though GitHub reports nothing new, and open views are told,
/// once, so they don't keep showing Waiting.
#[test]
fn views_hear_when_a_new_pull_request_stops_waiting_for_checks() {
    use mergetray_core::ChangeNotifier;
    use mergetray_core::pulls::{CheckRun, ChecksState, ChecksSummary};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let notified = Arc::new(AtomicUsize::new(0));
    let mut core_deps = deps(github.clone(), clock.clone(), worktrees.path());
    let counter = Arc::clone(&notified);
    core_deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _previous = counter.fetch_add(1, Ordering::SeqCst);
    })));
    let h = Harness {
        core: Arc::new(Core::open_in_memory(core_deps).unwrap()),
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    };
    let fixture = h.register_clone("create-pr-checks-never-start");

    // An earlier pull request here ran checks.
    let earlier = ready_to_open(&h, &fixture, "Earlier change");
    let ActionOutcome::PullRequestRecorded { pull_request, .. } =
        create_pr(&h, earlier, "Earlier change").unwrap()
    else {
        panic!("expected a pull request");
    };
    h.github
        .update_pull_request(pull_request.snapshot.number, |pr| {
            pr.checks = ChecksSummary {
                state: ChecksState::Passing,
                passed: 1,
                failed: 0,
                pending: 0,
                failing: Vec::new(),
                runs: vec![CheckRun {
                    name: "test".to_owned(),
                    state: ChecksState::Passing,
                    url: None,
                }],
            };
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_request.id,
        })
        .unwrap();

    let stream = ready_to_open(&h, &fixture, "Never checked");
    let _created = create_pr(&h, stream, "Never checked").unwrap();
    assert_eq!(shown(&h, stream).1, ReadinessCategory::Waiting);
    let sync = |advance: i64| {
        h.clock.advance_millis(advance);
        let before = notified.load(Ordering::SeqCst);
        let report = h.core.sync_due();
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(report.updated, 0, "GitHub reports nothing new");
        notified.load(Ordering::SeqCst) - before
    };

    assert_eq!(sync(60_000), 0, "still waiting: nothing to tell");
    assert_eq!(sync(2 * 60_000), 1, "the wait ended");
    assert_ne!(shown(&h, stream).1, ReadinessCategory::Waiting);
    assert_eq!(sync(60_000), 0, "told once");
}
