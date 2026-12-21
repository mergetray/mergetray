use super::*;
use mergetray_core::sessions::SessionState;

#[test]
fn reading_captures_exact_outputs_without_reviewing_or_answering_other_work() {
    let mut h = harness();
    let database = h.worktrees.path().join("reading.sqlite");
    tasks::reopen(&mut h, &database);
    let parent = h.create("Parent", None, None);
    let stream = h.create("Conversation", None, Some(parent));
    let (session, _) = h.start_session(stream, "reply first").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let captured = h.detail(stream).summary.unread_sources;
    assert_eq!(captured.len(), 1);
    assert!(h.detail(parent).summary.unread_sources.is_empty());
    let _sent = h.follow_up(session.id, "reply second").unwrap();
    wait_until("second output", || {
        let detail = h.core.session_detail(session.id).unwrap();
        detail.turns.len() == 2 && detail.summary.session.state == SessionState::Idle
    });
    let (other, _) = h.start_session(stream, "reply unrelated").unwrap();
    let _idle = h.wait_for_state(other.id, SessionState::Idle);
    let action = Action::SetSourcesRead {
        stream_id: stream,
        sources: captured.clone(),
        read: true,
    };
    let _read = h.dispatch(action.clone()).unwrap();
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 2);
    let saved = h.core.session_detail(session.id).unwrap().summary.session;
    assert!(saved.reviewed_turn_id.is_none());
    assert!(
        h.detail(stream)
            .actions
            .iter()
            .any(|record| record.arguments == serde_json::to_value(&action).unwrap())
    );
    let _sent = h.follow_up(session.id, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _stopped = h.wait_for_state(session.id, SessionState::Interrupted);
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 2);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: other.id,
        })
        .unwrap();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    tasks::reopen(&mut h, &database);
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 2);
    assert!(
        h.detail(stream)
            .summary
            .status
            .unread_sessions
            .contains(&other.id)
    );
    let _unread = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: captured,
            read: false,
        })
        .unwrap();
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 3);
    assert!(
        h.dispatch(Action::SetSourcesRead {
            stream_id: parent,
            sources: h.detail(stream).summary.unread_sources,
            read: true
        })
        .is_err()
    );
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 3);
    assert_eq!(
        h.detail(parent).actions.first().unwrap().status,
        ActionStatus::Failed
    );
}

#[test]
fn pr_reading_ignores_polling_and_does_not_resolve_failing_checks() {
    let h = harness();
    let fixture = h.register_clone("reading-pr");
    let stream = h.create("PR", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "PR").unwrap();
    assert!(h.detail(stream).summary.unread_sources.is_empty());
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.title = "Renamed".into();
        pr.updated_at = "2026-10-25T10:00:00Z".into();
    });
    let _report = h.core.sync_pull_requests();
    assert!(h.detail(stream).summary.unread_sources.is_empty());
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.checks.failing = vec!["test".into()];
    });
    let _report = h.core.sync_pull_requests();
    let captured = h.detail(stream).summary.unread_sources;
    assert_eq!(captured.len(), 1);
    let _report = h.core.sync_pull_requests();
    assert_eq!(h.detail(stream).summary.unread_sources, captured);
    let _read = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: captured,
            read: true,
        })
        .unwrap();
    assert!(h.detail(stream).summary.unread_sources.is_empty());
    assert!(h.detail(stream).pull_request_needs_you);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.review_requested_from_viewer = true;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let _read = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: h.detail(stream).summary.unread_sources,
            read: true,
        })
        .unwrap();
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.base_branch = "release".into();
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 1);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(mergetray_core::status::InboxGroup::NeedsYou)
    );
    let _read = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: h.detail(stream).summary.unread_sources,
            read: true,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(mergetray_core::status::InboxGroup::Idle)
    );
}

#[test]
fn archiving_settles_earlier_news_but_later_news_returns_to_the_inbox() {
    let h = harness();
    let fixture = h.register_clone("reading-archived");
    let stream = h.create("PR", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "PR").unwrap();
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.checks.failing = vec!["test".into()];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 1);
    assert!(h.detail(stream).summary.status.in_inbox);

    h.clock.advance_millis(1_000);
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    let archived = h.detail(stream).summary;
    // Reading is separate from closing: the update stays unread, but the
    // archive settled it, so it no longer holds the stream in the inbox.
    assert_eq!(archived.unread_sources.len(), 1);
    assert!(!archived.status.in_inbox);

    h.clock.advance_millis(1_000);
    h.github.update_pull_request(pr.snapshot.number, |pr| {
        pr.state = PullRequestState::Closed;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let news = h.detail(stream).summary;
    assert_eq!(news.unread_sources.len(), 2);
    assert!(news.status.in_inbox);
    assert_eq!(
        news.status.group,
        Some(mergetray_core::status::InboxGroup::NeedsYou)
    );

    // Changing only why it closed doesn't settle the later news.
    let closed_at = news.stream.closure.unwrap().closed_at;
    h.clock.advance_millis(1_000);
    let _cancelled = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Cancelled,
        })
        .unwrap();
    let recategorized = h.detail(stream).summary;
    let closure = recategorized.stream.closure.unwrap();
    assert_eq!(
        closure.reason,
        Some(mergetray_core::domain::ClosureReason::Cancelled)
    );
    assert_eq!(closure.closed_at, closed_at);
    assert!(recategorized.status.in_inbox);
}
