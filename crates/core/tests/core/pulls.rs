//! Pull requests and readiness.

use mergetray_core::actions::ActionStatus;
use mergetray_core::domain::Environment;
use mergetray_core::prompts::AgentTask;
use mergetray_core::pulls::{PullRequest, PullRequestChange, PullRequestTimelineItem};
use mergetray_core::readiness::{CallToAction, ReadinessCategory, RuleId};
use mergetray_core::sessions::{SessionItem, SessionProvider};
use mergetray_core::tasks::TaskParameter;

use super::*;

impl Harness {
    pub(super) fn environment(&self, stream: StreamId) -> Environment {
        match self
            .dispatch(Action::EnsureEnvironment { stream_id: stream })
            .unwrap()
        {
            ActionOutcome::EnvironmentReady { environment, .. } => *environment,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Pushes the stream's branch and opens a pull request from it, as an
    /// agent in its session would, then attaches it to the stream.
    pub(super) fn open_pr(&self, stream: StreamId, title: &str) -> Result<PullRequest, CoreError> {
        let environment = self.environment(stream);
        git(
            Path::new(&environment.path),
            &["push", "--quiet", "origin", &environment.branch],
        );
        let number = self
            .github
            .add_pull_request(&environment.branch, "main", title, false);
        match self.dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(number),
        })? {
            ActionOutcome::PullRequestRecorded { pull_request, .. } => Ok(*pull_request),
            other => panic!("unexpected {other:?}"),
        }
    }

    fn next_action(&self, stream: StreamId) -> (ReadinessCategory, String) {
        let summary = self.detail(stream).summary;
        (summary.readiness.category, summary.readiness.next_action)
    }
}

pub(super) fn event_kinds(h: &Harness, stream: StreamId) -> Vec<String> {
    h.detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind().to_owned())
        .collect()
}

#[test]
fn a_pull_request_closed_without_merging_can_be_replaced() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Try twice", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "first try");
    let first = h.open_pr(stream, "First try").unwrap().snapshot.number;

    // Closed on GitHub: the stream may open another, which takes its place.
    h.github.update_pull_request(first, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let _report = h.core.sync_pull_requests();
    let second = h.open_pr(stream, "Second try").unwrap().snapshot.number;
    assert_ne!(second, first);
    let detail = h.detail(stream);
    assert_eq!(detail.pull_request.unwrap().snapshot.number, second);
    // The first one's history stays with the stream.
    let attached = event_kinds(&h, stream)
        .iter()
        .filter(|kind| *kind == "pull_request_attached")
        .count();
    assert_eq!(attached, 2);

    // A closed one can't take the place of another closed one, or they'd take turns.
    h.github.update_pull_request(second, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let _report = h.core.sync_pull_requests();
    let error = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(first),
        })
        .unwrap_err();
    assert!(
        error.to_string().contains("a stream has one pull request"),
        "{error}"
    );
    // Branch discovery doesn't keep trying the first, closed one either.
    let actions_before = h.core.action_log(1000).unwrap().len();
    h.clock.advance_millis(3_600_000);
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    let report = h.core.sync_due();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(h.core.action_log(1000).unwrap().len(), actions_before);

    // A merged one can't be replaced either.
    let third = h.open_pr(stream, "Third try").unwrap().snapshot.number;
    h.github.update_pull_request(third, |pr| {
        pr.state = PullRequestState::Merged;
    });
    let _report = h.core.sync_pull_requests();
    let again = ApiError::from(h.open_pr(stream, "Fourth try").unwrap_err());
    assert_eq!(again.kind, ApiErrorKind::Conflict);
    assert_eq!(
        h.detail(stream).pull_request.unwrap().snapshot.number,
        third
    );
}

#[test]
fn sync_records_changes_as_events_and_readiness_follows() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Ship it", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Ship it").unwrap();
    let number = pr.snapshot.number;
    assert!(h.detail(stream).pull_request_needs_you);
    let actions_before = h.core.action_log(1000).unwrap().len();

    // Nothing changed on GitHub: sync records nothing.
    let quiet = h.core.sync_pull_requests();
    assert_eq!((quiet.checked, quiet.updated), (1, 0), "{quiet:?}");
    assert_eq!(h.core.action_log(1000).unwrap().len(), actions_before);

    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.checks.failing = vec!["test".to_owned()];
    });
    let report = h.core.sync_pull_requests();
    assert_eq!(report.updated, 1, "{report:?}");
    assert_eq!(
        h.next_action(stream),
        (
            ReadinessCategory::NeedsYou,
            "A check failed on #1".to_owned()
        )
    );
    assert!(h.detail(stream).pull_request_needs_you);
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].actor, ActorKind::Sync);
    assert_eq!(log[0].kind, "refresh_pull_request");

    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Passing;
        pr.checks.failing.clear();
        pr.approved_by = vec!["ana".to_owned()];
        pr.review_decision = Some(ReviewDecision::Approved);
        pr.merge_state = "clean".to_owned();
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.next_action(stream),
        (
            ReadinessCategory::NeedsYou,
            "#1 · approved, checks passing".to_owned()
        )
    );
    let changes: Vec<PullRequestChange> = h
        .detail(stream)
        .events
        .iter()
        .find_map(|event| match &event.payload {
            EventPayload::PullRequestChanged { changes, .. } => Some(changes.clone()),
            _ => None,
        })
        .unwrap();
    assert!(changes.contains(&PullRequestChange::Approved {
        by: "ana".to_owned()
    }));
    assert!(changes.contains(&PullRequestChange::ChecksPassed));

    h.github
        .update_pull_request(number, |pr| pr.state = PullRequestState::Merged);
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.next_action(stream),
        (
            ReadinessCategory::Quiet,
            "#1 merged into main: archive the stream".to_owned()
        )
    );
    assert!(!h.detail(stream).pull_request_needs_you);
    // Merged pull requests aren't polled anymore.
    assert_eq!(h.core.sync_pull_requests().checked, 0);
}

#[test]
fn scheduled_sync_polls_hot_pull_requests_often_and_idle_ones_rarely() {
    const SECOND: i64 = 1000;
    const MINUTE: i64 = 60 * SECOND;
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Poll me", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let _pr = h.open_pr(stream, "Poll me").unwrap();
    let checked = |advance: i64| {
        h.clock.advance_millis(advance);
        h.core.sync_due().checked
    };

    // Never checked yet, then hot for ten minutes after opening.
    assert_eq!(checked(0), 1);
    assert_eq!(checked(5 * SECOND), 0, "not due yet");
    assert_eq!(checked(11 * SECOND), 1);
    // Changed within the hour: about once a minute.
    assert_eq!(checked(11 * MINUTE), 1);
    assert_eq!(checked(30 * SECOND), 0);
    assert_eq!(checked(31 * SECOND), 1);
    // Idle: every five minutes.
    assert_eq!(checked(2 * 60 * MINUTE), 1);
    assert_eq!(checked(2 * MINUTE), 0);

    // Looking at the stream checks it right away, then every ten seconds.
    h.core.focus_stream(Some(stream));
    assert_eq!(checked(0), 1);
    assert_eq!(checked(5 * SECOND), 0);
    assert_eq!(checked(6 * SECOND), 1);
    h.core.focus_stream(None);
    assert_eq!(checked(11 * SECOND), 0, "back to idle");

    // Low rate-limit budget stretches the idle interval.
    *h.github.rate_limit.lock().unwrap() = Some((100, 5000));
    assert_eq!(checked(6 * MINUTE), 0);
    *h.github.rate_limit.lock().unwrap() = None;
    assert_eq!(checked(0), 1);

    // A forced check (the Check GitHub button) ignores the schedule.
    assert_eq!(h.core.sync_pull_requests().checked, 1);
}

#[test]
fn sync_discovers_pull_requests_opened_elsewhere_by_branch() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Agent opened it", Some(fixture.repository), None);
    let environment = h.environment(stream);
    // For example, Codex ran `gh pr create` after an approval.
    let number = h
        .github
        .add_pull_request(&environment.branch, "main", "From the agent", true);

    let report = h.core.sync_pull_requests();
    assert_eq!(report.discovered, 1, "{report:?}");
    let detail = h.detail(stream);
    assert_eq!(detail.pull_request.unwrap().snapshot.number, number);
    assert_eq!(
        h.next_action(stream),
        (
            ReadinessCategory::NeedsYou,
            "Check the draft of #1, then mark it ready".to_owned()
        )
    );
    // Already attached: a second pass finds nothing new.
    assert_eq!(h.core.sync_pull_requests().discovered, 0);
    let attached_again = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(number),
        })
        .unwrap();
    assert!(matches!(
        attached_again,
        ActionOutcome::PullRequestRecorded { .. }
    ));

    // A pull request belongs to exactly one stream.
    let other = h.create("Other", Some(fixture.repository), None);
    let conflict = h
        .dispatch(Action::AttachPullRequest {
            stream_id: other,
            number: Some(number),
        })
        .unwrap_err();
    assert_eq!(ApiError::from(conflict).existing_stream_id, Some(stream));
}

#[test]
fn a_stream_snoozed_until_activity_wakes_on_new_activity() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Waiting on review", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Please review").unwrap();

    h.clock.advance_millis(1_000);
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed
    );

    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.changes_requested_by = vec!["ana".to_owned()];
    });
    let _report = h.core.sync_pull_requests();
    let summary = h.detail(stream).summary;
    assert_eq!(
        summary.effective_attention,
        Attention::Active,
        "new review activity wakes it"
    );
    assert_eq!(
        summary.readiness.next_action,
        "Address requested changes on #1"
    );

    // Snoozing it again until new activity holds, though it was woken
    // from the same kind of snooze.
    h.clock.advance_millis(1_000);
    let _snoozed_again = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed,
        "a second snooze until new activity holds"
    );

    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.changes_requested_by = vec!["ana".to_owned(), "bo".to_owned()];
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Active,
        "and wakes again on the next activity"
    );
}

#[test]
fn a_moving_base_branch_is_not_new_activity() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Waiting on review", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Please review").unwrap();

    h.clock.advance_millis(1_000);
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    let changes_recorded = |h: &Harness| {
        h.detail(stream)
            .events
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::PullRequestChanged { .. }))
            .count()
    };
    let before = changes_recorded(&h);

    // Another pull request merges into the base branch: GitHub bumps this
    // one's update time and recomputes whether it can merge.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Unknown;
        pr.merge_state = "unknown".to_owned();
    });
    let _report = h.core.sync_pull_requests();
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Mergeable;
        pr.merge_state = "behind".to_owned();
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed,
        "the base branch moving isn't activity on the pull request"
    );
    assert_eq!(changes_recorded(&h), before, "and records no change");

    // Someone commenting on it is.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.timeline.push(PullRequestTimelineItem {
            kind: TimelineKind::Comment,
            text: "ana commented".to_owned(),
            occurred_at: "2026-12-14T10:00:00Z".to_owned(),
            actor: Some("ana".to_owned()),
            body: "Looks close.".to_owned(),
            ..PullRequestTimelineItem::default()
        });
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Active,
        "a new comment wakes it"
    );
}

#[test]
fn a_conflicting_pr_stays_snoozed_when_base_recomputes_mergeability() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Conflicting PR", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Needs rebase").unwrap();

    // The PR already has conflicts before the person snoozes it.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Conflicting;
        pr.merge_state = "dirty".to_owned();
    });
    let _report = h.core.sync_pull_requests();

    h.clock.advance_millis(1_000);
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    let changes_recorded = |h: &Harness| {
        h.detail(stream)
            .events
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::PullRequestChanged { .. }))
            .count()
    };
    let before = changes_recorded(&h);

    // Another PR merges into main: GitHub transiently reports Unknown, then Conflicting again.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Unknown;
        pr.merge_state = "unknown".to_owned();
    });
    let _report = h.core.sync_pull_requests();
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Conflicting;
        pr.merge_state = "dirty".to_owned();
    });
    let _report = h.core.sync_pull_requests();

    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed,
        "recomputing an existing conflict is not new activity"
    );
    assert_eq!(changes_recorded(&h), before, "and records no change");

    // Resolving the conflict still wakes the stream.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.mergeable = Mergeability::Mergeable;
        pr.merge_state = "clean".to_owned();
    });
    let _report = h.core.sync_pull_requests();
    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Active,
        "resolving conflicts wakes it"
    );
}

#[test]
fn base_branch_recomputation_side_effects_are_not_new_activity() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Stacked PR", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Stacked work").unwrap();

    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.base_branch = "parent-pr".to_owned();
        pr.review_threads = vec![mergetray_core::pulls::ReviewThread {
            id: Some("thread-1".to_owned()),
            resolved: false,
            outdated: false,
            path: Some("src/lib.rs".to_owned()),
            line: Some(10),
            side: None,
            author: Some("ana".to_owned()),
            body: "nit".to_owned(),
            url: None,
            created_at: "2026-12-14T09:00:00Z".to_owned(),
            comments: 1,
            thread_comments: Vec::new(),
            comments_complete: true,
            review_id: None,
            diff_hunk: "@@ -1,3 +1,3 @@".to_owned(),
        }];
        pr.unresolved_threads = 1;
    });
    let _report = h.core.sync_pull_requests();

    h.clock.advance_millis(1_000);
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    let changes_recorded = |h: &Harness| {
        h.detail(stream)
            .events
            .iter()
            .filter(|event| matches!(event.payload, EventPayload::PullRequestChanged { .. }))
            .count()
    };
    let before = changes_recorded(&h);

    // Another PR merges: base retargets, diff stats and thread outdatedness recompute,
    // and a pending check starts without failing or passing.
    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.base_branch = "main".to_owned();
        pr.additions += 3;
        pr.deletions += 1;
        pr.changed_files += 1;
        pr.merge_queue_enabled = true;
        pr.review_threads[0].outdated = true;
        pr.review_threads[0].diff_hunk = "@@ -5,3 +5,3 @@".to_owned();
        pr.checks.state = ChecksState::Pending;
        pr.checks.runs.push(mergetray_core::pulls::CheckRun {
            name: "ci".to_owned(),
            state: ChecksState::Pending,
            url: None,
        });
    });
    let _report = h.core.sync_pull_requests();

    assert_eq!(
        h.detail(stream).summary.effective_attention,
        Attention::Snoozed,
        "base recomputation side effects are not new activity"
    );
    assert_eq!(changes_recorded(&h), before, "and records no change");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the acceptance flow verifies editing, two launches, recovery, and reopening the same database"
)]
fn editable_tasks_launch_from_readiness_and_keep_their_original_definition() {
    let mut h = harness();
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("tasks.sqlite");
    h.core = Arc::new(
        Core::open(
            &path,
            deps(h.github.clone(), h.clock.clone(), h.worktrees.path()),
        )
        .unwrap(),
    );
    let fixture = h.register_clone("widgets");
    let parent = h.create("Delivery", Some(fixture.repository), None);
    let stream = h.create("Ship it", Some(fixture.repository), Some(parent));
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Ship it").unwrap();
    let number = pr.snapshot.number;
    h.github.update_pull_request(number, |pr| {
        pr.changes_requested_by = vec!["bo".to_owned()];
        pr.changes_requested_on = vec![pr.head_sha.clone()];
        pr.review_decision = Some(ReviewDecision::ChangesRequested);
    });
    let _report = h.core.sync_pull_requests();

    // Edit the shared Address review node used by the stream's attached workflow.
    let shared = h
        .core
        .shared_nodes()
        .unwrap()
        .into_iter()
        .find(|view| view.node.settings.name == "Address review")
        .unwrap()
        .node;
    let mut updated_settings = shared.settings.clone();
    updated_settings.instructions =
        "Edited review #{{pr_number}}\n{{pr_url}}\n{{stream_title}}".to_owned();
    updated_settings.prompt = Some(mergetray_core::prompts::PromptSettings {
        context: None,
        plain_text: false,
        parameters: vec![
            TaskParameter::PrNumber,
            TaskParameter::PrUrl,
            TaskParameter::StreamTitle,
        ],
        result_schema: None,
    });
    let _saved_shared = h
        .dispatch(Action::SaveSharedNode {
            node_id: Some(shared.id),
            expected_revision: Some(shared.revision),
            settings: updated_settings,
        })
        .unwrap();
    // Refresh the stream's attached workflow to pick up the updated shared node revision.
    let manual_id = h.detail(stream).attached_workflow.run.unwrap().workflow_id;
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id: manual_id,
        })
        .unwrap();

    // The attached workflow offers the matching state action for PrChangesRequested.
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.from_stream, None);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrChangesRequested);
    let action_item = detail
        .attached_workflow
        .actions
        .iter()
        .find(|item| item.label == "Address review")
        .cloned()
        .expect("Address review state action");
    let CallToAction::RunAction { action, name } = action_item.action else {
        panic!("unexpected {action_item:?}");
    };
    assert!(matches!(action.as_ref(), Action::ContinueStreamRun { .. }));
    assert_eq!(name, "Address review");

    let start = |task| {
        h.dispatch(Action::StartAgentTask {
            stream_id: stream,
            task,
            provider: SessionProvider::Codex,
            rows: 24,
            cols: 80,
        })
    };
    let _retired = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap();
    assert!(!Path::new(&environment.path).exists());
    let _continued = h.dispatch(*action).unwrap();
    let _pass = h.core.run_workflows();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let session = h
        .core
        .session_detail(run.steps.iter().find_map(|step| step.session_id).unwrap())
        .unwrap()
        .summary
        .session;
    assert!(Path::new(&environment.path).exists());
    assert_eq!(session.title, "Address review");
    let AgentTask::Definition {
        snapshot: Some(ref recorded),
        ..
    } = session.task.clone().unwrap()
    else {
        panic!("missing definition snapshot");
    };
    // The session remembers the task it was started to do.
    assert_eq!(
        h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .task,
        session.task
    );
    wait_until("the first message", || {
        !h.core.session_detail(session.id).unwrap().items.is_empty()
    });
    let first = h
        .core
        .session_detail(session.id)
        .unwrap()
        .items
        .iter()
        .find_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        first,
        format!("Edited review #{number}\n{}\nShip it", pr.snapshot.url)
    );
    assert_eq!(recorded.prompt.trim_end(), first);
    let log = h.core.action_log(20).unwrap();
    assert!(log.iter().any(
        |entry| entry.kind == "recreate_environment" && entry.status == ActionStatus::Succeeded
    ));
    let started = log
        .iter()
        .find(|entry| entry.kind == "continue_stream_run")
        .unwrap();
    assert_eq!(started.status, ActionStatus::Succeeded);

    // A pull request the stream doesn't have is refused, and the refusal logged.
    let refused = start(AgentTask::FixFailingChecks { number: 99 }).unwrap_err();
    assert_eq!(refused.to_string(), "#99 isn't this stream's pull request.");
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "start_agent_task");
    assert_eq!(log[0].status, ActionStatus::Failed);

    wait_until("task result", || {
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
    // A later edit to the shared node cannot rewrite the first session's immutable snapshot.
    let latest_shared = h
        .core
        .shared_nodes()
        .unwrap()
        .into_iter()
        .find(|view| view.node.id == shared.id)
        .unwrap()
        .node;
    let mut later_settings = latest_shared.settings.clone();
    later_settings.instructions = "New instructions".to_owned();
    let _edited_again = h
        .dispatch(Action::SaveSharedNode {
            node_id: Some(latest_shared.id),
            expected_revision: Some(latest_shared.revision),
            settings: later_settings,
        })
        .unwrap();
    h.core.shutdown();
    // Release the file's ownership lock before reopening it with the same dependencies.
    h.core = Arc::new(
        Core::open_in_memory(deps(h.github.clone(), h.clock.clone(), h.worktrees.path())).unwrap(),
    );
    h.core = Arc::new(
        Core::open(
            &path,
            deps(h.github.clone(), h.clock.clone(), h.worktrees.path()),
        )
        .unwrap(),
    );
    assert_eq!(
        h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .task,
        session.task
    );
}

#[test]
fn sync_nests_a_stacked_pull_request_under_the_one_it_builds_on() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let parent = h.create("Parent", Some(fixture.repository), None);
    let first = h.create("First", Some(fixture.repository), Some(parent));
    let second = h.create("Second", Some(fixture.repository), Some(parent));
    let top = h.create("Top", Some(fixture.repository), None);
    let elsewhere = h.create("Elsewhere", Some(fixture.repository), None);
    let mine = h.create("Mine", Some(fixture.repository), Some(elsewhere));
    for stream in [first, second, top, mine] {
        let environment = h.environment(stream);
        let _sha = commit(Path::new(&environment.path), "work");
    }
    let first_pr = h.open_pr(first, "First").unwrap();
    let second_pr = h.open_pr(second, "Second").unwrap();
    let top_pr = h.open_pr(top, "Top").unwrap();
    let mine_pr = h.open_pr(mine, "Mine").unwrap();
    // These build on the first pull request's branch.
    for pr in [&second_pr, &top_pr, &mine_pr] {
        h.github
            .update_pull_request(pr.snapshot.number, |snapshot| {
                snapshot.base_branch = first_pr.snapshot.head_branch.clone();
            });
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pr.id,
            })
            .unwrap();
    }
    let parent_of = |id: StreamId| h.detail(id).summary.stream.parent_id;

    let report = h.core.sync_due();
    assert!(report.errors.is_empty(), "{report:?}");
    // Beside the stream it builds on: nested under it.
    assert_eq!(parent_of(second), Some(first));
    assert_eq!(parent_of(top), Some(first));
    // Nested somewhere the person chose: left there.
    assert_eq!(parent_of(mine), Some(elsewhere));
    assert_eq!(parent_of(first), Some(parent));

    let moves: Vec<_> = h
        .core
        .action_log(100)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.kind == "set_parent")
        .collect();
    assert_eq!(moves.len(), 2);
    assert!(
        moves
            .iter()
            .all(|entry| entry.actor == ActorKind::Sync && entry.status == ActionStatus::Succeeded)
    );
    let quiet = h.core.sync_due();
    assert!(quiet.errors.is_empty(), "{quiet:?}");
    assert_eq!(quiet.updated, 0);

    // The first merges and GitHub moves the second onto main: it moves up
    // beside the first, under their parent.
    h.github
        .update_pull_request(first_pr.snapshot.number, |snapshot| {
            snapshot.state = PullRequestState::Merged;
        });
    h.github
        .update_pull_request(second_pr.snapshot.number, |snapshot| {
            snapshot.base_branch = "main".to_owned();
        });
    for pr in [&first_pr, &second_pr] {
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pr.id,
            })
            .unwrap();
    }
    let report = h.core.sync_due();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(parent_of(second), Some(parent));
    // Until GitHub changes its base, it stays stacked on the merged pull request.
    assert_eq!(parent_of(top), Some(first));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one pull request from blocked, through review, to merged"
)]
fn a_pull_request_awaiting_review_offers_review_and_merge_when_github_allows() {
    use mergetray_core::readiness::{CallToAction, RuleId};
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Review me", Some(fixture.repository), None);
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let pr = h.open_pr(stream, "Review me").unwrap();
    let number = pr.snapshot.number;
    let actions = |h: &Harness| h.detail(stream).summary.readiness.buttons();
    let logged = |kind, status| {
        let log = h.core.action_log(1).unwrap();
        assert_eq!(log[0].kind, kind);
        assert_eq!(log[0].status, status);
        assert_eq!(log[0].stream_id, Some(stream));
    };

    // GitHub says it's blocked: review, by an agent or a person; Merge waits.
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrAgentReviewNeeded
    );
    let offered = actions(&h);
    assert!(offered.contains(&CallToAction::RequestReview { number }));
    let merge_offered = |offered: &[CallToAction]| {
        offered.iter().any(|action| matches!(action,
            CallToAction::RunAction { action, .. } if matches!(action.as_ref(), Action::MergePullRequest { .. })))
    };
    let merge = h.detail(stream).summary.readiness.actions;
    assert!(merge.iter().any(|step| step.unavailable.as_deref() == Some("It needs an approving review")
        && matches!(&step.action, CallToAction::RunAction { action, .. } if matches!(action.as_ref(), Action::MergePullRequest { .. }))));
    let refused = ApiError::from(
        h.dispatch(Action::MergePullRequest {
            stream_id: stream,
            method: None,
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap_err(),
    );
    assert_eq!(refused.kind, ApiErrorKind::Invalid);
    logged("merge_pull_request", ActionStatus::Failed);

    // Reviewers come from the repository, without the person themself.
    assert_eq!(h.core.reviewers(stream).unwrap(), ["Hubot", "mona"]);
    let _requested = h
        .dispatch(Action::RequestReview {
            stream_id: stream,
            number,
            reviewers: vec!["@mona".to_owned(), " ".to_owned()],
        })
        .unwrap();
    assert_eq!(
        *h.github.review_requests.lock().unwrap(),
        [(number, vec!["mona".to_owned()])]
    );
    logged("request_review", ActionStatus::Succeeded);
    let requested_pr = h.detail(stream).pull_request.unwrap();
    assert_eq!(requested_pr.snapshot.review_requested_from, ["mona"]);
    // Now it waits on mona, by name.
    let waiting = h.detail(stream).summary.readiness.next_action;
    assert_eq!(waiting, format!("Wait for mona to review #{number}"));
    let nobody = ApiError::from(
        h.dispatch(Action::RequestReview {
            stream_id: stream,
            number,
            reviewers: Vec::new(),
        })
        .unwrap_err(),
    );
    assert_eq!(nobody.kind, ApiErrorKind::Invalid);
    logged("request_review", ActionStatus::Failed);

    // Someone else approves and GitHub would merge it, but mona is still
    // asked: it waits on her, and Merge is offered without leading.
    h.github.update_pull_request(number, |pr| {
        pr.merge_state = "clean".to_owned();
        pr.review_decision = Some(ReviewDecision::Approved);
        pr.approved_by = vec!["hubot".to_owned()];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let unread = h.detail(stream).summary.status.unread_sources;
    if !unread.is_empty() {
        let _read = h
            .dispatch(Action::SetSourcesRead {
                stream_id: stream,
                sources: unread,
                read: true,
            })
            .unwrap();
    }
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrAwaitingReview);
    assert_eq!(
        detail.summary.readiness.next_action,
        format!("Wait for mona to review #{number}")
    );
    assert_eq!(
        detail.summary.status.delivery,
        Some(mergetray_core::status::DeliveryPhase::InReview)
    );
    assert!(detail.summary.readiness.actions.iter().any(|step| !step.primary
        && step.unavailable.is_none()
        && matches!(&step.action, CallToAction::RunAction { action, .. } if matches!(action.as_ref(), Action::MergePullRequest { .. }))));

    // Once mona approves, Merge leads and merges it. GitHub drops a
    // reviewer's request when they review.
    h.github.update_pull_request(number, |pr| {
        pr.approved_by = vec!["hubot".to_owned(), "mona".to_owned()];
        pr.review_requested_from = Vec::new();
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrReadyToMerge
    );
    assert!(merge_offered(&actions(&h)));
    let _merged = h
        .dispatch(Action::MergePullRequest {
            stream_id: stream,
            method: None,
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap();
    logged("merge_pull_request", ActionStatus::Succeeded);
    assert_eq!(
        h.detail(stream).pull_request.unwrap().snapshot.state,
        PullRequestState::Merged
    );
    assert!(
        h.dispatch(Action::RequestReview {
            stream_id: stream,
            number,
            reviewers: vec!["mona".to_owned()]
        })
        .is_err()
    );
    logged("request_review", ActionStatus::Failed);
}

#[test]
fn merging_requires_the_recorded_head_commit() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Merge observed work", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Merge observed work").unwrap();
    for (cached_head, diagnostic) in [("old-head", "head changed"), ("", "head commit is unknown")]
    {
        h.github
            .update_pull_request(pr.snapshot.number, |snapshot| {
                snapshot.merge_state = "clean".to_owned();
                snapshot.review_decision = Some(ReviewDecision::Approved);
                snapshot.head_sha = cached_head.to_owned();
            });
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pr.id,
            })
            .unwrap();
        // A push after the displayed snapshot must not be merged using stale facts.
        h.github
            .update_pull_request(pr.snapshot.number, |snapshot| {
                snapshot.head_sha = "new-head".to_owned();
            });
        let error = h
            .dispatch(Action::MergePullRequest {
                stream_id: stream,
                method: None,
                leave_local_work: false,
                when_ready: false,
            })
            .unwrap_err();
        assert!(error.to_string().contains(diagnostic), "{error}");
        assert_eq!(
            h.github.pulls.lock().unwrap()[&pr.snapshot.number].state,
            PullRequestState::Open
        );
        let log = h.core.action_log(1).unwrap();
        assert_eq!(log[0].kind, "merge_pull_request");
        assert_eq!(log[0].status, ActionStatus::Failed);
    }
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let _merged = h
        .dispatch(Action::MergePullRequest {
            stream_id: stream,
            method: None,
            leave_local_work: false,
            when_ready: false,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).pull_request.unwrap().snapshot.state,
        PullRequestState::Merged
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Succeeded
    );
}

fn build_buttons(h: &Harness, stream: StreamId) -> usize {
    h.detail(stream)
        .summary
        .readiness
        .actions
        .iter()
        .filter(|step| {
            matches!(&step.action, CallToAction::RunAction { name, action }
                if name == "Build it" && matches!(action.as_ref(), Action::StartStreamWork { .. }))
        })
        .count()
}

#[test]
fn brand_new_untitled_stream_stays_quiet_without_disabled_actions() {
    use mergetray_core::status::InboxGroup;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("", Some(fixture.repository), None);
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.category, ReadinessCategory::Quiet);
    assert_eq!(detail.summary.status.group, Some(InboxGroup::Idle));
    assert!(detail.attached_workflow.actions.is_empty());
    assert!(detail.summary.readiness.actions.is_empty());

    // Once the stream is named, planning becomes active with enabled actions.
    let _renamed = h
        .dispatch(Action::EditStream {
            stream_id: stream,
            title: Some("Add keyboard shortcuts".to_owned()),
            intent: None,
        })
        .unwrap();
    let named = h.detail(stream);
    assert_eq!(
        named.summary.readiness.category,
        ReadinessCategory::NeedsYou
    );
    assert_eq!(named.summary.status.group, Some(InboxGroup::NeedsYou));
    assert!(
        named
            .attached_workflow
            .actions
            .iter()
            .any(|action| action.label == "Build it" && action.unavailable.is_none())
    );
}

#[test]
fn a_new_stream_stays_in_planning_until_build_it() {
    use mergetray_core::sessions::SessionState;
    use mergetray_core::stream_workflow::StreamWorkflowStage as Stage;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Plan first", Some(fixture.repository), None);
    let current = || h.detail(stream).stream_workflow.current;
    assert_eq!(current(), Some(Stage::Planning));
    assert_eq!(build_buttons(&h, stream), 1);
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Continue planning or build it"
    );

    // Talking to agents is planning, however many sessions it takes.
    for _ in 0..2 {
        let (session, _) = h.start_session(stream, "reply An idea").unwrap();
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        assert_eq!(current(), Some(Stage::Planning));
        assert_eq!(build_buttons(&h, stream), 1);
        let _read = h
            .dispatch(Action::MarkSessionReviewed {
                session_id: session.id,
            })
            .unwrap();
    }
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(readiness.next_action, "Continue planning or build it");
    assert_eq!(readiness.category, ReadinessCategory::NeedsYou);

    // Trying something out in code is still planning. The steps people use to
    // go straight to a pull request stay, with Build it beside them.
    let path = h.environment(stream).path;
    std::fs::write(Path::new(&path).join("idea.txt"), "idea\n").unwrap();
    assert_eq!(current(), Some(Stage::Planning));
    assert_eq!(build_buttons(&h, stream), 1);
    assert!(
        h.detail(stream)
            .summary
            .readiness
            .actions
            .iter()
            .any(|step| matches!(step.action, CallToAction::PreparePullRequest))
    );
    git(Path::new(&path), &["add", "idea.txt"]);
    git(Path::new(&path), &["commit", "-m", "Idea"]);
    assert_eq!(current(), Some(Stage::Planning));

    // Build it ends Planning and tells the agent to build, not plan.
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartStreamWork {
            approval_level: None,
            stream_id: stream,
            provider: SessionProvider::Codex,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("Expected a building session");
    };
    wait_until("the build prompt", || {
        h.core.session_detail(session.id).unwrap().items.iter().any(|item| matches!(&item.item, SessionItem::UserMessage { text } if text.contains("Implement the stream's intent")))
    });
    assert_eq!(
        h.detail(stream).stream_workflow.instance.unwrap().stage,
        Stage::Implement
    );
    assert_ne!(current(), Some(Stage::Planning));
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(build_buttons(&h, stream), 0);
}

#[test]
fn sync_with_pr_probes_patches_ci_and_skips_unchanged_without_full_fetch() {
    use std::sync::atomic::Ordering;

    let h = harness();
    h.github.pr_probes_enabled.store(true, Ordering::SeqCst);
    let fixture = h.register_clone("widgets");
    let stream_a = h.create("PR A", Some(fixture.repository), None);
    let stream_b = h.create("PR B", Some(fixture.repository), None);
    let pr_a = h.open_pr(stream_a, "PR A").unwrap();
    let pr_b = h.open_pr(stream_b, "PR B").unwrap();

    // Steady-state unchanged poll: 1 batched probe for both PRs, 0 full fetches, 0 actions.
    h.github.fetch_pull_request_calls.store(0, Ordering::SeqCst);
    h.github
        .probe_pull_requests_calls
        .store(0, Ordering::SeqCst);
    let actions_before = h.core.action_log(1000).unwrap().len();
    let quiet = h.core.sync_pull_requests();
    assert_eq!((quiet.checked, quiet.updated), (2, 0), "{quiet:?}");
    assert_eq!(
        h.github.probe_pull_requests_calls.load(Ordering::SeqCst),
        1,
        "both PRs in the same repo should be batched into one probe call"
    );
    assert_eq!(
        h.github.fetch_pull_request_calls.load(Ordering::SeqCst),
        0,
        "unchanged probed PRs must not trigger full fetches"
    );
    assert_eq!(h.core.action_log(1000).unwrap().len(), actions_before);

    // Volatile CI check update (does NOT bump updatedAt on GitHub): patched in-memory via probe with 0 full fetches!
    {
        let mut pulls = h.github.pulls.lock().unwrap();
        let pr = pulls.get_mut(&pr_a.snapshot.number).unwrap();
        pr.checks.state = ChecksState::Passing;
        pr.checks.passed = 2;
        pr.merge_state = "clean".to_owned();
    }
    h.github.fetch_pull_request_calls.store(0, Ordering::SeqCst);
    h.github
        .probe_pull_requests_calls
        .store(0, Ordering::SeqCst);
    let patched = h.core.sync_pull_requests();
    assert_eq!(patched.updated, 1, "{patched:?}");
    assert_eq!(h.github.probe_pull_requests_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        h.github.fetch_pull_request_calls.load(Ordering::SeqCst),
        0,
        "volatile CI/merge-state changes must be patched from probe without full fetch"
    );
    assert_eq!(
        h.detail(stream_a)
            .pull_request
            .unwrap()
            .snapshot
            .checks
            .state,
        ChecksState::Passing
    );
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].actor, ActorKind::Sync);
    assert_eq!(log[0].kind, "refresh_pull_request");

    // Non-patchable updated_at change: 1 probe + 1 full fetch (NOT 2!).
    h.github.update_pull_request(pr_b.snapshot.number, |pr| {
        pr.updated_at = "2026-09-25T12:00:00Z".to_owned();
        pr.title = "PR B updated".to_owned();
    });
    h.github.fetch_pull_request_calls.store(0, Ordering::SeqCst);
    h.github
        .probe_pull_requests_calls
        .store(0, Ordering::SeqCst);
    let full = h.core.sync_pull_requests();
    assert_eq!(full.updated, 1, "{full:?}");
    assert_eq!(h.github.probe_pull_requests_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        h.github.fetch_pull_request_calls.load(Ordering::SeqCst),
        1,
        "non-patchable change must do exactly 1 full fetch, not 2"
    );
    assert_eq!(
        h.detail(stream_b).pull_request.unwrap().snapshot.title,
        "PR B updated"
    );
}
