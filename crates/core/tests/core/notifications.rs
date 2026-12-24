//! Which streams newly need you, for system notifications.

use mergetray_core::notifications::{NeedsYou, NeedsYouWatch, needs_you_count};
use mergetray_core::sessions::SessionState;

use super::*;

fn look(h: &Harness, watch: &mut NeedsYouWatch) -> Vec<NeedsYou> {
    watch.observe(&h.core.list_streams().unwrap())
}

fn request_review(h: &Harness, stream: StreamId) -> u32 {
    let environment = h.environment(stream);
    let _sha = commit(Path::new(&environment.path), "work");
    let number = h.open_pr(stream, "Please review").unwrap().snapshot.number;
    h.github.update_pull_request(number, |pr| {
        pr.viewer_is_author = false;
        pr.review_requested_from_viewer = true;
    });
    let _report = h.core.sync_pull_requests();
    number
}

#[test]
fn a_closed_pr_update_is_unread_without_needing_you() {
    let h = harness();
    let fixture = h.register_clone("closed-pr");
    let stream = h.create("PR", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "PR").unwrap();
    let mut watch = NeedsYouWatch::default();
    assert!(look(&h, &mut watch).is_empty());
    h.github
        .update_pull_request(pr.snapshot.number, |pr| pr.state = PullRequestState::Closed);
    let _report = h.core.sync_pull_requests();
    // News marks it bold; with nothing to do, it neither needs you nor notifies.
    assert_eq!(h.detail(stream).summary.unread_sources.len(), 1);
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 0);
    assert!(look(&h, &mut watch).is_empty());
}

#[test]
fn dock_count_excludes_working_and_idle_merged_streams() {
    use mergetray_core::status::InboxGroup;

    let h = harness();
    let fixture = h.register_clone("dock");
    let stream = h.create("PR", Some(fixture.repository), None);
    let _number = request_review(&h, stream);
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 1);

    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::Working)
    );
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 0);

    let stream = h.create("Merged PR", Some(fixture.repository), None);
    let number = request_review(&h, stream);
    h.github
        .update_pull_request(number, |pr| pr.state = PullRequestState::Merged);
    let _report = h.core.sync_pull_requests();
    let _read = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: h.detail(stream).summary.unread_sources,
            read: true,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::Idle)
    );
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 0);
}

#[test]
fn an_agent_answer_on_a_pr_waiting_for_checks_needs_you_until_handled() {
    use mergetray_core::status::InboxGroup;

    let h = harness();
    let fixture = h.register_clone("waiting");
    let stream = h.create("PR", Some(fixture.repository), None);
    let number = h.open_pr(stream, "PR").unwrap().snapshot.number;
    h.github
        .update_pull_request(number, |pr| pr.checks.state = ChecksState::Pending);
    let _report = h.core.sync_pull_requests();
    let mut watch = NeedsYouWatch::default();
    let _baseline = look(&h, &mut watch);

    let (session, _) = h.start_session(stream, "reply I opened the PR").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let summary = h.detail(stream).summary;
    assert_eq!(summary.status.group, Some(InboxGroup::NeedsYou));
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 1);
    assert_eq!(look(&h, &mut watch).len(), 1);

    // Reading it changes nothing but bold, and doesn't notify again.
    let _read = h
        .dispatch(Action::SetSourcesRead {
            stream_id: stream,
            sources: summary.unread_sources,
            read: true,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::NeedsYou)
    );
    assert!(look(&h, &mut watch).is_empty());

    // Handled, the stream waits on its checks.
    let _reviewed = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.status.group,
        Some(InboxGroup::Waiting)
    );
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 0);

    // Checks settle, so it's your turn again.
    h.github
        .update_pull_request(number, |pr| pr.checks.state = ChecksState::Passing);
    let _report = h.core.sync_pull_requests();
    assert_eq!(needs_you_count(&h.core.list_streams().unwrap()), 1);
    assert_eq!(look(&h, &mut watch).len(), 1);
}
