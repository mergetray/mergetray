//! Merging a stream into the main branch of a repository with no GitHub
//! remote: a person's action over the main checkout, refused with a plain
//! reason whenever it couldn't finish cleanly.
use super::*;
use mergetray_core::readiness::{CallToAction, RuleId};
use mergetray_core::sessions::SessionState;

struct Local {
    h: Harness,
    stream: StreamId,
    /// The repository's main checkout.
    main: PathBuf,
    /// The stream's worktree.
    worktree: PathBuf,
    _dir: TempDir,
}

fn local(title: &str) -> Local {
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
    let stream = h.create(title, Some(repository.id), None);
    let (environment, _) = h.ensure(stream).unwrap();
    Local {
        h,
        stream,
        main: dir.path().to_path_buf(),
        worktree: PathBuf::from(environment.path),
        _dir: dir,
    }
}

impl Local {
    fn commit_in_worktree(&self, file: &str, text: &str) -> String {
        std::fs::write(self.worktree.join(file), text).unwrap();
        git(&self.worktree, &["add", file]);
        git(
            &self.worktree,
            &["commit", "-q", "-m", &format!("Change {file}")],
        );
        git_output(&self.worktree, &["rev-parse", "HEAD"])
    }

    fn commit_on_main(&self, file: &str, text: &str) -> String {
        std::fs::write(self.main.join(file), text).unwrap();
        git(&self.main, &["add", file]);
        git(
            &self.main,
            &["commit", "-q", "-m", &format!("Main changes {file}")],
        );
        git_output(&self.main, &["rev-parse", "HEAD"])
    }

    fn merge(&self) -> Result<ActionOutcome, CoreError> {
        self.h.dispatch(Action::MergeIntoBase {
            stream_id: self.stream,
        })
    }

    fn refused(&self) -> String {
        let main = git_output(&self.main, &["rev-parse", "HEAD"]);
        let error = self.merge().unwrap_err().to_string();
        // A refusal leaves the main checkout exactly as it was.
        assert_eq!(git_output(&self.main, &["rev-parse", "HEAD"]), main);
        assert!(!self.main.join(".git/MERGE_HEAD").exists());
        error
    }

    fn readiness(&self) -> mergetray_core::readiness::Readiness {
        let _probed = self
            .h
            .core
            .inspect_environment_and_probe(self.stream)
            .unwrap();
        self.h.detail(self.stream).summary.readiness
    }
}

#[test]
fn a_person_fast_forwards_main_to_the_streams_commits() {
    let l = local("Add idea");
    let head = l.commit_in_worktree("idea.txt", "draft\n");
    let ready = l.readiness();
    // Review first; the merge button is there either way once it's reviewed.
    assert_eq!(ready.rule, RuleId::LocalReviewAvailable);

    let outcome = l.merge().unwrap();
    let ActionOutcome::MergedIntoBase {
        into,
        sha,
        fast_forward,
        ..
    } = outcome
    else {
        panic!("unexpected outcome {outcome:?}");
    };
    assert_eq!((into.as_str(), fast_forward), ("main", true));
    assert_eq!(sha, head);
    assert_eq!(git_output(&l.main, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        std::fs::read_to_string(l.main.join("idea.txt")).unwrap(),
        "draft\n"
    );
    assert!(l.h.detail(l.stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::MergedLocally { into, sha: merged, .. } if into == "main" && *merged == head
    )));
    let log = l.h.log("merge_into_base");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[0].actor, ActorKind::Human);

    // Merged, like a merged pull request: nothing left but to archive it.
    let merged = l.readiness();
    assert_eq!(merged.rule, RuleId::LocalMerged);
    assert_eq!(merged.next_action, "Merged into main: archive the stream");
    assert!(merged.buttons().iter().any(|button| matches!(
        button,
        CallToAction::RunAction { name, action }
            if name == "Archive" && matches!(**action, Action::SetAttention { .. })
    )));
}

#[test]
fn a_person_merges_with_a_merge_commit_when_main_has_moved_on() {
    let l = local("Add idea");
    let head = l.commit_in_worktree("idea.txt", "draft\n");
    let moved = l.commit_on_main("other.txt", "elsewhere\n");

    let ActionOutcome::MergedIntoBase {
        sha, fast_forward, ..
    } = l.merge().unwrap()
    else {
        panic!("expected a merge");
    };
    assert!(!fast_forward);
    assert_eq!(git_output(&l.main, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        git_output(&l.main, &["rev-list", "--parents", "-n", "1", "HEAD"]),
        format!("{sha} {moved} {head}")
    );
    assert!(l.main.join("idea.txt").exists() && l.main.join("other.txt").exists());
    assert_eq!(
        git_output(&l.main, &["status", "--porcelain"]),
        "",
        "the main checkout is left clean"
    );
}

#[test]
fn only_a_person_can_merge_locally() {
    let l = local("Add idea");
    let _head = l.commit_in_worktree("idea.txt", "draft\n");
    let (session, _) = l.h.start_session(l.stream, "reply hello").unwrap();
    for actor in [
        Actor::Agent {
            session_id: session.id,
        },
        Actor::Automation,
    ] {
        assert!(
            l.h.core
                .dispatch(
                    actor,
                    Action::MergeIntoBase {
                        stream_id: l.stream,
                    },
                )
                .is_err(),
            "{actor:?}"
        );
    }
    assert!(!l.main.join("idea.txt").exists());
}

#[test]
fn merging_locally_refuses_with_a_plain_reason() {
    let l = local("Add idea");
    let _readme = l.commit_on_main("README.md", "readme\n");
    // Only uncommitted work: committing it is the way forward.
    std::fs::write(l.worktree.join("draft.txt"), "draft\n").unwrap();
    assert_eq!(
        l.refused(),
        "Commit or discard the stream's uncommitted changes before merging."
    );
    std::fs::remove_file(l.worktree.join("draft.txt")).unwrap();
    assert_eq!(
        l.refused(),
        "Nothing to merge: this stream has no commits that aren't on main."
    );

    let _head = l.commit_in_worktree("idea.txt", "draft\n");
    std::fs::write(l.worktree.join("idea.txt"), "more\n").unwrap();
    assert_eq!(
        l.refused(),
        "Commit or discard the stream's uncommitted changes before merging."
    );
    git(&l.worktree, &["checkout", "--", "idea.txt"]);

    std::fs::write(l.main.join("README.md"), "edited on main\n").unwrap();
    assert_eq!(
        l.refused(),
        "The main checkout has uncommitted changes. Commit or discard them before merging into main."
    );
    git(&l.main, &["checkout", "--", "."]);
    // Untracked files there are fine unless the merge would overwrite them.
    std::fs::write(l.main.join("scratch.txt"), "notes\n").unwrap();

    git(&l.main, &["checkout", "-q", "-b", "elsewhere"]);
    assert_eq!(
        l.refused(),
        "The main checkout is on elsewhere, not main. Switch it to main before merging."
    );
    git(&l.main, &["checkout", "-q", "--detach"]);
    assert_eq!(
        l.refused(),
        "The main checkout isn't on a branch. Switch it to main before merging."
    );
    git(&l.main, &["checkout", "-q", "main"]);

    // An untracked file the merge would write over.
    std::fs::write(l.main.join("idea.txt"), "my own notes\n").unwrap();
    assert_eq!(
        l.refused(),
        "The main checkout has untracked files the merge would overwrite: idea.txt. Move or delete them before merging into main."
    );
    assert_eq!(
        std::fs::read_to_string(l.main.join("idea.txt")).unwrap(),
        "my own notes\n"
    );
    std::fs::remove_file(l.main.join("idea.txt")).unwrap();

    let _main = l.commit_on_main("idea.txt", "a different idea\n");
    assert_eq!(
        l.refused(),
        "This stream's branch conflicts with main in idea.txt. Merge main into the stream and resolve the conflicts first."
    );

    let failed = l.h.log("merge_into_base");
    assert_eq!(failed.len(), 8, "{failed:?}");
    assert!(
        failed
            .iter()
            .all(|record| record.status == ActionStatus::Failed)
    );
    assert!(
        !l.h.detail(l.stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::MergedLocally { .. }))
    );
}

#[test]
fn new_work_after_merging_locally_is_work_to_merge_again() {
    let l = local("Add idea");
    let _head = l.commit_in_worktree("idea.txt", "draft\n");
    let _merged = l.merge().unwrap();
    assert_eq!(l.readiness().rule, RuleId::LocalMerged);

    // A follow-up edit, not committed yet.
    std::fs::write(l.worktree.join("idea.txt"), "fixed\n").unwrap();
    let dirty = l.readiness();
    assert_eq!(
        (dirty.rule, dirty.next_action.as_str()),
        (
            RuleId::LocalReviewAvailable,
            "Review changes before committing"
        )
    );

    // Committed: it's ready to merge again, and merges.
    let fix = l.commit_in_worktree("idea.txt", "fixed\n");
    let committed = l.readiness();
    assert_eq!(
        (committed.rule, committed.next_action.as_str()),
        (
            RuleId::LocalReviewAvailable,
            "Review changes before merging"
        )
    );
    let ActionOutcome::MergedIntoBase { sha, .. } = l.merge().unwrap() else {
        panic!("expected a merge");
    };
    assert_eq!(sha, fix);
    assert_eq!(l.readiness().rule, RuleId::LocalMerged);
}

#[test]
fn merging_locally_waits_for_an_agent_in_the_main_checkout() {
    let l = local("Add idea");
    let _head = l.commit_in_worktree("idea.txt", "draft\n");
    let repository = l.h.detail(l.stream).summary.stream.repository_id;
    let other = l.h.create("On main", repository, None);
    let _local =
        l.h.dispatch(Action::UseLocalCheckout { stream_id: other })
            .unwrap();
    let (session, _) = l.h.start_session(other, "hang").unwrap();
    let _working = l.h.wait_for_state(session.id, SessionState::Working);
    let error = l.refused();
    assert!(
        error.contains(
            "is working in the main checkout. Wait for it or interrupt it before merging."
        ),
        "{error}"
    );
    let _interrupted =
        l.h.dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
}

#[test]
fn a_github_repository_merges_through_its_pull_request() {
    let h = harness();
    let fixture = h.register_clone("github-merge");
    let stream = h.create("On GitHub", Some(fixture.repository), None);
    let (environment, _) = h.ensure(stream).unwrap();
    let worktree = PathBuf::from(environment.path);
    std::fs::write(worktree.join("idea.txt"), "draft\n").unwrap();
    git(&worktree, &["add", "idea.txt"]);
    git(&worktree, &["commit", "-q", "-m", "Add idea"]);
    assert_eq!(
        h.dispatch(Action::MergeIntoBase { stream_id: stream })
            .unwrap_err()
            .to_string(),
        "This repository is on GitHub. Merge its pull request instead."
    );
}

fn commit_and_merge(l: &Local, paths: &[&str]) -> Result<ActionOutcome, CoreError> {
    l.h.dispatch(Action::CommitAndMergeIntoBase {
        stream_id: l.stream,
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        title: "Add idea".to_owned(),
        body: String::new(),
    })
}

#[test]
fn a_person_commits_and_merges_in_one_step() {
    let l = local("Add idea");
    std::fs::write(l.worktree.join("idea.txt"), "draft\n").unwrap();

    let ActionOutcome::MergedIntoBase { into, sha, .. } =
        commit_and_merge(&l, &["idea.txt"]).unwrap()
    else {
        panic!("expected a merge");
    };
    assert_eq!(into, "main");
    assert_eq!(git_output(&l.worktree, &["status", "--porcelain"]), "");
    assert_eq!(
        git_output(&l.worktree, &["log", "-1", "--format=%s"]),
        "Add idea"
    );
    assert_eq!(git_output(&l.main, &["rev-parse", "HEAD"]), sha);
    assert_eq!(
        std::fs::read_to_string(l.main.join("idea.txt")).unwrap(),
        "draft\n"
    );
    let events = l.h.detail(l.stream).events;
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ChangesCommitted { title, .. } if title == "Add idea"
    )));
    assert!(
        events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::MergedLocally { .. }))
    );
    let log = l.h.log("commit_and_merge_into_base");
    assert_eq!(
        (log.len(), log[0].status, log[0].actor),
        (1, ActionStatus::Succeeded, ActorKind::Human)
    );
    assert_eq!(l.readiness().rule, RuleId::LocalMerged);
}

#[test]
fn commit_and_merge_refuses_before_committing_when_it_could_not_merge() {
    let l = local("Add idea");
    let _readme = l.commit_on_main("README.md", "readme\n");
    std::fs::write(l.worktree.join("idea.txt"), "draft\n").unwrap();
    let head = git_output(&l.worktree, &["rev-parse", "HEAD"]);
    let unchanged = |l: &Local| {
        assert_eq!(git_output(&l.worktree, &["rev-parse", "HEAD"]), head);
        assert!(!l.main.join("idea.txt").exists());
    };

    // Leaving files out would leave the stream with changes to merge later.
    std::fs::write(l.worktree.join("notes.md"), "scratch\n").unwrap();
    assert_eq!(
        commit_and_merge(&l, &["idea.txt"]).unwrap_err().to_string(),
        "Commit and merge commits every change. Include notes.md, or commit some files first."
    );
    unchanged(&l);
    std::fs::remove_file(l.worktree.join("notes.md")).unwrap();

    git(&l.main, &["checkout", "-q", "-b", "elsewhere"]);
    assert_eq!(
        commit_and_merge(&l, &["idea.txt"]).unwrap_err().to_string(),
        "The main checkout is on elsewhere, not main. Switch it to main before merging."
    );
    unchanged(&l);
    git(&l.main, &["checkout", "-q", "main"]);

    std::fs::write(l.main.join("README.md"), "edited on main\n").unwrap();
    assert_eq!(
        commit_and_merge(&l, &["idea.txt"]).unwrap_err().to_string(),
        "The main checkout has uncommitted changes. Commit or discard them before merging into main."
    );
    unchanged(&l);
    git(&l.main, &["checkout", "--", "."]);

    // A conflict only shows once it's committed: the commit stays, unmerged.
    let _main = l.commit_on_main("idea.txt", "a different idea\n");
    assert_eq!(
        commit_and_merge(&l, &["idea.txt"]).unwrap_err().to_string(),
        "Committed your changes, but didn't merge them. This stream's branch conflicts with main in idea.txt. Merge main into the stream and resolve the conflicts first."
    );
    assert_eq!(git_output(&l.worktree, &["status", "--porcelain"]), "");
    let committed = git_output(&l.worktree, &["rev-parse", "HEAD"]);
    assert_ne!(committed, head);
    let events = l.h.detail(l.stream).events;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::MergedLocally { .. }))
    );
    // The commit that stayed is recorded, though the action failed.
    let recorded: Vec<_> = events
        .iter()
        .filter_map(|event| match &event.payload {
            EventPayload::ChangesCommitted { sha, files, .. } => Some((sha.clone(), *files)),
            _ => None,
        })
        .collect();
    assert_eq!(recorded, [(committed, 1)]);
    let log = l.h.log("commit_and_merge_into_base");
    assert_eq!(
        log.last().map(|record| record.status),
        Some(ActionStatus::Failed)
    );
}

#[test]
fn only_a_person_can_commit_and_merge() {
    let l = local("Add idea");
    std::fs::write(l.worktree.join("idea.txt"), "draft\n").unwrap();
    let (session, _) = l.h.start_session(l.stream, "reply hello").unwrap();
    let action = || Action::CommitAndMergeIntoBase {
        stream_id: l.stream,
        paths: vec!["idea.txt".to_owned()],
        title: "Add idea".to_owned(),
        body: String::new(),
    };
    for actor in [
        Actor::Agent {
            session_id: session.id,
        },
        Actor::Automation,
    ] {
        assert!(l.h.core.dispatch(actor, action()).is_err(), "{actor:?}");
    }
    assert_eq!(
        git_output(&l.worktree, &["status", "--porcelain"]),
        "?? idea.txt"
    );
}

#[test]
fn merging_locally_refuses_when_worktree_is_on_a_different_branch_or_detached() {
    let l = local("Add idea");
    let stream_branch = git_output(&l.worktree, &["branch", "--show-current"]);
    let _committed = l.commit_in_worktree("idea.txt", "draft\n");
    let main_head = git_output(&l.main, &["rev-parse", "HEAD"]);

    // Switch the stream's worktree to another branch with uncommitted work.
    git(&l.worktree, &["checkout", "-q", "-b", "other-branch"]);
    std::fs::write(l.worktree.join("extra.txt"), "wrong branch\n").unwrap();
    let other_head = git_output(&l.worktree, &["rev-parse", "HEAD"]);

    let commit_and_merge_error = commit_and_merge(&l, &["extra.txt"])
        .unwrap_err()
        .to_string();
    assert_eq!(
        commit_and_merge_error,
        "The worktree is on a different branch. Restore the stream's branch first."
    );
    assert_eq!(
        git_output(&l.worktree, &["rev-parse", "HEAD"]),
        other_head,
        "must not commit onto the other branch"
    );
    assert_eq!(
        git_output(&l.worktree, &["status", "--porcelain"]),
        "?? extra.txt"
    );
    assert_eq!(git_output(&l.main, &["rev-parse", "HEAD"]), main_head);

    std::fs::remove_file(l.worktree.join("extra.txt")).unwrap();
    assert_eq!(
        l.refused(),
        "The worktree is on a different branch. Restore the stream's branch first."
    );

    // Detached HEAD is refused the same way.
    git(&l.worktree, &["checkout", "-q", "--detach"]);
    assert_eq!(
        l.refused(),
        "The worktree is on a different branch. Restore the stream's branch first."
    );

    let events = l.h.detail(l.stream).events;
    assert!(
        !events.iter().any(|event| matches!(
            event.payload,
            EventPayload::ChangesCommitted { .. } | EventPayload::MergedLocally { .. }
        )),
        "refused merges must record neither a commit nor a merge"
    );
    assert_eq!(
        l.h.log("commit_and_merge_into_base")
            .last()
            .map(|record| record.status),
        Some(ActionStatus::Failed)
    );

    // Restoring the stream's branch lets the merge proceed.
    git(&l.worktree, &["checkout", "-q", &stream_branch]);
    let _merged = l.merge().unwrap();
    assert!(l.main.join("idea.txt").exists());
}
