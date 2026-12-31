//! Stream diff queries use the merge base and never change the index or worktree.
use super::*;
use mergetray_core::pulls::PullRequestTimelineItem;
use mergetray_core::sessions::SessionState;
use mergetray_core::stream_code::{CodeScope, CodeStaging, DiffLineKind, StreamCode};

#[test]
fn stream_code_scopes_include_commits_staged_unstaged_and_untracked_files() {
    let h = harness();
    let fixture = h.register_clone("code");
    let stream = h.create("Code", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady {
        environment: env, ..
    } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    let path = Path::new(&env.path);
    std::fs::write(path.join("hello.ts"), "const answer = 1;\n").unwrap();
    git(path, &["add", "."]);
    let sha = commit(path, "Add answer");
    // The base branch moves independently. Its change is not part of this stream.
    std::fs::write(fixture.clone.join("upstream.txt"), "upstream\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let _upstream = commit(&fixture.clone, "Upstream work");
    git(path, &["fetch", "-q", "origin"]);
    git(
        path,
        &[
            "update-ref",
            "refs/remotes/origin/main",
            &git_output(&fixture.clone, &["rev-parse", "HEAD"]),
        ],
    );
    std::fs::write(path.join("hello.ts"), "const answer = 2;\n").unwrap();
    git(path, &["add", "hello.ts"]);
    std::fs::write(path.join("hello.ts"), "const answer = 42;\n").unwrap();
    std::fs::write(path.join("new\tfile.ts"), "export const value = 1;\n").unwrap();
    std::fs::write(path.join("binary.bin"), [0, 1, 0, 2]).unwrap();
    let before = git_output(path, &["status", "--porcelain=v1"]);
    let all = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_eq!(all.commits.len(), 1);
    assert!(!all.operation_in_progress);
    assert_eq!(all.commits.first().unwrap().sha, sha);
    assert_eq!(all.uncommitted_files, 3);
    assert_eq!(all.files.len(), 3);
    let file = all.files.iter().find(|f| f.path == "hello.ts").unwrap();
    assert!(file.is_new && file.staging.is_some());
    assert_eq!((file.additions, file.deletions), (1, 0));
    assert!(
        file.hunks
            .iter()
            .flat_map(|h| &h.lines)
            .any(|line| line.kind == DiffLineKind::Addition
                && line.text == "const answer = 42;"
                && line.new_line == Some(1))
    );
    assert!(
        all.files
            .iter()
            .find(|f| f.path == "binary.bin")
            .unwrap()
            .binary
    );
    assert!(all.files.iter().any(|f| f.path == "new\tfile.ts"));
    let dirty = h
        .core
        .stream_code(stream, CodeScope::Uncommitted)
        .unwrap()
        .unwrap();
    let file = dirty.files.iter().find(|f| f.path == "hello.ts").unwrap();
    assert!(!file.is_new);
    assert_eq!((file.additions, file.deletions), (1, 1));
    let committed = h
        .core
        .stream_code(stream, CodeScope::Commit { sha })
        .unwrap()
        .unwrap();
    assert_eq!(committed.files.len(), 1);
    assert!(
        committed
            .files
            .first()
            .unwrap()
            .hunks
            .iter()
            .flat_map(|h| &h.lines)
            .any(|line| line.text == "const answer = 1;")
    );
    assert_eq!(git_output(path, &["status", "--porcelain=v1"]), before);
    assert!(
        h.core
            .stream_code(
                stream,
                CodeScope::Commit {
                    sha: env.base_commit
                }
            )
            .is_err()
    );
}

/// A stream with a worktree, and the clone fixture that keeps it alive.
fn code_stream(h: &Harness, name: &str) -> (StreamId, PathBuf, CloneFixture) {
    let fixture = h.register_clone(name);
    let stream = h.create("Lenses", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    (stream, PathBuf::from(&environment.path), fixture)
}

fn paths(h: &Harness, stream: StreamId, scope: CodeScope) -> Vec<String> {
    let code = h.core.stream_code(stream, scope).unwrap().unwrap();
    let mut paths: Vec<String> = code.files.into_iter().map(|file| file.path).collect();
    paths.sort();
    paths
}

#[test]
fn git_lenses_split_staged_unstaged_committed_and_branch() {
    let h = harness();
    let (stream, path, _fixture) = code_stream(&h, "lenses");
    std::fs::write(path.join("committed.ts"), "one\n").unwrap();
    git(&path, &["add", "."]);
    let _sha = commit(&path, "Add committed");
    std::fs::write(path.join("staged.ts"), "staged\n").unwrap();
    git(&path, &["add", "staged.ts"]);
    std::fs::write(path.join("both.ts"), "staged\n").unwrap();
    git(&path, &["add", "both.ts"]);
    std::fs::write(path.join("both.ts"), "staged then edited\n").unwrap();
    std::fs::write(path.join("untracked.ts"), "new\n").unwrap();

    assert_eq!(
        paths(&h, stream, CodeScope::Staged),
        ["both.ts", "staged.ts"]
    );
    assert_eq!(
        paths(&h, stream, CodeScope::Unstaged),
        ["both.ts", "untracked.ts"]
    );
    assert_eq!(
        paths(&h, stream, CodeScope::Uncommitted),
        ["both.ts", "staged.ts", "untracked.ts"]
    );
    assert_eq!(paths(&h, stream, CodeScope::Committed), ["committed.ts"]);
    assert_eq!(
        paths(&h, stream, CodeScope::Branch),
        ["both.ts", "committed.ts", "staged.ts", "untracked.ts"]
    );
    // Each lens knows the working tree's shape: staged, unstaged, and how many are new.
    let branch = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            branch.staged_files,
            branch.unstaged_files,
            branch.untracked_files
        ),
        (2, 2, 1)
    );
    let commit = branch.commits.first().unwrap();
    assert_eq!(commit.title, "Add committed");
    assert!(!commit.author.is_empty());
    assert!(commit.committed_at.as_millis() > 0);
    // Each uncommitted file says whether it's staged, unstaged, or partly staged.
    let staging = |path: &str| {
        branch
            .files
            .iter()
            .find(|file| file.path == path)
            .unwrap()
            .staging
    };
    assert_eq!(staging("committed.ts"), None);
    assert_eq!(staging("staged.ts"), Some(CodeStaging::Staged));
    assert_eq!(staging("both.ts"), Some(CodeStaging::Partly));
    assert_eq!(staging("untracked.ts"), Some(CodeStaging::Unstaged));
    // The staged half of both.ts is in Staged; its edit since is in Unstaged.
    let staged = h
        .core
        .stream_code(stream, CodeScope::Staged)
        .unwrap()
        .unwrap();
    let both = staged
        .files
        .iter()
        .find(|file| file.path == "both.ts")
        .unwrap();
    assert!(
        both.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .any(|line| line.text == "staged")
    );
    // Opposing index and worktree changes can cancel against HEAD, but still count as dirty.
    std::fs::write(path.join("committed.ts"), "staged edit\n").unwrap();
    git(&path, &["add", "committed.ts"]);
    std::fs::write(path.join("committed.ts"), "one\n").unwrap();
    let staged = h
        .core
        .stream_code(stream, CodeScope::Staged)
        .unwrap()
        .unwrap();
    let restored = staged
        .files
        .iter()
        .find(|file| file.path == "committed.ts")
        .unwrap();
    assert_eq!(restored.staging, Some(CodeStaging::Partly));
    assert_eq!(staged.uncommitted_files, 4);
}

#[test]
fn last_turn_shows_what_the_model_changed_most_recently() {
    let h = harness();
    let (stream, path, _fixture) = code_stream(&h, "last-turn");
    assert!(paths(&h, stream, CodeScope::LastTurn).is_empty());

    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    std::fs::write(path.join("turn.ts"), "export const made = true;\n").unwrap();
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _done = h.wait_for_state(session.id, SessionState::Interrupted);
    // Your own edit after the turn isn't the model's.
    std::fs::write(path.join("mine.ts"), "by hand\n").unwrap();

    let code = h
        .core
        .stream_code(stream, CodeScope::LastTurn)
        .unwrap()
        .unwrap();
    assert_eq!(
        code.files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["turn.ts"]
    );
    let file = code.files.first().unwrap();
    assert!(file.is_new);
    assert!(
        file.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .any(|line| line.text == "export const made = true;")
    );
    let turn = code.last_turn.unwrap();
    assert_eq!(turn.session_id, session.id);
    assert_eq!(turn.prompt, "hang");

    // A later turn that changed nothing doesn't hide the last one that did.
    let _sent = h.follow_up(session.id, "reply nothing to change").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(paths(&h, stream, CodeScope::LastTurn), ["turn.ts"]);
}

#[test]
fn conflicts_have_readable_worktree_diffs_and_are_identified_in_each_git_lens() {
    let h = harness();
    let (stream, path, _fixture) = code_stream(&h, "conflicts");
    std::fs::write(path.join("conflict.ts"), "base\n").unwrap();
    std::fs::write(path.join("normal.ts"), "normal\n").unwrap();
    git(&path, &["add", "."]);
    let _base = commit(&path, "Base");
    git(&path, &["checkout", "-qb", "side"]);
    std::fs::write(path.join("conflict.ts"), "theirs\n").unwrap();
    git(&path, &["add", "conflict.ts"]);
    let _side = commit(&path, "Side");
    git(&path, &["checkout", "-q", "-"]);
    std::fs::write(path.join("conflict.ts"), "ours\n").unwrap();
    git(&path, &["add", "conflict.ts"]);
    let _ours = commit(&path, "Ours");
    let merge = git_command(&path, &["merge", "side"]);
    assert!(!merge.status.success());
    std::fs::write(path.join("normal.ts"), "normal edited\n").unwrap();
    for scope in [
        CodeScope::Unstaged,
        CodeScope::Branch,
        CodeScope::Uncommitted,
        CodeScope::Staged,
    ] {
        let staged = matches!(scope, CodeScope::Staged);
        let code = h.core.stream_code(stream, scope).unwrap().unwrap();
        assert!(code.operation_in_progress);
        let file = code
            .files
            .iter()
            .find(|file| file.path == "conflict.ts")
            .unwrap();
        if !staged {
            assert!(
                file.hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .any(|line| line.text == "=======",)
            );
            let normal = code
                .files
                .iter()
                .find(|file| file.path == "normal.ts")
                .unwrap();
            assert!(
                normal
                    .hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .any(|line| line.text == "normal edited")
            );
        }
        assert_eq!(
            serde_json::to_value(file).unwrap().get("conflicted"),
            Some(&serde_json::json!(true))
        );
    }
}

#[test]
fn remote_base_ref_prefers_origin_tracking_ref_over_shadowing_local_branch() {
    let h = harness();
    let dir = make_repo(Some("https://gitlab.com/acme/shadowed-base.git"), true);
    let stale_commit = git_output(dir.path(), &["rev-parse", "HEAD"]);
    // Create a local branch literally named `origin/main` at the older commit.
    git(dir.path(), &["branch", "origin/main", &stale_commit]);
    // Advance `main` and `refs/remotes/origin/main` to a newer upstream commit.
    std::fs::write(dir.path().join("upstream.txt"), "upstream\n").unwrap();
    git(dir.path(), &["add", "upstream.txt"]);
    let remote_tip = commit(dir.path(), "Upstream commit");
    git(
        dir.path(),
        &["update-ref", "refs/remotes/origin/main", &remote_tip],
    );
    git(dir.path(), &["checkout", "-q", "-b", "working"]);
    git(dir.path(), &["branch", "-D", "main"]);

    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&dir),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    let stream = h.create("Shadowed base", Some(repository.id), None);
    let (environment, _) = h.ensure(stream).unwrap();
    assert_eq!(environment.base_ref, "origin/main");
    assert_eq!(environment.base_commit, remote_tip);

    let worktree = Path::new(&environment.path);
    std::fs::write(worktree.join("feature.ts"), "export const ok = true;\n").unwrap();
    git(worktree, &["add", "feature.ts"]);
    let stream_commit = commit(worktree, "Stream commit");

    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_eq!(code.base_branch, "origin/main");
    assert_eq!(code.base_commit, remote_tip);
    assert_eq!(code.commits.len(), 1);
    assert_eq!(code.commits.first().unwrap().sha, stream_commit);
    assert_eq!(paths(&h, stream, CodeScope::Branch), ["feature.ts"]);
}

#[test]
fn base_branch_merge_in_progress_excludes_unrelated_upstream_files_from_branch_lens() {
    let h = harness();
    let fixture = h.register_clone("merge-branch-lens");
    // Seed a shared file on main before branching so both sides can conflict on it.
    std::fs::write(fixture.clone.join("shared.ts"), "export const v = 0;\n").unwrap();
    git(&fixture.clone, &["add", "shared.ts"]);
    let base_sha = commit(&fixture.clone, "Seed shared");
    git(&fixture.clone, &["push", "-q", "origin", "main"]);

    let stream = h.create("Merge lens", Some(fixture.repository), None);
    let (env, _) = h.ensure(stream).unwrap();
    assert_eq!(env.base_commit, base_sha);
    let path = Path::new(&env.path);

    // Our branch edits shared.ts and adds ours.ts.
    std::fs::write(path.join("shared.ts"), "export const v = 1;\n").unwrap();
    std::fs::write(path.join("ours.ts"), "export const mine = true;\n").unwrap();
    git(path, &["add", "."]);
    let our_commit = commit(path, "Our changes");

    // Upstream advances with an unrelated file and a conflicting change to shared.ts.
    std::fs::write(
        fixture.clone.join("upstream_only.ts"),
        "export const unrelated = true;\n",
    )
    .unwrap();
    std::fs::write(fixture.clone.join("shared.ts"), "export const v = 2;\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let upstream_tip = commit(&fixture.clone, "Upstream changes");
    git(
        path,
        &["update-ref", "refs/remotes/origin/main", &upstream_tip],
    );

    // Merge origin/main: hits conflict in shared.ts, cleanly stages upstream_only.ts.
    let merge = git_command(path, &["merge", "origin/main"]);
    assert!(!merge.status.success());

    let branch = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(branch.operation_in_progress);
    assert_eq!(branch.base_commit, base_sha);
    assert_eq!(branch.commits.len(), 1);
    assert_eq!(branch.commits.first().unwrap().sha, our_commit);
    let branch_paths: Vec<&str> = branch.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(branch_paths, ["ours.ts", "shared.ts"]);
    assert!(
        branch
            .files
            .iter()
            .find(|f| f.path == "shared.ts")
            .unwrap()
            .conflicted
    );

    // Committed lens during the merge still reflects our commits against the pre-merge base.
    let committed = h
        .core
        .stream_code(stream, CodeScope::Committed)
        .unwrap()
        .unwrap();
    assert!(committed.operation_in_progress);
    let committed_paths: Vec<&str> = committed.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(committed_paths, ["ours.ts", "shared.ts"]);

    // After resolving and staging shared.ts (before committing the merge),
    // operation_in_progress remains true and unrelated upstream files stay excluded.
    std::fs::write(path.join("shared.ts"), "export const v = 3;\n").unwrap();
    git(path, &["add", "shared.ts"]);
    let staged_merge = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(staged_merge.operation_in_progress);
    let staged_paths: Vec<&str> = staged_merge.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(staged_paths, ["ours.ts", "shared.ts"]);
    assert!(
        !staged_merge
            .files
            .iter()
            .find(|f| f.path == "shared.ts")
            .unwrap()
            .conflicted
    );

    // Completing the merge clears operation_in_progress and advances base_commit.
    git(path, &["commit", "--no-edit"]);
    let finished = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(!finished.operation_in_progress);
    assert_eq!(finished.base_commit, upstream_tip);
    let finished_paths: Vec<&str> = finished.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(finished_paths, ["ours.ts", "shared.ts"]);
}

/// How a test plays GitHub merging the stream's branch into `main` in the clone.
#[derive(Clone, Copy)]
enum GitHubMerge {
    MergeCommit,
    /// A merge commit whose sha the pull request's timeline doesn't give, so
    /// it's found by walking the base branch.
    MergeCommitUntracked,
    Squash,
    Rebase,
}

/// A stream whose branch merged `main` in midway (as when fixing conflicts),
/// then merged on GitHub with `method`. Returns the Branch lens and the merge
/// commit.
fn merged_on_github(name: &str, method: GitHubMerge) -> (StreamCode, String) {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, name);
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let feature = commit(&path, "Add feature");
    // Main moves on, and the branch takes it in before merging.
    std::fs::write(fixture.clone.join("upstream.txt"), "upstream\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let _upstream = commit(&fixture.clone, "Upstream work");
    git(&path, &["merge", "-q", "--no-edit", "main"]);
    let pull = h.open_pr(stream, "Feature").unwrap();
    let branch = git_output(&path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    match method {
        GitHubMerge::MergeCommit | GitHubMerge::MergeCommitUntracked => git(
            &fixture.clone,
            &["merge", "-q", "--no-ff", "-m", "Merge feature", &branch],
        ),
        GitHubMerge::Squash => {
            git(&fixture.clone, &["merge", "-q", "--squash", &branch]);
            let _squashed = commit(&fixture.clone, "Feature (#1)");
        }
        GitHubMerge::Rebase => git(&fixture.clone, &["cherry-pick", &feature]),
    }
    // Later work on main stays out of the stream's diff too.
    std::fs::write(fixture.clone.join("later.txt"), "later\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let merge_commit = git_output(&fixture.clone, &["rev-parse", "HEAD"]);
    let _later = commit(&fixture.clone, "Later work");
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let short = merge_commit.get(..7).unwrap().to_owned();
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.state = PullRequestState::Merged;
        pr.head_sha = head;
        pr.timeline.push(PullRequestTimelineItem {
            kind: TimelineKind::Merged,
            text: "merged".to_owned(),
            occurred_at: "2026-12-30T00:00:00Z".to_owned(),
            sha: (!matches!(method, GitHubMerge::MergeCommitUntracked)).then_some(short),
            ..PullRequestTimelineItem::default()
        });
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    drop(fixture);
    (code, merge_commit)
}

fn assert_shows_merged_work(code: &StreamCode, merge_commit: &str) {
    let paths: Vec<&str> = code.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["feature.txt"]);
    let merged = code.merged.as_ref().unwrap();
    assert_eq!(merged.into, "main");
    let sha = merged.commit.as_deref().unwrap();
    assert!(merge_commit.starts_with(sha), "{sha} vs {merge_commit}");
}

#[test]
fn merged_stream_with_merge_commit_shows_its_work_against_the_pre_merge_base() {
    let (code, merge_commit) = merged_on_github("merge-commit", GitHubMerge::MergeCommit);
    assert_shows_merged_work(&code, &merge_commit);
}

#[test]
fn merged_stream_with_untracked_merge_commit_finds_it_on_the_base_branch() {
    let (code, merge_commit) =
        merged_on_github("merge-commit-untracked", GitHubMerge::MergeCommitUntracked);
    assert_shows_merged_work(&code, &merge_commit);
}

#[test]
fn commits_after_a_merge_commit_merge_read_as_an_open_stream() {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, "merged-then-more");
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let _feature = commit(&path, "Add feature");
    let merged_head = git_output(&path, &["rev-parse", "HEAD"]);
    let pull = h.open_pr(stream, "Feature").unwrap();
    let branch = git_output(&path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(
        &fixture.clone,
        &["merge", "-q", "--no-ff", "-m", "Merge feature", &branch],
    );
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.state = PullRequestState::Merged;
        pr.head_sha = merged_head;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    // Work goes on on the branch after it merged.
    std::fs::write(path.join("follow-up.txt"), "follow-up\n").unwrap();
    git(&path, &["add", "."]);
    let _follow_up = commit(&path, "Follow up");
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(code.merged.is_none());
    let paths: Vec<&str> = code.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["follow-up.txt"]);
}

#[test]
fn local_merge_without_a_record_or_pull_request_falls_back_to_where_the_stream_started() {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, "local-unrecorded");
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let _feature = commit(&path, "Add feature");
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    // Merged into main before merges were recorded: no record, no pull request.
    git(&fixture.clone, &["merge", "-q", "--ff-only", &head]);
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_shows_merged_work(&code, &head);
}

/// A stream whose work a tool committed without a `commit:` reflog entry
/// (`commit-tree` and `update-ref`), merged into main by fast-forward with no
/// record or pull request. Returns the stream, the merged head, and the clone.
fn merged_by_a_tool(h: &Harness, name: &str) -> (StreamId, String, CloneFixture) {
    let (stream, path, fixture) = code_stream(h, name);
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let tree = git_output(&path, &["write-tree"]);
    let head = git_output(
        &path,
        &["commit-tree", &tree, "-p", "HEAD", "-m", "Add feature"],
    );
    let branch = git_output(&path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(
        &path,
        &["update-ref", &format!("refs/heads/{branch}"), &head],
    );
    git(&fixture.clone, &["merge", "-q", "--ff-only", &head]);
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    // Closing retires a worktree that loses nothing; uncommitted work keeps it.
    std::fs::write(path.join("scratch.txt"), "scratch\n").unwrap();
    (stream, head, fixture)
}

fn branch_paths(code: &StreamCode) -> Vec<&str> {
    let mut paths: Vec<&str> = code.files.iter().map(|file| file.path.as_str()).collect();
    paths.sort_unstable();
    paths
}

#[test]
fn tool_made_local_merge_of_a_stream_closed_as_done_shows_its_work() {
    let h = harness();
    let (stream, head, _fixture) = merged_by_a_tool(&h, "tool-merged-done");
    let open = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    // Nothing on the branch says it committed, so until it's done it reads as open.
    assert!(open.merged.is_none());
    assert_eq!(branch_paths(&open), ["scratch.txt"]);
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_eq!(branch_paths(&code), ["feature.txt", "scratch.txt"]);
    let merged = code.merged.unwrap();
    assert_eq!(merged.into, "main");
    assert_eq!(merged.commit.as_deref(), Some(head.as_str()));
}

#[test]
fn tool_made_local_merge_of_a_cancelled_stream_reads_as_open() {
    let h = harness();
    let (stream, _head, _fixture) = merged_by_a_tool(&h, "tool-merged-cancelled");
    let _cancelled = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Cancelled,
        })
        .unwrap();
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(code.merged.is_none());
    assert_eq!(branch_paths(&code), ["scratch.txt"]);
}

#[test]
fn branch_with_no_commits_caught_up_with_a_newer_main_stays_open() {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, "caught-up");
    std::fs::write(fixture.clone.join("upstream.txt"), "upstream\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let _upstream = commit(&fixture.clone, "Upstream work");
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    // As an agent pulling main before starting work.
    git(&path, &["merge", "-q", "--ff-only", "origin/main"]);
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(code.merged.is_none());
    assert!(code.files.is_empty());
}

#[test]
fn open_stream_whose_base_branch_moved_on_has_no_merge_line() {
    let h = harness();
    let (stream, _path, fixture) = code_stream(&h, "open-behind");
    // No commits of its own: main moving on doesn't make it merged.
    std::fs::write(fixture.clone.join("upstream.txt"), "upstream\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let _upstream = commit(&fixture.clone, "Upstream work");
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(code.merged.is_none());
    assert!(code.files.is_empty());
}

#[test]
fn merged_stream_with_squash_shows_its_work() {
    let (code, merge_commit) = merged_on_github("squash", GitHubMerge::Squash);
    assert_shows_merged_work(&code, &merge_commit);
}

#[test]
fn merged_stream_with_rebase_shows_its_work() {
    let (code, merge_commit) = merged_on_github("rebase", GitHubMerge::Rebase);
    assert_shows_merged_work(&code, &merge_commit);
}

#[test]
fn open_stream_has_no_merge_line() {
    let h = harness();
    let (stream, path, _fixture) = code_stream(&h, "open");
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let _feature = commit(&path, "Add feature");
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert!(code.merged.is_none());
    assert_eq!(code.files.len(), 1);
}

#[test]
fn fast_forward_merge_shows_its_work_against_the_recorded_base() {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, "fast-forward");
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let _feature = commit(&path, "Add feature");
    // Main moves on, and the branch takes it in before merging.
    std::fs::write(fixture.clone.join("upstream.txt"), "upstream\n").unwrap();
    git(&fixture.clone, &["add", "."]);
    let _upstream = commit(&fixture.clone, "Upstream work");
    git(&path, &["merge", "-q", "--no-edit", "main"]);
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    let branch = git_output(&path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    // The local merge reads main before moving it, then records the merge.
    let before = git_output(&fixture.clone, &["rev-parse", "main"]);
    git(&fixture.clone, &["merge", "-q", "--ff-only", &branch]);
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    h.core
        .record_stream_merge_for_tests(stream, &head, &before, &head, "main")
        .unwrap();
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_shows_merged_work(&code, &head);
}

#[test]
fn fast_forward_merge_without_a_record_falls_back_to_where_the_stream_started() {
    let h = harness();
    let (stream, path, fixture) = code_stream(&h, "fast-forward-unrecorded");
    std::fs::write(path.join("feature.txt"), "feature\n").unwrap();
    git(&path, &["add", "."]);
    let _feature = commit(&path, "Add feature");
    let pull = h.open_pr(stream, "Feature").unwrap();
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    // Someone pushed the branch straight to main: GitHub calls it merged.
    git(&fixture.clone, &["merge", "-q", "--ff-only", &head]);
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.state = PullRequestState::Merged;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    let paths: Vec<&str> = code.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["feature.txt"]);
    assert_eq!(code.merged.unwrap().into, "main");
}
