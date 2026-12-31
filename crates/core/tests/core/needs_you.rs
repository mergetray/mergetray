//! Needs you lasts until you act. Opening a stream marks what's there read,
//! which only stops it being bold: it never moves the stream out of Needs you.

use mergetray_core::actions::ActionStatus;
use mergetray_core::ids::SessionId;
use mergetray_core::prompts::AgentTask;
use mergetray_core::pulls::{PullRequestTimelineItem, TimelineKind};
use mergetray_core::readiness::{ReadinessCategory, RuleId};
use mergetray_core::sessions::{SessionProvider, SessionState};
use mergetray_core::status::InboxGroup;

use super::*;

fn comment(id: &str, at: &str, author: &str, yours: bool) -> PullRequestTimelineItem {
    PullRequestTimelineItem {
        kind: TimelineKind::Comment,
        id: Some(id.to_owned()),
        text: format!("{author} commented"),
        occurred_at: at.to_owned(),
        url: Some(format!("https://github.com/acme/widgets/pull/1#{id}")),
        actor: Some(author.to_owned()),
        body: "Why this way?".to_owned(),
        viewer_did_author: Some(yours),
        ..PullRequestTimelineItem::default()
    }
}

fn stream_with_pull_request(h: &Harness, number: u32) -> StreamId {
    let _sync = h.core.sync_pull_requests();
    h.core
        .list_streams()
        .unwrap()
        .into_iter()
        .map(|summary| summary.stream.id)
        .find(|id| {
            h.detail(*id)
                .pull_request
                .is_some_and(|pull| pull.snapshot.number == number)
        })
        .unwrap()
}

/// Marks everything in the stream read, as opening it does.
fn read_everything(h: &Harness, stream: StreamId) {
    let sources = h.detail(stream).summary.unread_sources;
    if !sources.is_empty() {
        let _read = h
            .dispatch(Action::SetSourcesRead {
                stream_id: stream,
                sources,
                read: true,
            })
            .unwrap();
    }
    assert!(h.detail(stream).summary.unread_sources.is_empty());
}

#[test]
fn a_comment_on_your_pull_request_needs_you_until_you_answer_or_dismiss_it() {
    let h = harness();
    let _fixture = h.register_clone("widgets");
    let number = h
        .github
        .add_pull_request("fix/typo", "main", "Fix a typo", false);
    let stream = stream_with_pull_request(&h, number);
    h.github.update_pull_request(number, |pr| {
        pr.timeline
            .push(comment("IC_1", "2027-06-01T00:00:00Z", "ana", false));
    });
    let _sync = h.core.sync_pull_requests();
    let needs_you = |h: &Harness| {
        let summary = h.detail(stream).summary;
        (
            summary.readiness.rule,
            summary.readiness.category,
            summary.status.group,
        )
    };
    let waiting = (
        RuleId::PrCommentAwaitsYou,
        ReadinessCategory::NeedsYou,
        Some(InboxGroup::NeedsYou),
    );
    assert_eq!(needs_you(&h), waiting);
    assert_eq!(
        h.detail(stream).summary.readiness.next_action,
        "Answer ana on #1"
    );

    // Seeing it isn't handling it.
    read_everything(&h, stream);
    assert_eq!(needs_you(&h), waiting);

    // Only a comment GitHub reported on this stream's pull request.
    for (number, comment_id) in [(number, "IC_404"), (number + 1, "IC_1")] {
        let error = h
            .dispatch(Action::SetPullRequestCommentState {
                stream_id: stream,
                number,
                comment_id: comment_id.to_owned(),
                dismissed: true,
            })
            .unwrap_err();
        assert_eq!(ApiError::from(error).kind, ApiErrorKind::NotFound);
    }
    assert_eq!(needs_you(&h), waiting);

    let outcome = h
        .dispatch(Action::SetPullRequestCommentState {
            stream_id: stream,
            number,
            comment_id: "IC_1".to_owned(),
            dismissed: true,
        })
        .unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::PullRequestCommentStateSet {
            dismissed: true,
            ..
        }
    ));
    assert_ne!(needs_you(&h).0, RuleId::PrCommentAwaitsYou);
    let log = h.log("set_pull_request_comment_state");
    assert_eq!(log.len(), 3);
    assert_eq!(
        log.iter()
            .filter(|record| record.status == ActionStatus::Failed)
            .count(),
        2
    );
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| event.payload.kind() == "pull_request_comment_state_changed")
    );

    // Brought back, it waits again; answering it on GitHub settles it.
    let _back = h
        .dispatch(Action::SetPullRequestCommentState {
            stream_id: stream,
            number,
            comment_id: "IC_1".to_owned(),
            dismissed: false,
        })
        .unwrap();
    assert_eq!(needs_you(&h), waiting);
    h.github.update_pull_request(number, |pr| {
        pr.timeline
            .push(comment("IC_2", "2027-06-02T00:00:00Z", "tester", true));
    });
    let _sync = h.core.sync_pull_requests();
    assert_ne!(needs_you(&h).0, RuleId::PrCommentAwaitsYou);
}

#[test]
fn an_agent_answer_needs_you_until_you_handle_it_not_when_you_read_it() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Odds and ends", Some(fixture.repository), None);
    let rule = |h: &Harness| h.detail(stream).summary.readiness.rule;

    let (session, _) = h.start_session(stream, "edit README.md").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(rule(&h), RuleId::SessionFinished);
    assert!(!h.detail(stream).summary.unread_sources.is_empty());

    read_everything(&h, stream);
    assert_eq!(rule(&h), RuleId::SessionFinished);
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::NeedsYou)
    );

    // A follow-up handles the answer it follows; its own answer waits again.
    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert!(h.session(session.id).summary.reviewed);

    let _sent = h.follow_up(session.id, "reply again").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(rule(&h), RuleId::SessionFinished);
    let _reviewed = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    assert_ne!(rule(&h), RuleId::SessionFinished);
    assert_ne!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::NeedsYou)
    );
}

/// The sessions a `SessionReviewed` event on the stream names.
fn reviewed_sessions(h: &Harness, stream: StreamId) -> Vec<SessionId> {
    h.detail(stream)
        .events
        .iter()
        .filter_map(|event| match event.payload {
            EventPayload::SessionReviewed { session_id, .. } => Some(session_id),
            _ => None,
        })
        .collect()
}

#[test]
fn creating_a_pull_request_handles_the_agents_answer() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Odds and ends", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "edit README.md").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    // An ended session's answer is left as it was.
    let (ended, _) = h.start_session(stream, "reply aside").unwrap();
    let _idle = h.wait_for_state(ended.id, SessionState::Idle);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: ended.id,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::SessionFinished
    );
    let path = PathBuf::from(h.detail(stream).environment.unwrap().environment.path);
    std::fs::write(path.join("README.md"), "updated\n").unwrap();

    let _created = h
        .dispatch(Action::CreatePullRequest {
            stream_id: stream,
            title: "Edit the README".to_owned(),
            body: String::new(),
            draft: false,
            commit_remaining: true,
        })
        .unwrap();
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::SessionFinished
    );
    assert!(h.session(session.id).summary.reviewed);
    assert!(!h.session(ended.id).summary.reviewed);
    assert_eq!(reviewed_sessions(&h, stream), vec![session.id]);
    let log = h.log("create_pull_request");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

#[test]
fn updating_a_pull_request_handles_the_agents_answer_but_not_a_review() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Odds and ends", Some(fixture.repository), None);
    let pull = h.open_pr(stream, "Odds and ends").unwrap();
    let number = pull.snapshot.number;
    let path = PathBuf::from(h.detail(stream).environment.unwrap().environment.path);
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    h.github.update_pull_request(number, |pr| {
        pr.head_sha = head.trim().to_owned();
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    let (session, _) = h.start_session(stream, "edit README.md").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let ActionOutcome::SessionStarted {
        session: review, ..
    } = h
        .dispatch(Action::StartAgentTask {
            stream_id: stream,
            task: AgentTask::ReviewPullRequest { number },
            provider: SessionProvider::Codex,
            rows: 30,
            cols: 100,
        })
        .unwrap()
    else {
        panic!("expected a PR review session");
    };
    let _idle = h.wait_for_state(review.id, SessionState::Idle);
    assert!(!h.session(session.id).summary.reviewed);
    std::fs::write(path.join("README.md"), "updated\n").unwrap();

    let _updated = h
        .dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: "Edit the README".to_owned(),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap();
    assert!(h.session(session.id).summary.reviewed);
    // The agent's review of the pull request still waits for you.
    assert!(!h.session(review.id).summary.reviewed);
    assert_eq!(reviewed_sessions(&h, stream), vec![session.id]);
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::SessionFinished
    );
    let log = h.log("update_pull_request");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

#[test]
fn a_done_stream_with_new_output_stays_out_of_needs_you() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Odds and ends", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "edit README.md").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    let status = h.detail(stream).summary.status;
    // Still bold, but not in the inbox.
    assert!(!status.unread_sources.is_empty());
    assert_eq!(status.group, Some(InboxGroup::Idle));
    assert!(!status.in_inbox);
}

#[test]
fn local_agent_review_status_clears_after_follow_up_work_approval_or_merge() {
    use mergetray_core::pulls::{PullRequestState, ReviewState};

    let h = harness();
    let fixture = h.register_clone("widgets");
    git(&fixture.seed, &["checkout", "-q", "-b", "ana/review-clear"]);
    let head = commit(&fixture.seed, "teammate change");
    git(&fixture.seed, &["push", "-q", "origin", "ana/review-clear"]);
    let number = h
        .github
        .add_pull_request("ana/review-clear", "main", "Teammate change", false);
    h.github.update_pull_request(number, |pr| {
        pr.author = Some("ana".to_owned());
        pr.viewer_is_author = false;
        pr.review_requested_from_viewer = true;
        pr.head_sha.clone_from(&head);
    });
    let stream = stream_with_pull_request(&h, number);
    let start_review = || {
        h.clock.advance_millis(10);
        let ActionOutcome::SessionStarted { session, .. } = h
            .dispatch(Action::StartAgentTask {
                stream_id: stream,
                task: AgentTask::ReviewPullRequest { number },
                provider: SessionProvider::Codex,
                rows: 30,
                cols: 100,
            })
            .unwrap()
        else {
            panic!("expected a PR review session");
        };
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
    };
    let assert_cleared = |rule: RuleId, group: InboxGroup| {
        let summary = h.detail(stream).summary;
        assert_eq!(summary.readiness.rule, rule);
        assert_eq!(summary.status.group, Some(group));
        assert!(
            summary
                .status
                .pending_actions
                .iter()
                .all(|action| action.rule != RuleId::AgentReviewFinished)
        );
    };
    let mark_reviewed = |session_id: SessionId| {
        let _reviewed = h
            .dispatch(Action::MarkSessionReviewed { session_id })
            .unwrap();
    };

    // 1. Fresh local agent review surfaces as AgentReviewFinished.
    start_review();
    let summary = h.detail(stream).summary;
    assert_eq!(summary.readiness.rule, RuleId::AgentReviewFinished);
    assert_eq!(
        summary.readiness.next_action,
        format!("Read Codex's review of #{number}")
    );

    // 2. Approving the PR on GitHub clears it; reopening the request brings it back.
    h.github.update_pull_request(number, |pr| {
        pr.review_requested_from_viewer = false;
        pr.viewer_review = Some(ReviewState::Approved);
    });
    let _sync = h.core.sync_pull_requests();
    assert_cleared(RuleId::PrYouApproved, InboxGroup::Waiting);
    h.github.update_pull_request(number, |pr| {
        pr.review_requested_from_viewer = true;
        pr.viewer_review = None;
    });
    let _sync = h.core.sync_pull_requests();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::AgentReviewFinished
    );

    // 3. A newer follow-up session supersedes the older review session.
    h.clock.advance_millis(10);
    let (follow_up, _) = h
        .start_session(stream, "reply Checked the edge case")
        .unwrap();
    let _idle = h.wait_for_state(follow_up.id, SessionState::Idle);
    mark_reviewed(follow_up.id);
    assert_cleared(RuleId::PrReviewRequestedFromYou, InboxGroup::NeedsYou);

    // 4. Continuing an earlier session after a later review also clears the review.
    start_review();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::AgentReviewFinished
    );
    h.clock.advance_millis(10);
    let _sent = h.follow_up(follow_up.id, "reply Follow-up work").unwrap();
    let _idle = h.wait_for_state(follow_up.id, SessionState::Idle);
    mark_reviewed(follow_up.id);
    assert_cleared(RuleId::PrReviewRequestedFromYou, InboxGroup::NeedsYou);

    // 5. Merging the PR clears AgentReviewFinished even with no follow-up session.
    start_review();
    h.github
        .update_pull_request(number, |pr| pr.state = PullRequestState::Merged);
    let _sync = h.core.sync_pull_requests();
    assert_cleared(RuleId::PrMerged, InboxGroup::Idle);
}
