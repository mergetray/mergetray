//! The stream header's text and buttons agree: a step that needs you always
//! has its button first, whatever the stream's workflow offers.

use mergetray_core::pulls::{ReviewThread, ReviewThreadComment, TimelineKind};
use mergetray_core::readiness::{CallToAction, ReadinessCategory, RuleId, StreamPlace};
use mergetray_core::review_comments::{CommentSide, CommentStatus};
use mergetray_core::stream_code::CodeScope;
use mergetray_core::workflows::{StreamActionSource, StreamWorkflowAction};

use super::*;

fn attach(h: &Harness, stream: StreamId, name: &str) {
    let workflow_id = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|workflow| workflow.definition.name == name)
        .unwrap()
        .definition
        .id;
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id,
        })
        .unwrap();
    let _pass = h.core.run_workflows();
}

/// A stream whose open pull request is `change`d from one that only waits for
/// a review.
fn pull_request(h: &Harness, name: &str) -> (StreamId, u32, CloneFixture) {
    let fixture = h.register_clone(name);
    let stream = h.create("Gift cards", Some(fixture.repository), None);
    let number = h.open_pr(stream, "Gift cards").unwrap().snapshot.number;
    let head = git_output(
        &PathBuf::from(h.environment(stream).path),
        &["rev-parse", "HEAD"],
    );
    h.github
        .update_pull_request(number, |pr| pr.head_sha = head);
    refresh(h, stream);
    (stream, number, fixture)
}

fn refresh(h: &Harness, stream: StreamId) {
    let pull_request_id = h.detail(stream).pull_request.unwrap().id;
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest { pull_request_id })
        .unwrap();
}

/// The stream's leading button, checked to be its only primary one, for a step
/// that needs you by `rule`.
fn leading(h: &Harness, stream: StreamId, rule: RuleId) -> StreamWorkflowAction {
    let detail = h.detail(stream);
    let readiness = &detail.summary.readiness;
    assert_eq!(readiness.rule, rule, "{readiness:#?}");
    assert_eq!(readiness.category, ReadinessCategory::NeedsYou);
    let actions = detail.attached_workflow.actions;
    let primary: Vec<_> = actions.iter().map(|action| action.primary).collect();
    let first = actions
        .first()
        .unwrap_or_else(|| panic!("{:?} has no button", readiness.next_action))
        .clone();
    assert!(first.primary, "{rule}: {actions:#?}");
    assert_eq!(primary.iter().filter(|primary| **primary).count(), 1);
    first
}

fn thread(id: &str) -> ReviewThread {
    let created_at = "2026-09-01T10:00:00Z".to_owned();
    ReviewThread {
        id: Some(id.to_owned()),
        resolved: false,
        outdated: false,
        path: Some("a.ts".to_owned()),
        line: Some(1),
        side: Some(CommentSide::New),
        author: Some("mona".to_owned()),
        body: "Check null case.".to_owned(),
        url: None,
        created_at: created_at.clone(),
        comments: 1,
        thread_comments: vec![ReviewThreadComment {
            id: format!("{id}_root"),
            author: Some("mona".to_owned()),
            author_is_bot: false,
            body: "Check null case.".to_owned(),
            url: None,
            created_at,
            updated_at: None,
            viewer_did_author: None,
            viewer_edit: None,
        }],
        comments_complete: true,
        review_id: None,
        diff_hunk: "@@ -0,0 +1 @@\n+one".to_owned(),
    }
}

/// The #173 case: comments resolved here and not on GitHub yet.
#[test]
fn syncing_review_comments_leads_on_every_shipped_workflow() {
    let h = harness();
    let (stream, number, _fixture) = pull_request(&h, "step-sync");
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(path.join("a.ts"), "one\n").unwrap();
    git(&path, &["add", "."]);
    let head = commit(&path, "Add a.ts");
    h.github.update_pull_request(number, |pr| {
        pr.head_sha = head;
        pr.review_threads = vec![thread("one")];
        pr.unresolved_threads = 1;
    });
    refresh(&h, stream);
    let code = h.core.stream_code(stream, CodeScope::Branch).unwrap();
    let comment = code
        .unwrap()
        .files
        .into_iter()
        .flat_map(|file| file.comments)
        .next()
        .unwrap();
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: comment.id,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    for name in ["Manual", "Semi-automatic", "Teammate PR"] {
        attach(&h, stream, name);
        let button = leading(&h, stream, RuleId::PrReviewSyncPending);
        assert_eq!(
            button.source,
            StreamActionSource::NextStep {
                rule: RuleId::PrReviewSyncPending
            }
        );
        let CallToAction::RunAction { name, action } = &button.action else {
            panic!("{button:?}");
        };
        assert_eq!(*name, button.label);
        assert!(matches!(
            **action,
            Action::SyncReviewCommentsToGithub { stream_id, .. } if stream_id == stream
        ));
    }
    let CallToAction::RunAction { action, .. } =
        leading(&h, stream, RuleId::PrReviewSyncPending).action
    else {
        panic!("expected the sync action");
    };
    let _synced = h.dispatch(*action).unwrap();
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrReviewSyncPending
    );
}

/// Every pull request step: with the shipped own-stream workflows, and with
/// one that has no action for any of them.
#[test]
fn every_pull_request_step_leads_with_its_button() {
    type Change = fn(&mut PullRequestSnapshot);
    // The step, how the pull request gets there, its button from Manual and
    // Semi-automatic, and its button without either.
    let steps: [(RuleId, Change, &str, &str); 8] = [
        (
            RuleId::PrConflicts,
            |pr| pr.mergeable = Mergeability::Conflicting,
            "Resolve conflicts",
            "Open #1 on GitHub",
        ),
        (
            RuleId::PrChecksFailing,
            |pr| pr.checks.state = ChecksState::Failing,
            "Fix failing checks",
            "Open #1 on GitHub",
        ),
        (
            RuleId::PrChangesRequested,
            |pr| pr.changes_requested_by = vec!["mona".to_owned()],
            "Address review",
            "Open Code",
        ),
        (
            RuleId::PrReviewCommentsOpen,
            |pr| pr.unresolved_threads = 1,
            "Address review",
            "Open Code",
        ),
        (
            RuleId::PrDraft,
            |pr| pr.is_draft = true,
            "Ready for review",
            "Ready for review",
        ),
        (
            RuleId::PrAgentReviewNeeded,
            |_| {},
            "Agent review",
            "Open Workflow",
        ),
        (
            RuleId::PrMergeQueueRejected,
            |pr| {
                pr.timeline = vec![mergetray_core::pulls::PullRequestTimelineItem {
                    kind: TimelineKind::RemovedFromMergeQueue,
                    actor: Some("github-merge-queue".to_owned()),
                    actor_is_bot: true,
                    merge_queue_removal_reason: Some("failed_checks".to_owned()),
                    ..Default::default()
                }];
            },
            "Open #1 on GitHub",
            "Open #1 on GitHub",
        ),
        (
            RuleId::PrReviewRequestedFromYou,
            |pr| {
                pr.viewer_is_author = false;
                pr.review_requested_from_viewer = true;
            },
            "Open #1 on GitHub",
            "Review PR",
        ),
    ];
    let h = harness();
    let (stream, number, _fixture) = pull_request(&h, "step-pull-request");
    let plain = h.detail(stream).pull_request.unwrap().snapshot;
    for (name, own) in [
        ("Manual", true),
        ("Semi-automatic", true),
        ("Teammate PR", false),
    ] {
        h.github
            .update_pull_request(number, |pr| *pr = plain.clone());
        refresh(&h, stream);
        attach(&h, stream, name);
        for (rule, change, with_action, without) in steps {
            h.github.update_pull_request(number, |pr| {
                *pr = plain.clone();
                change(pr);
            });
            refresh(&h, stream);
            assert_eq!(
                leading(&h, stream, rule).label,
                if own { with_action } else { without },
                "{name}: {rule}"
            );
        }
    }
}

/// Left open by #172: local comments while the pull request is open.
#[test]
fn open_local_comments_lead_while_the_pull_request_is_open() {
    let h = harness();
    let (stream, _number, _fixture) = pull_request(&h, "step-local-comments");
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(path.join("a.ts"), "one\n").unwrap();
    let _comment = h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "one".to_owned(),
            body: "Local note.".to_owned(),
        })
        .unwrap();
    std::fs::remove_file(path.join("a.ts")).unwrap();
    for name in ["Manual", "Semi-automatic"] {
        attach(&h, stream, name);
        let button = leading(&h, stream, RuleId::LocalCommentsOpen);
        assert_eq!(button.label, "Address new findings", "{name}");
        assert_eq!(button.unavailable, None, "{name}");
    }
    attach(&h, stream, "Teammate PR");
    assert!(matches!(
        leading(&h, stream, RuleId::LocalCommentsOpen).action,
        CallToAction::OpenPlace {
            place: StreamPlace::Code,
            ..
        }
    ));

    // The button works with the pull request open, and it's the Code tab's too.
    attach(&h, stream, "Manual");
    let CallToAction::RunAction { action, .. } =
        leading(&h, stream, RuleId::LocalCommentsOpen).action
    else {
        panic!("expected an action");
    };
    let [
        CallToAction::RunAction {
            action: in_code, ..
        },
    ] = &h.detail(stream).local_comment_actions[..]
    else {
        panic!("expected one Code tab action");
    };
    assert_eq!(*in_code, action);
    let _started = h.dispatch(*action).unwrap();
}

#[test]
fn a_missing_worktree_leads_with_where_to_fix_it() {
    let h = harness();
    let (stream, _number, _fixture) = pull_request(&h, "step-worktree");
    std::fs::remove_dir_all(h.environment(stream).path).unwrap();
    assert!(matches!(
        leading(&h, stream, RuleId::WorktreeBroken).action,
        CallToAction::OpenPlace {
            place: StreamPlace::Worktree,
            ..
        }
    ));
}

/// A step that doesn't need you adds no button of its own.
#[test]
fn waiting_adds_no_button() {
    let h = harness();
    let (stream, number, _fixture) = pull_request(&h, "step-waiting");
    h.github
        .update_pull_request(number, |pr| pr.checks.state = ChecksState::Pending);
    refresh(&h, stream);
    let detail = h.detail(stream);
    assert_eq!(
        detail.summary.readiness.category,
        ReadinessCategory::Waiting
    );
    assert!(
        !detail
            .attached_workflow
            .actions
            .iter()
            .any(|action| matches!(action.source, StreamActionSource::NextStep { .. }))
    );
}

/// #296: fixes pushed and threads resolved, the reviewer's verdict still
/// stands. Waiting on them, the header leads with asking them to look again.
#[test]
fn waiting_on_a_re_review_leads_with_asking_for_it() {
    let h = harness();
    let (stream, number, _fixture) = pull_request(&h, "step-re-review");
    let requested = |pr: &mut PullRequestSnapshot, by: &str| {
        pr.review_decision = Some(ReviewDecision::ChangesRequested);
        pr.changes_requested_by = vec![by.to_owned()];
        pr.changes_requested_on = vec!["0000000000000000000000000000000000000000".to_owned()];
        pr.changes_requested_at = vec!["2026-09-01T10:00:00Z".to_owned()];
        pr.bot_reviewers = vec!["coderabbitai".to_owned()];
    };
    h.github
        .update_pull_request(number, |pr| requested(pr, "coderabbitai"));
    refresh(&h, stream);
    for name in ["Manual", "Semi-automatic", "Teammate PR"] {
        attach(&h, stream, name);
        let detail = h.detail(stream);
        let readiness = &detail.summary.readiness;
        assert_eq!(readiness.rule, RuleId::PrAwaitingReReview, "{name}");
        assert_eq!(readiness.category, ReadinessCategory::Waiting);
        let actions = &detail.attached_workflow.actions;
        let first = actions.first().unwrap();
        assert_eq!(
            first.label, "Ask coderabbitai to re-review",
            "{name}: {actions:#?}"
        );
        assert!(first.primary, "{name}");
        assert_eq!(actions.iter().filter(|action| action.primary).count(), 1);
    }
    let CallToAction::RunAction { action, .. } =
        h.detail(stream).attached_workflow.actions[0].action.clone()
    else {
        panic!("expected an action");
    };
    let _asked = h.dispatch(*action).unwrap();
    assert_eq!(
        *h.github.pull_comments.lock().unwrap(),
        [(number, "@coderabbitai review".to_owned())]
    );
    // Once GitHub shows the ask, it isn't offered again: each comment would
    // start another review run.
    h.github.update_pull_request(number, |pr| {
        pr.timeline = vec![mergetray_core::pulls::PullRequestTimelineItem {
            kind: TimelineKind::Comment,
            occurred_at: "2026-09-01T11:00:00Z".to_owned(),
            body: "@coderabbitai review".to_owned(),
            ..Default::default()
        }];
    });
    refresh(&h, stream);
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrAwaitingReReview);
    let actions = &detail.attached_workflow.actions;
    assert!(
        !actions
            .iter()
            .any(|action| action.label == "Ask coderabbitai to re-review"),
        "{actions:#?}"
    );
    assert!(!actions.iter().any(|action| action.primary), "{actions:#?}");

    // A person is asked through GitHub's re-request.
    h.github
        .update_pull_request(number, |pr| requested(pr, "mona"));
    refresh(&h, stream);
    let detail = h.detail(stream);
    let first = detail.attached_workflow.actions.first().unwrap().clone();
    assert_eq!(first.label, "Request re-review");
    assert!(first.primary);
    let CallToAction::RunAction { action, .. } = first.action else {
        panic!("expected an action");
    };
    let _asked = h.dispatch(*action).unwrap();
    assert!(
        h.github
            .review_requests
            .lock()
            .unwrap()
            .contains(&(number, vec!["mona".to_owned()]))
    );
    // GitHub lists mona as requested now, so that's not offered again.
    h.github.update_pull_request(number, |pr| {
        pr.review_requested_from = vec!["mona".to_owned()];
    });
    refresh(&h, stream);
    let detail = h.detail(stream);
    let actions = &detail.attached_workflow.actions;
    assert!(
        !actions
            .iter()
            .any(|action| action.label == "Request re-review"),
        "{actions:#?}"
    );
    assert!(!actions.iter().any(|action| action.primary), "{actions:#?}");
}
