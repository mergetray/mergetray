//! Changing the stream's pull request from its page: title and description,
//! draft, closed and open, and pushing new commits to it.

use mergetray_core::actions::ActionStatus;
use mergetray_core::pulls::{PullRequestChange, PullRequestState};

use super::*;

fn snapshot(h: &Harness, stream: StreamId) -> PullRequestSnapshot {
    h.detail(stream).pull_request.unwrap().snapshot
}

fn last_log(h: &Harness) -> (String, ActionStatus) {
    let entry = h.core.action_log(1).unwrap().remove(0);
    (entry.kind, entry.status)
}

fn changes(h: &Harness, stream: StreamId) -> Vec<PullRequestChange> {
    h.detail(stream)
        .events
        .iter()
        .filter_map(|event| match &event.payload {
            EventPayload::PullRequestChanged { changes, .. } => Some(changes.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn editing_refuses_to_overwrite_a_description_that_changed_on_github() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Race", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Race").unwrap();
    let number = pr.snapshot.number;
    // Someone edits the description on GitHub after MergeTray last looked.
    h.github
        .update_pull_request(number, |pr| pr.body = "Their version".to_owned());

    let error = ApiError::from(
        h.dispatch(Action::EditPullRequest {
            stream_id: stream,
            number,
            title: "Race".to_owned(),
            body: "My version".to_owned(),
            from_title: "Race".to_owned(),
            from_body: String::new(),
        })
        .unwrap_err(),
    );
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(error.message.contains("changed on GitHub"), "{error:?}");
    assert_eq!(
        h.github.pulls.lock().unwrap()[&number].body,
        "Their version"
    );
    assert_eq!(
        last_log(&h),
        ("edit_pull_request".to_owned(), ActionStatus::Failed)
    );

    // A title someone else changed is protected the same way.
    h.github
        .update_pull_request(number, |pr| pr.title = "Their title".to_owned());
    assert!(
        h.dispatch(Action::EditPullRequest {
            stream_id: stream,
            number,
            title: "My title".to_owned(),
            body: "Their version".to_owned(),
            from_title: "Race".to_owned(),
            from_body: "Their version".to_owned(),
        })
        .is_err()
    );
    assert_eq!(h.github.pulls.lock().unwrap()[&number].title, "Their title");
}

#[test]
fn a_pull_request_closes_and_reopens() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Close", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Close").unwrap();
    let number = pr.snapshot.number;

    let open_again = ApiError::from(
        h.dispatch(Action::ReopenPullRequest { stream_id: stream })
            .unwrap_err(),
    );
    assert!(
        open_again.message.contains("isn't closed"),
        "{open_again:?}"
    );

    let _closed = h
        .dispatch(Action::ClosePullRequest { stream_id: stream })
        .unwrap();
    assert_eq!(
        h.github.pulls.lock().unwrap()[&number].state,
        PullRequestState::Closed
    );
    assert_eq!(snapshot(&h, stream).state, PullRequestState::Closed);
    assert_eq!(
        last_log(&h),
        ("close_pull_request".to_owned(), ActionStatus::Succeeded)
    );
    assert!(
        h.dispatch(Action::ClosePullRequest { stream_id: stream })
            .is_err()
    );

    let _reopened = h
        .dispatch(Action::ReopenPullRequest { stream_id: stream })
        .unwrap();
    assert_eq!(snapshot(&h, stream).state, PullRequestState::Open);
    let seen = changes(&h, stream);
    assert!(seen.contains(&PullRequestChange::Closed), "{seen:?}");
    assert!(seen.contains(&PullRequestChange::Reopened), "{seen:?}");
    assert_eq!(
        last_log(&h),
        ("reopen_pull_request".to_owned(), ActionStatus::Succeeded)
    );
}

#[test]
fn updating_commits_what_is_here_and_pushes_it_to_the_pull_request() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Update", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Update").unwrap();
    let number = pr.snapshot.number;
    let environment = h.environment(stream);
    let worktree = Path::new(&environment.path);
    std::fs::write(worktree.join("fix.ts"), "fixed\n").unwrap();

    // Uncommitted work needs a message.
    let unnamed = ApiError::from(
        h.dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: " ".to_owned(),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap_err(),
    );
    assert!(unnamed.message.contains("message"), "{unnamed:?}");

    let _updated = h
        .dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: "Address review".to_owned(),
            body: "Trim saved carts.".to_owned(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap();
    assert_eq!(git_output(worktree, &["status", "--porcelain"]), "");
    assert_eq!(
        git_output(worktree, &["log", "-1", "--format=%s%n%b"]).trim(),
        "Address review\nTrim saved carts."
    );
    let head = git_output(worktree, &["rev-parse", "HEAD"]);
    let remote = git_output(worktree, &["ls-remote", "origin", &environment.branch]);
    assert!(remote.starts_with(head.trim()), "{remote}");
    assert_eq!(
        last_log(&h),
        ("update_pull_request".to_owned(), ActionStatus::Succeeded)
    );
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::ChangesCommitted { .. }))
    );

    // Committed but not pushed: it pushes without asking for a message.
    h.github
        .update_pull_request(number, |pr| head.trim().clone_into(&mut pr.head_sha));
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let next = commit(worktree, "Follow-up");
    let _pushed = h
        .dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: String::new(),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap();
    let remote = git_output(worktree, &["ls-remote", "origin", &environment.branch]);
    assert!(remote.starts_with(&next), "{remote}");

    // Nothing here the pull request doesn't have.
    h.github
        .update_pull_request(number, |pr| pr.head_sha.clone_from(&next));
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    let nothing = ApiError::from(
        h.dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: "Nothing".to_owned(),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap_err(),
    );
    assert!(nothing.message.contains("Nothing to push"), "{nothing:?}");
    assert_eq!(
        last_log(&h),
        ("update_pull_request".to_owned(), ActionStatus::Failed)
    );
}

#[test]
fn updating_the_pull_request_refuses_before_committing_on_a_different_branch() {
    let h = harness();
    let fixture = h.register_clone("widgets-wrong-branch");
    let stream = h.create("Update wrong branch", Some(fixture.repository), None);
    let _pr = h.open_pr(stream, "Update wrong branch").unwrap();
    let environment = h.environment(stream);
    let worktree = Path::new(&environment.path);
    let remote_before = git_output(worktree, &["ls-remote", "origin", &environment.branch]);

    for switch in [
        &["checkout", "-q", "-b", "other-branch"][..],
        &["checkout", "-q", "--detach"][..],
    ] {
        git(worktree, switch);
        std::fs::write(worktree.join("stray.ts"), "do not commit\n").unwrap();
        let head = git_output(worktree, &["rev-parse", "HEAD"]);
        let error = h
            .dispatch(Action::UpdatePullRequest {
                stream_id: stream,
                title: "Should fail".to_owned(),
                body: String::new(),
                reply_comment_ids: Vec::new(),
            })
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "The worktree is on a different branch. Restore the stream's branch first."
        );
        assert_eq!(git_output(worktree, &["rev-parse", "HEAD"]), head);
        assert_eq!(
            git_output(worktree, &["status", "--porcelain"]),
            "?? stray.ts"
        );
        assert_eq!(
            git_output(worktree, &["ls-remote", "origin", &environment.branch]),
            remote_before
        );
        std::fs::remove_file(worktree.join("stray.ts")).unwrap();
    }
    assert!(
        !h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::ChangesCommitted { .. }))
    );
    assert_eq!(
        last_log(&h),
        ("update_pull_request".to_owned(), ActionStatus::Failed)
    );
}

const AVATAR: &str = "https://avatars.githubusercontent.com/u/4500952?s=64&v=4";

#[test]
fn avatars_come_from_github_as_data_urls_fetched_once() {
    let h = harness();
    let _previous = h
        .github
        .images
        .lock()
        .unwrap()
        .insert(AVATAR.to_owned(), b"\x89PNG\r\n\x1a\n".to_vec());
    let first = h.core.pull_request_avatar(AVATAR).unwrap();
    assert_eq!(first, "data:image/png;base64,iVBORw0KGgo=");
    assert_eq!(h.core.pull_request_avatar(AVATAR).unwrap(), first);
    assert_eq!(*h.github.image_reads.lock().unwrap(), [AVATAR]);
}

#[test]
fn avatars_come_only_from_githubs_avatar_host() {
    let h = harness();
    for url in [
        "https://example.com/u/1.png",
        "http://avatars.githubusercontent.com/u/1",
        "https://avatars.githubusercontent.com.example.com/u/1",
        "https://someone@avatars.githubusercontent.com/u/1",
        "https://avatars.githubusercontent.com:8443/u/1",
        "file:///etc/hosts",
        "not a url",
    ] {
        let error = h.core.pull_request_avatar(url).unwrap_err();
        assert!(error.to_string().contains("avatar"), "{url}: {error}");
    }
    assert!(h.github.image_reads.lock().unwrap().is_empty());
}

#[test]
fn avatars_that_are_not_images_or_fail_are_errors() {
    let h = harness();
    let _previous = h
        .github
        .images
        .lock()
        .unwrap()
        .insert(AVATAR.to_owned(), b"<html>Not found</html>".to_vec());
    assert!(h.core.pull_request_avatar(AVATAR).is_err());
    let missing = "https://avatars.githubusercontent.com/u/2?s=64";
    assert!(h.core.pull_request_avatar(missing).is_err());
    assert_eq!(*h.github.image_reads.lock().unwrap(), [AVATAR, missing]);
}

const COMMENT_IMAGE: &str = "https://storage.googleapis.com/coderabbit_public_assets/review-in-progress-v2/loading-dark.gif";

#[test]
fn comment_images_come_through_the_core_as_data_urls_fetched_once() {
    let h = harness();
    let _previous = h
        .github
        .images
        .lock()
        .unwrap()
        .insert(COMMENT_IMAGE.to_owned(), b"GIF89a".to_vec());
    let first = h.core.comment_image(COMMENT_IMAGE).unwrap();
    assert_eq!(first, "data:image/gif;base64,R0lGODlh");
    assert_eq!(h.core.comment_image(COMMENT_IMAGE).unwrap(), first);
    assert_eq!(*h.github.image_reads.lock().unwrap(), [COMMENT_IMAGE]);
}

#[test]
fn comment_images_come_only_from_public_https_hosts() {
    let h = harness();
    for url in [
        "http://storage.googleapis.com/a.gif",
        "https://someone@example.com/a.gif",
        "https://example.com:8443/a.gif",
        "https://localhost/a.gif",
        "https://127.0.0.1/a.gif",
        "https://192.168.1.10/a.gif",
        "https://[::1]/a.gif",
        "https://intranet/a.gif",
        "https://printer.local/a.gif",
        "file:///etc/hosts",
        "data:image/gif;base64,R0lGODlh",
        "not a url",
    ] {
        let error = h.core.comment_image(url).unwrap_err();
        assert!(error.to_string().contains("image"), "{url}: {error}");
    }
    assert!(h.github.image_reads.lock().unwrap().is_empty());
}

#[test]
fn comment_images_that_are_not_images_too_big_or_fail_are_errors() {
    let h = harness();
    let page = "https://example.com/page.gif";
    let huge = "https://example.com/huge.png";
    let svg = "https://example.com/icon.svg";
    {
        let mut images = h.github.images.lock().unwrap();
        let _page = images.insert(page.to_owned(), b"<html>Not found</html>".to_vec());
        let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
        big.resize(11 * 1024 * 1024, 0);
        let _huge = images.insert(huge.to_owned(), big);
        let _svg = images.insert(
            svg.to_owned(),
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(),
        );
    }
    let missing = "https://example.com/missing.png";
    for url in [page, huge, svg, missing] {
        assert!(h.core.comment_image(url).is_err(), "{url}");
    }
    // Failures aren't cached, so a later view can try again.
    assert!(h.core.comment_image(missing).is_err());
    assert_eq!(
        *h.github.image_reads.lock().unwrap(),
        [page, huge, svg, missing, missing]
    );
}
