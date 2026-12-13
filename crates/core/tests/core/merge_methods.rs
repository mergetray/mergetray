//! Merging with one of the repository's allowed methods, and remembering the
//! one you picked for that repository.

use mergetray_core::pulls::MergeMethods;

use super::*;

/// Opens a pull request GitHub would merge, on a new stream.
fn mergeable(h: &Harness, repository: RepositoryId, title: &str) -> (StreamId, u32) {
    let stream = h.create(title, Some(repository), None);
    let pr = h.open_pr(stream, title).unwrap();
    let number = pr.snapshot.number;
    h.github.update_pull_request(number, |pr| {
        "clean".clone_into(&mut pr.merge_state);
        pr.review_decision = Some(ReviewDecision::Approved);
        pr.approved_by = vec!["mona".to_owned()];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    (stream, number)
}

#[test]
fn merging_uses_an_allowed_method_and_remembers_the_one_picked() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    *h.github.merge_methods.lock().unwrap() = Some(vec![MergeMethod::Squash, MergeMethod::Rebase]);
    let (first, first_number) = mergeable(&h, fixture.repository, "First");

    // Nothing picked yet: the first allowed method, in GitHub's order.
    assert_eq!(
        h.core.merge_methods(first).unwrap(),
        MergeMethods {
            allowed: vec![MergeMethod::Squash, MergeMethod::Rebase],
            preferred: Some(MergeMethod::Squash),
            auto_merge: true,
        }
    );

    // A method the repository doesn't allow is refused before GitHub is asked.
    let refused = ApiError::from(
        h.dispatch(Action::MergePullRequest {
            stream_id: first,
            method: Some(MergeMethod::Merge),
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap_err(),
    );
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
    assert!(refused.message.contains("doesn't allow"), "{refused:?}");
    assert!(h.github.merges.lock().unwrap().is_empty());

    // Picking one merges with it and makes it the repository's default.
    let _merged = h
        .dispatch(Action::MergePullRequest {
            stream_id: first,
            method: Some(MergeMethod::Rebase),
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap();
    assert_eq!(
        *h.github.merges.lock().unwrap(),
        [(first_number, MergeMethod::Rebase)]
    );
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "merge_pull_request");
    assert_eq!(log[0].status, ActionStatus::Succeeded);

    let (second, second_number) = mergeable(&h, fixture.repository, "Second");
    assert_eq!(
        h.core.merge_methods(second).unwrap().preferred,
        Some(MergeMethod::Rebase)
    );
    let _merged = h
        .dispatch(Action::MergePullRequest {
            stream_id: second,
            method: None,
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap();
    assert_eq!(
        h.github.merges.lock().unwrap().last(),
        Some(&(second_number, MergeMethod::Rebase))
    );
}

#[test]
fn merging_refuses_to_leave_local_work_behind_unless_told_to() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let (stream, number) = mergeable(&h, fixture.repository, "Local work");
    let environment = h.environment(stream);
    let worktree = Path::new(&environment.path);
    // GitHub's head is the commit the worktree has.
    let head = git_output(worktree, &["rev-parse", "HEAD"]);
    h.github
        .update_pull_request(number, |pr| head.trim().clone_into(&mut pr.head_sha));
    let pull = h.detail(stream).pull_request.unwrap();
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    let merge = |leave_local_work| Action::MergePullRequest {
        stream_id: stream,
        method: None,
        leave_local_work,
        when_ready: false,
    };

    // Uncommitted files aren't on the pull request: merging would strand them.
    std::fs::write(worktree.join("fix.ts"), "fixed\n").unwrap();
    let refused = ApiError::from(h.dispatch(merge(false)).unwrap_err());
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
    assert!(refused.message.contains("uncommitted"), "{refused:?}");
    assert!(h.github.merges.lock().unwrap().is_empty());
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].status, ActionStatus::Failed);

    // Committed but not pushed: still not on the pull request.
    git(worktree, &["add", "."]);
    let _sha = commit(worktree, "Fix");
    let unpushed = ApiError::from(h.dispatch(merge(false)).unwrap_err());
    assert!(unpushed.message.contains("not pushed"), "{unpushed:?}");
    assert!(h.github.merges.lock().unwrap().is_empty());

    // Told to, it merges what GitHub has and leaves the local work here.
    let _merged = h.dispatch(merge(true)).unwrap();
    assert_eq!(h.github.merges.lock().unwrap().len(), 1);
    assert_eq!(h.github.merges.lock().unwrap()[0].0, number);
}

#[test]
fn merge_when_ready_turns_on_auto_merge_while_checks_run() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let (stream, number) = mergeable(&h, fixture.repository, "When ready");
    let pull = h.detail(stream).pull_request.unwrap();
    let refresh = || {
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pull.id,
            })
            .unwrap();
    };
    let when_ready = Action::MergePullRequest {
        stream_id: stream,
        method: None,
        leave_local_work: false,
        when_ready: true,
    };
    let logged = |status| {
        let log = h.core.action_log(1).unwrap();
        assert_eq!(log[0].kind, "merge_pull_request");
        assert_eq!(log[0].status, status);
    };

    // Checks are running: GitHub is asked to merge once it can.
    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Pending;
        "blocked".clone_into(&mut pr.merge_state);
    });
    refresh();
    let _queued = h.dispatch(when_ready.clone()).unwrap();
    logged(ActionStatus::Succeeded);
    assert_eq!(
        *h.github.auto_merges.lock().unwrap(),
        [(number, MergeMethod::Merge)]
    );
    assert!(h.github.merges.lock().unwrap().is_empty());
    let snapshot = h.detail(stream).pull_request.unwrap().snapshot;
    assert!(snapshot.auto_merge);
    assert_eq!(snapshot.state, PullRequestState::Open);

    // Conflicts aren't something waiting fixes: refused before GitHub is asked.
    h.github.update_pull_request(number, |pr| {
        pr.auto_merge = false;
        pr.mergeable = Mergeability::Conflicting;
    });
    refresh();
    let refused = ApiError::from(h.dispatch(when_ready.clone()).unwrap_err());
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
    logged(ActionStatus::Failed);
    assert_eq!(h.github.auto_merges.lock().unwrap().len(), 1);

    // A repository without auto-merge: says so, and the button falls back.
    h.github.update_pull_request(number, |pr| {
        pr.mergeable = Mergeability::Mergeable;
    });
    refresh();
    *h.github.auto_merge_disallowed.lock().unwrap() = true;
    assert!(!h.core.merge_methods(stream).unwrap().auto_merge);
    let disallowed = ApiError::from(h.dispatch(when_ready.clone()).unwrap_err());
    assert_eq!(disallowed.kind, ApiErrorKind::Invalid);
    assert!(
        disallowed.message.contains("doesn't allow auto-merge"),
        "{disallowed:?}"
    );
    logged(ActionStatus::Failed);
    assert_eq!(h.github.auto_merges.lock().unwrap().len(), 1);

    // Checks finished before the click: it merges now, auto-merge or not.
    h.github.update_pull_request(number, |pr| {
        pr.mergeable = Mergeability::Mergeable;
        pr.checks.state = ChecksState::Passing;
        "clean".clone_into(&mut pr.merge_state);
    });
    let _merged = h.dispatch(when_ready).unwrap();
    logged(ActionStatus::Succeeded);
    assert_eq!(
        *h.github.merges.lock().unwrap(),
        [(number, MergeMethod::Merge)]
    );
    assert_eq!(
        h.detail(stream).pull_request.unwrap().snapshot.state,
        PullRequestState::Merged
    );
}
