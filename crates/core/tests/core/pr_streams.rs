//! Every pull request is a stream: sync gives open pull requests in a
//! repository's repository a stream, and follows them to done.

use mergetray_core::actions::ActionRecord;
use mergetray_core::domain::EnvironmentKind;
use mergetray_core::environments::EnvironmentHealth;
use mergetray_core::prompts::AgentTask;
use mergetray_core::queries::StreamSummary;
use mergetray_core::readiness::{CallToAction, ReadinessCategory, RuleId};
use mergetray_core::sessions::SessionProvider;
use mergetray_core::status::Involvement;

use super::pulls::event_kinds;
use super::*;

impl Harness {
    fn summaries(&self) -> Vec<StreamSummary> {
        self.core.list_streams().unwrap()
    }

    /// The stream sync made for pull request `number`.
    fn stream_for(&self, number: u32) -> StreamSummary {
        self.summaries()
            .into_iter()
            .find(|summary| {
                self.detail(summary.stream.id)
                    .pull_request
                    .is_some_and(|pr| pr.snapshot.number == number)
            })
            .unwrap_or_else(|| panic!("no stream has #{number}"))
    }

    fn readiness_of(&self, stream: StreamId) -> (ReadinessCategory, String) {
        let summary = self.detail(stream).summary;
        (summary.readiness.category, summary.readiness.next_action)
    }

    fn attention_of(&self, stream: StreamId) -> Attention {
        self.detail(stream).summary.effective_attention
    }

    fn sync_actions(&self) -> Vec<ActionRecord> {
        self.core
            .action_log(1000)
            .unwrap()
            .into_iter()
            .filter(|record| record.actor == ActorKind::Sync)
            .collect()
    }
}

#[test]
fn every_open_pull_request_gets_a_stream() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    // Yours, opened outside MergeTray; a teammate's; and one stacked on theirs.
    let yours = h
        .github
        .add_pull_request("fix/typo", "main", "Fix a typo", false);
    let theirs = h
        .github
        .add_their_pull_request("ana/search", "main", "Add search", "ana");
    let stacked =
        h.github
            .add_their_pull_request("ana/search-ui", "ana/search", "Search UI", "ana");

    let report = h.core.sync_pull_requests();
    assert_eq!(report.discovered, 3, "{report:?}");
    assert!(report.errors.is_empty(), "{report:?}");

    let yours = h.stream_for(yours);
    assert_eq!(yours.status.involvement, Involvement::Yours);
    assert_eq!(yours.source_label, "Your PR");
    assert_eq!(yours.stream.origin, StreamOrigin::PullRequestSync);
    assert_eq!(yours.stream.title, "Fix a typo");
    assert_eq!(yours.stream.repository_id, Some(fixture.repository));
    assert_eq!(yours.stream.parent_id, None);
    assert_eq!(yours.origin_reference.as_deref(), Some("acme/widgets#1"));
    assert_eq!(
        h.readiness_of(yours.stream.id),
        (
            ReadinessCategory::NeedsYou,
            "Get an agent review on #1".to_owned()
        )
    );

    // A teammate's pull request that doesn't involve you stays quiet.
    let theirs = h.stream_for(theirs);
    assert_eq!(theirs.status.involvement, Involvement::Team);
    assert_eq!(theirs.source_label, "PR by ana");
    assert_eq!(
        h.readiness_of(theirs.stream.id),
        (
            ReadinessCategory::Quiet,
            "#2 doesn't need you (by ana)".to_owned()
        )
    );
    // Stacked on their branch: MergeTray doesn't follow stacks, so it's a
    // stream of its own, like any other.
    let stacked = h.stream_for(stacked).stream;
    assert_ne!(stacked.id, theirs.stream.id);
    assert_eq!(stacked.parent_id, None);
    assert_eq!(
        h.detail(theirs.stream.id)
            .pull_request
            .unwrap()
            .snapshot
            .number,
        2
    );

    let actions = h.sync_actions();
    assert_eq!(
        actions
            .iter()
            .filter(|record| record.kind == "track_pull_request")
            .count(),
        3
    );
    let events = event_kinds(&h, theirs.stream.id);
    assert!(events.contains(&"stream_created".to_owned()), "{events:?}");
    assert!(
        events.contains(&"pull_request_attached".to_owned()),
        "{events:?}"
    );

    // Nothing new: a second pass records nothing.
    let again = h.core.sync_pull_requests();
    assert_eq!((again.discovered, again.updated), (0, 0), "{again:?}");
    assert_eq!(h.sync_actions().len(), actions.len());
    assert_eq!(h.summaries().len(), 3);

    // Tracking a pull request that already has a stream is refused.
    let error = h
        .core
        .dispatch(
            Actor::Sync,
            Action::TrackPullRequest {
                repository_id: fixture.repository,
                number: 2,
            },
        )
        .unwrap_err();
    assert_eq!(
        ApiError::from(error).existing_stream_id,
        Some(theirs.stream.id)
    );
}

#[test]
fn a_review_asked_of_you_starts_on_their_branch() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    push_branches(&fixture, &["ana/search", "ana/search-ui"]);
    let theirs = h
        .github
        .add_their_pull_request("ana/search", "main", "Add search", "ana");
    let stacked =
        h.github
            .add_their_pull_request("ana/search-ui", "ana/search", "Search UI", "ana");
    let head = git_output(&fixture.seed, &["rev-parse", "ana/search"]);
    h.github.update_pull_request(theirs, |pr| {
        pr.review_requested_from_viewer = true;
        pr.head_sha = head.trim().to_owned();
    });
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    let stream = h.stream_for(theirs).stream.id;

    // The Teammate PR workflow offers the review action; dispatching it starts on their branch.
    let detail = h.detail(stream);
    assert_eq!(
        detail.summary.readiness.rule,
        RuleId::PrReviewRequestedFromYou
    );
    let review_action = detail
        .attached_workflow
        .actions
        .first()
        .cloned()
        .expect("Review PR action from attached Teammate PR workflow");
    let CallToAction::RunAction { action, name } = review_action.action else {
        panic!("unexpected {review_action:?}");
    };
    assert!(matches!(action.as_ref(), Action::ContinueStreamRun { .. }));
    assert_eq!(name, "Review PR");
    let start = |task| {
        h.dispatch(Action::StartAgentTask {
            stream_id: stream,
            task,
            provider: SessionProvider::Codex,
            rows: 24,
            cols: 80,
        })
    };
    let ActionOutcome::StreamRunUpdated { .. } = h.dispatch(*action).unwrap() else {
        panic!("stream run updated")
    };
    let _pass = h.core.run_workflows();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let session = h
        .core
        .session_detail(run.steps.iter().find_map(|step| step.session_id).unwrap())
        .unwrap()
        .summary
        .session;
    // Named for its step; the prompt still names the pull request.
    assert_eq!(session.title, "Review PR");
    let snapshot = match &session.task {
        Some(
            AgentTask::AutomationTask { snapshot, .. }
            | AgentTask::Definition {
                snapshot: Some(snapshot),
                ..
            },
        ) => snapshot,
        task => panic!("unexpected task {task:?}"),
    };
    assert!(snapshot.prompt.starts_with(&format!("Review #{theirs}")));
    // The worktree is their branch, so the agent reviews their code.
    assert_eq!(
        h.detail(stream).environment.unwrap().environment.branch,
        "ana/search"
    );

    // The pull request stacked on it has a stream (and worktree) of its
    // own, so it's reviewed there, never in this worktree.
    let refused = start(AgentTask::ReviewPullRequest { number: stacked }).unwrap_err();
    assert_eq!(
        refused.to_string(),
        format!("#{stacked} isn't this stream's pull request.")
    );
    assert_ne!(h.stream_for(stacked).stream.id, stream);
    wait_until("review finished", || {
        h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .state
            == mergetray_core::sessions::SessionState::Idle
    });
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let environment = h.detail(stream).environment.unwrap().environment;
    let path = Path::new(&environment.path);
    re_review_after_push(&h, &fixture, stream, theirs, session.id, path);
    assert_review_worktree_guards(&h, stream, path);
}

fn assert_review_worktree_guards(h: &Harness, stream: StreamId, path: &Path) {
    // The attached Teammate PR workflow's review action validates real git state.
    let refused = || {
        let action = h
            .detail(stream)
            .attached_workflow
            .actions
            .into_iter()
            .find_map(|item| match item.action {
                CallToAction::RunAction { action, .. }
                    if matches!(action.as_ref(), Action::ContinueStreamRun { .. }) =>
                {
                    Some(action)
                }
                _ => None,
            })
            .unwrap();
        let ActionOutcome::StreamRunUpdated { .. } = h.dispatch(*action).unwrap() else {
            panic!("stream run updated")
        };
        let _pass = h.core.run_workflows();
        let run = h.detail(stream).attached_workflow.run.unwrap();
        let step = run.steps.last().unwrap();
        assert_eq!(
            step.status,
            mergetray_core::workflows::attached::StreamStepStatus::Failed
        );
        step.detail.clone().unwrap()
    };
    git(path, &["checkout", "-q", "--detach"]);
    assert!(refused().contains("detached HEAD"));
    git(path, &["checkout", "-q", "ana/search"]);
    std::fs::write(path.join("uncommitted.txt"), "unfinished").unwrap();
    assert!(refused().contains("local changes"));
    let _local_commit = commit(path, "local advance");
    assert!(refused().contains("recorded head"));
    assert_eq!(
        h.log("advance_stream_run").first().unwrap().status,
        ActionStatus::Failed
    );
}

fn re_review_after_push(
    h: &Harness,
    fixture: &CloneFixture,
    _stream: StreamId,
    number: u32,
    session_id: mergetray_core::ids::SessionId,
    path: &Path,
) {
    let re_review = Box::new(Action::ReReviewPullRequest { session_id });
    assert!(
        matches!(re_review.as_ref(), Action::ReReviewPullRequest { session_id: id } if *id == session_id)
    );
    std::fs::write(path.join("uncommitted.txt"), "unfinished").unwrap();
    assert!(
        h.dispatch(*re_review.clone())
            .unwrap_err()
            .to_string()
            .contains("Commit or discard changes")
    );
    assert_eq!(
        h.log("re_review_pull_request").first().unwrap().status,
        ActionStatus::Failed
    );
    std::fs::remove_file(path.join("uncommitted.txt")).unwrap();

    git(&fixture.seed, &["checkout", "-q", "ana/search"]);
    let latest = commit(&fixture.seed, "address review");
    git(&fixture.seed, &["push", "-q", "origin", "ana/search"]);
    h.github
        .update_pull_request(number, |pr| pr.head_sha.clone_from(&latest));
    let continued = h.dispatch(*re_review).unwrap();
    assert!(
        matches!(continued, ActionOutcome::SessionUpdated { session: updated, .. } if updated.id == session_id)
    );
    assert_eq!(git_output(path, &["rev-parse", "HEAD"]).trim(), latest);
    wait_until("re-review finished", || {
        h.core
            .session_detail(session_id)
            .unwrap()
            .summary
            .session
            .state
            == mergetray_core::sessions::SessionState::Idle
    });
    assert_eq!(h.core.session_detail(session_id).unwrap().summary.turns, 2);
}

/// Pushes a chain of branches to the fixture's origin, each on the one before.
fn push_branches(fixture: &CloneFixture, branches: &[&str]) {
    for branch in branches {
        git(&fixture.seed, &["checkout", "-q", "-b", branch]);
        let _sha = commit(&fixture.seed, branch);
        git(&fixture.seed, &["push", "-q", "origin", branch]);
    }
}

#[test]
fn a_stack_is_one_top_level_stream_per_pull_request() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    push_branches(&fixture, &["a", "b", "c"]);
    let top = h.github.add_pull_request("c", "b", "Top", false);
    let middle = h.github.add_pull_request("b", "a", "Middle", false);
    let bottom = h.github.add_pull_request("a", "main", "Bottom", false);

    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(h.summaries().len(), 3, "one stream per pull request");
    for number in [top, middle, bottom] {
        assert_eq!(h.stream_for(number).stream.parent_id, None);
    }
    // Each works on its own pull request's branch.
    assert_eq!(h.environment(h.stream_for(top).stream.id).branch, "c");

    // Eligibility into a temporary stack base is not final delivery eligibility.
    h.github.update_pull_request(top, |pr| {
        pr.merge_state = "clean".to_owned();
        pr.review_decision = Some(ReviewDecision::Approved);
    });
    let _report = h.core.sync_pull_requests();
    let summary = h.stream_for(top);
    assert_eq!(
        summary.status.delivery,
        Some(mergetray_core::status::DeliveryPhase::InReview)
    );
    assert_eq!(
        summary
            .status
            .pull_request
            .as_ref()
            .unwrap()
            .base_pull_request,
        Some(middle)
    );
    assert_eq!(
        summary.status.pull_request.as_ref().unwrap().head_branch,
        "c"
    );
    assert_eq!(
        summary.status.pull_request.as_ref().unwrap().base_branch,
        "b"
    );
    assert!(!summary.status.pull_request.unwrap().can_merge);
    assert!(
        h.dispatch(Action::MergePullRequest {
            stream_id: summary.stream.id,
            method: None,
            leave_local_work: false,
            when_ready: false,
        })
        .is_err()
    );
    h.github.update_pull_request(middle, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let _report = h.core.sync_pull_requests();
    assert!(
        h.stream_for(top)
            .status
            .pending_actions
            .iter()
            .any(|a| a.rule == RuleId::PrBaseNotMerged
                && a.responsible == mergetray_core::status::Responsibility::You)
    );

    // Reusing a branch selects the newest PR, even with a closed predecessor.
    h.clock.advance_millis(1);
    let replacement = h.github.add_pull_request("b", "main", "New middle", false);
    let _report = h.core.sync_pull_requests();
    let top_stream = summary.stream.id;
    assert_eq!(
        h.detail(top_stream)
            .summary
            .status
            .pull_request
            .unwrap()
            .base_pull_request,
        Some(replacement)
    );

    // A newer matching branch in another repository is not a stack base.
    h.clock.advance_millis(1);
    let other = h.register_clone("other");
    let stream = h.create("Other repository", Some(other.repository), None);
    let foreign = h
        .github
        .add_pull_request("b", "main", "Foreign base", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(foreign),
        })
        .unwrap();
    let top = h
        .summaries()
        .into_iter()
        .find(|s| s.stream.id == top_stream)
        .unwrap();
    assert_eq!(
        top.status.pull_request.unwrap().base_pull_request,
        Some(replacement)
    );
}

#[test]
fn sync_marks_pull_request_streams_done_and_wakes_them_only_when_needed() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let parent = h.create("Search rollout", Some(fixture.repository), None);
    let number = h
        .github
        .add_their_pull_request("ana/search", "main", "Add search", "ana");
    let _report = h.core.sync_pull_requests();
    let stream = h.stream_for(number).stream.id;
    let _nested = h
        .dispatch(Action::SetParent {
            stream_ids: vec![stream],
            parent_id: Some(parent),
        })
        .unwrap();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();

    // Activity that doesn't need you leaves it done.
    h.github.update_pull_request(number, |pr| {
        pr.approved_by = vec!["bo".to_owned()];
    });
    let report = h.core.sync_pull_requests();
    assert_eq!((report.updated, report.attention_changed), (1, 0));
    assert_eq!(h.attention_of(stream), Attention::Done);
    assert_eq!(h.attention_of(parent), Attention::Active);

    // Being asked for a review brings it back.
    h.github.update_pull_request(number, |pr| {
        pr.review_requested_from = vec!["tester".to_owned()];
        pr.review_requested_from_viewer = true;
    });
    let report = h.core.sync_pull_requests();
    assert_eq!(report.attention_changed, 1, "{report:?}");
    assert_eq!(h.attention_of(stream), Attention::Active);
    let woke = h.sync_actions();
    assert_eq!(woke[0].kind, "set_attention", "{woke:?}");

    // Done again while still asked: a comment doesn't wake it, since it
    // needed you already when you marked it done.
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    h.github.update_pull_request(number, |_pr| {});
    let _report = h.core.sync_pull_requests();
    assert_eq!(h.attention_of(stream), Attention::Done);
    assert_eq!(h.attention_of(parent), Attention::Active);

    // Closing or merging the PR doesn't finish the stream's work: it stays
    // open. A PR reopened after you marked the stream done wakes it.
    h.github.update_pull_request(number, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let report = h.core.sync_pull_requests();
    assert_eq!(report.attention_changed, 0, "{report:?}");
    assert_eq!(h.attention_of(stream), Attention::Done);
    let _active = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Active,
        })
        .unwrap();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    h.github.update_pull_request(number, |pr| {
        pr.state = PullRequestState::Open;
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(h.attention_of(stream), Attention::Active);
    h.github.update_pull_request(number, |pr| {
        pr.state = PullRequestState::Merged;
    });
    let report = h.core.sync_pull_requests();
    assert_eq!(report.attention_changed, 0, "{report:?}");
    assert_eq!(h.attention_of(stream), Attention::Active);
    // The merge is news (bold), not something you must do.
    assert_eq!(
        h.readiness_of(stream),
        (
            ReadinessCategory::Quiet,
            "#1 merged into main: archive the stream".to_owned()
        )
    );

    // Marked done after the merge: the unchanged merge never reopens it.
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    h.github.update_pull_request(number, |_pr| {});
    let _report = h.core.sync_pull_requests();
    assert_eq!(h.attention_of(stream), Attention::Done);
    assert_eq!(h.attention_of(parent), Attention::Active);
}

#[test]
fn a_pull_request_stream_uses_the_worktree_its_branch_is_already_checked_out_in() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    git(&fixture.seed, &["checkout", "-q", "-b", "ana/search"]);
    let pushed = commit(&fixture.seed, "search");
    git(&fixture.seed, &["push", "-q", "origin", "ana/search"]);
    // Another tool already checked the branch out in a worktree of its own.
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().canonicalize().unwrap().join("search");
    git(&fixture.clone, &["fetch", "-q", "origin", "ana/search"]);
    git(
        &fixture.clone,
        &[
            "worktree",
            "add",
            "-q",
            outside.to_str().unwrap(),
            "ana/search",
        ],
    );
    let number = h
        .github
        .add_their_pull_request("ana/search", "main", "Add search", "ana");
    let _report = h.core.sync_pull_requests();
    let stream = h.stream_for(number).stream.id;

    // Opening a terminal works there instead of failing to check the branch out again.
    let terminal = match h
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 100,
        })
        .unwrap()
    {
        ActionOutcome::TerminalOpened {
            terminal,
            environment_created,
            ..
        } => {
            assert!(environment_created);
            *terminal
        }
        other => panic!("unexpected {other:?}"),
    };
    let environment = h.detail(stream).environment.unwrap();
    assert_eq!(environment.health, EnvironmentHealth::Ready);
    let environment = environment.environment;
    assert_eq!(environment.kind, EnvironmentKind::ExistingWorktree);
    assert_eq!(environment.path, outside.to_str().unwrap());
    assert_eq!(environment.branch, "ana/search");
    assert_eq!(environment.base_ref, "origin/main");
    assert_eq!(terminal.cwd, environment.path);
    // Working elsewhere must not require MergeTray to have made its own folder.
    std::fs::remove_dir(h.worktrees.path()).unwrap();
    let inspection = h.core.inspect_environment(stream).unwrap().unwrap();
    assert_eq!(inspection.health, EnvironmentHealth::Ready);
    // Later work reuses it.
    assert_eq!(h.environment(stream).id, environment.id);

    // Stopping removes nothing, and it can be used again.
    let _closed = h
        .dispatch(Action::CloseTerminal {
            terminal_id: terminal.id,
        })
        .unwrap();
    wait_until("the terminal ends", || {
        h.detail(stream).terminals.iter().all(|t| !t.running)
    });
    let _retired = h
        .dispatch(Action::ReleaseEnvironment {
            stream_id: stream,
            environment_id: environment.id,
        })
        .unwrap();
    assert!(outside.exists());
    let error = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap_err();
    assert!(error.to_string().contains("stopped using"), "{error}");
    let _reused = h
        .dispatch(Action::RecreateEnvironment { stream_id: stream })
        .unwrap();
    assert_eq!(h.environment(stream).path, environment.path);

    // Once that folder is gone, recreating puts the worktree in MergeTray's folder.
    let _retired = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
    let _recreated = h
        .dispatch(Action::RecreateEnvironment { stream_id: stream })
        .unwrap();
    let recreated = h.environment(stream);
    assert_eq!(recreated.id, environment.id);
    assert_eq!(recreated.kind, EnvironmentKind::Worktree);
    assert!(
        Path::new(&recreated.path).starts_with(h.worktrees.path().canonicalize().unwrap()),
        "{}",
        recreated.path
    );
    assert_eq!(
        git_output(Path::new(&recreated.path), &["rev-parse", "HEAD"]).trim(),
        pushed
    );
}

#[test]
fn only_uninvolved_team_streams_finish_when_their_pr_closes() {
    let h = harness();
    let _fixture = h.register_clone("team-completion");
    let team = h
        .github
        .add_their_pull_request("ana/team", "main", "Team work", "ana");
    let yours = h
        .github
        .add_pull_request("my/work", "main", "My work", false);
    let _report = h.core.sync_pull_requests();
    h.github
        .update_pull_request(team, |pr| pr.state = PullRequestState::Merged);
    h.github
        .update_pull_request(yours, |pr| pr.state = PullRequestState::Merged);
    // A manual refresh may observe closure before the next listing pass.
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: h
                .detail(h.stream_for(team).stream.id)
                .pull_request
                .unwrap()
                .id,
        })
        .unwrap();
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(h.stream_for(team).status.involvement, Involvement::Team);
    assert!(h.stream_for(team).status.recently_finished);
    h.clock.advance_millis(7 * 86_400_000);
    assert!(!h.stream_for(team).status.recently_finished);
    assert_eq!(
        h.stream_for(team).status.lifecycle.state,
        mergetray_core::status::LifecycleState::Done
    );
    assert_eq!(
        h.stream_for(yours).status.lifecycle.state,
        mergetray_core::status::LifecycleState::Open
    );
    let _reopened = h
        .dispatch(Action::SetAttention {
            stream_id: h.stream_for(team).stream.id,
            change: AttentionChange::Active,
        })
        .unwrap();
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        h.stream_for(team).status.lifecycle.state,
        mergetray_core::status::LifecycleState::Open
    );
}

#[test]
fn a_linked_pr_can_take_over_a_released_local_folder_without_losing_changes() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    push_branches(&fixture, &["fix/search"]);
    git(
        &fixture.clone,
        &[
            "fetch",
            "-q",
            "origin",
            "fix/search:refs/remotes/origin/fix/search",
        ],
    );
    git(&fixture.clone, &["checkout", "-q", "fix/search"]);
    let holder = h.create("Local work", Some(fixture.repository), None);
    let _used = h
        .dispatch(Action::UseLocalCheckout { stream_id: holder })
        .unwrap();
    let environment = h.environment(holder);
    std::fs::write(fixture.clone.join("notes.txt"), "keep me").unwrap();
    let number = h
        .github
        .add_pull_request("fix/search", "main", "Search", false);
    let target = h.create("Review search", Some(fixture.repository), None);
    let _linked = h
        .dispatch(Action::LinkPullRequest {
            stream_id: target,
            number,
        })
        .unwrap();
    let error = ApiError::from(
        h.dispatch(Action::EnsureEnvironment { stream_id: target })
            .unwrap_err(),
    );
    assert_eq!(error.existing_stream_id, Some(holder));
    assert!(error.message.contains(&environment.path));
    assert!(h.detail(target).environment.is_none());
    let release = Action::ReleaseEnvironment {
        stream_id: holder,
        environment_id: environment.id,
    };
    let _released = h.dispatch(release.clone()).unwrap();
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "release_environment");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert!(
        h.detail(holder)
            .events
            .iter()
            .any(|event| matches!(event.payload,
        EventPayload::EnvironmentRetired { environment_id } if environment_id == environment.id))
    );
    assert!(h.dispatch(release).is_err());
    let adopted = h.environment(target);
    assert_eq!(adopted.path, environment.path);
    assert_eq!(adopted.branch, "fix/search");
    assert_eq!(
        std::fs::read_to_string(fixture.clone.join("notes.txt")).unwrap(),
        "keep me"
    );
    assert!(
        h.dispatch(Action::RecreateEnvironment { stream_id: holder })
            .is_err()
    );
}

#[test]
fn teammate_pr_with_unresolved_threads_still_offers_agent_review() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    push_branches(&fixture, &["ana/search"]);
    let theirs = h
        .github
        .add_their_pull_request("ana/search", "main", "Add search", "ana");
    h.github.update_pull_request(theirs, |pr| {
        pr.unresolved_threads = 2;
    });
    let stream = h.create("Review Ana's search", Some(fixture.repository), None);
    let _linked = h
        .dispatch(Action::LinkPullRequest {
            stream_id: stream,
            number: theirs,
        })
        .unwrap();
    let _env = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();

    let detail = h.detail(stream);
    assert_eq!(
        detail.stream_workflow.current,
        Some(mergetray_core::stream_workflow::StreamWorkflowStage::Review)
    );
    assert!(
        detail.review_actions.iter().any(|action| matches!(
            action,
            CallToAction::RunAction { name, action }
                if name == "Review PR"
                    && matches!(action.as_ref(), Action::ContinueStreamRun { .. })
        )),
        "expected Review PR in review_actions, got {:?}",
        detail.review_actions
    );
}
