//! GitHub pull request review threads unified with local review comments:
//! synced into the Code tab diff, addressed through the same comment tools,
//! held locally as pending changes, and explicitly synced back to GitHub.

use mergetray_core::actions::ActionStatus;
use mergetray_core::ids::{CodeReviewId, ReviewCommentId, SessionId};
use mergetray_core::pulls::{ReviewThread, ReviewThreadComment};
use mergetray_core::readiness::{CallToAction, RuleId};
use mergetray_core::review_comments::{
    CodeComment, CommentAuthor, CommentProgress, CommentSide, CommentStatus,
};
use mergetray_core::sessions::{SessionProvider, SessionState};
use mergetray_core::stream_code::CodeScope;

use super::*;

fn pr_stream_with_file(
    h: &Harness,
    name: &str,
    text: &str,
) -> (
    StreamId,
    mergetray_core::ids::PullRequestId,
    u32,
    PathBuf,
    CloneFixture,
) {
    let fixture = h.register_clone(name);
    let stream = h.create("PR comments", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "PR comments").unwrap();
    let env = h.environment(stream);
    let path = PathBuf::from(&env.path);
    std::fs::write(path.join("a.ts"), text).unwrap();
    git(&path, &["add", "."]);
    let head = commit(&path, "Add a.ts");
    h.github
        .update_pull_request(pr.snapshot.number, |snapshot| {
            snapshot.head_sha = head;
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    (stream, pr.id, pr.snapshot.number, path, fixture)
}

fn file_comments(h: &Harness, stream: StreamId, path: &str) -> Vec<CodeComment> {
    let code = h
        .core
        .stream_code(stream, CodeScope::Branch)
        .unwrap()
        .unwrap();
    code.files
        .into_iter()
        .find(|file| file.path == path)
        .map_or_default(|file| file.comments)
}

fn github_thread(
    id: &str,
    path: &str,
    line: u32,
    side: CommentSide,
    diff_hunk: &str,
    resolved: bool,
    comments: Vec<ReviewThreadComment>,
) -> ReviewThread {
    let first = comments.first().unwrap();
    ReviewThread {
        id: Some(id.to_owned()),
        resolved,
        outdated: false,
        path: Some(path.to_owned()),
        line: Some(line),
        side: Some(side),
        author: first.author.clone(),
        body: first.body.clone(),
        url: first.url.clone(),
        created_at: first.created_at.clone(),
        comments: u32::try_from(comments.len()).unwrap(),
        thread_comments: comments,
        comments_complete: true,
        review_id: None,
        diff_hunk: diff_hunk.to_owned(),
    }
}

fn install_thread(h: &Harness, number: u32, id: &str) {
    h.github.update_pull_request(number, |snapshot| {
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![imported_thread(id)];
    });
}

fn imported_thread(id: &str) -> ReviewThread {
    github_thread(
        id,
        "a.ts",
        2,
        CommentSide::New,
        "@@ -0,0 +1,2 @@\n+one\n+two",
        false,
        vec![ReviewThreadComment {
            id: format!("{id}_root"),
            author: Some("mona".to_owned()),
            author_is_bot: false,
            body: "Check null case.".to_owned(),
            url: None,
            created_at: "2026-09-01T10:00:00Z".to_owned(),
            updated_at: None,
            viewer_did_author: None,
            viewer_edit: None,
        }],
    )
}

fn agent_finding(conn: &rusqlite::Connection, stream: StreamId) -> ReviewCommentId {
    let review = CodeReviewId::generate();
    let session = SessionId::generate();
    let comment = ReviewCommentId::generate();
    let _review = conn
        .execute(
            "INSERT INTO code_reviews (id, stream_id, session_id, status, created_at)
         VALUES (?1, ?2, ?3, 'completed', 0)",
            rusqlite::params![review, stream, session],
        )
        .unwrap();
    let _finding = conn
        .execute(
            "INSERT INTO review_comments (id, stream_id, author_session_id, review_id, path, side,
                                      line, line_text, body, severity, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'a.ts', 'new', 2, 'two', 'Check bounds.', 'blocking', 0, 0)",
            rusqlite::params![comment, stream, session, review],
        )
        .unwrap();
    comment
}

#[test]
fn replacing_a_closed_pr_removes_its_threads_from_the_stream() {
    let mut h = harness();
    let database = h.worktrees.path().join("replace-review-threads.sqlite");
    tasks::reopen(&mut h, &database);
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-replace", "one\ntwo\n");
    let finding = agent_finding(&rusqlite::Connection::open(database).unwrap(), stream);
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: finding,
            body: "Internal review history.".to_owned(),
        })
        .unwrap();
    h.github.update_pull_request(number, |snapshot| {
        let mut marked = imported_thread("marked");
        marked.body = format!("Check bounds.\n\n<!-- mergetray-review-comment:{finding} -->");
        marked.thread_comments[0].body.clone_from(&marked.body);
        marked
            .thread_comments
            .push(imported_thread("teammate_reply").thread_comments.remove(0));
        marked.comments = 2;
        snapshot.review_threads = vec![imported_thread("old_thread"), marked];
        snapshot.unresolved_threads = 2;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    let listed = file_comments(&h, stream, "a.ts");
    assert_eq!(listed.len(), 2);
    let linked = listed.iter().find(|c| c.id == finding).unwrap();
    assert_eq!(linked.github.as_ref().unwrap().thread_id, "marked");
    assert_eq!(linked.replies.len(), 2);
    let old_id = listed.iter().find(|c| c.id != finding).unwrap().id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: old_id,
            body: "A pending reply on the old PR.".to_owned(),
        })
        .unwrap();
    h.github
        .update_pull_request(number, |pr| pr.state = PullRequestState::Closed);
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    let replacement = h.open_pr(stream, "Replacement").unwrap();
    let remaining = file_comments(&h, stream, "a.ts");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, finding);
    assert_eq!(remaining[0].review_id, linked.review_id);
    assert!(remaining[0].github.is_none());
    assert_eq!(remaining[0].replies.len(), 1);
    assert_eq!(remaining[0].replies[0].body, "Internal review history.");
    assert!(!remaining[0].replies[0].pending_sync);
    let error = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![],
        })
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no pending GitHub comment changes"),
        "{error}"
    );

    install_thread(&h, replacement.snapshot.number, "new_thread");
    h.github
        .update_pull_request(replacement.snapshot.number, |pr| {
            pr.changes_requested_by = vec!["mona".to_owned()];
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: replacement.id,
        })
        .unwrap();
    let new_id = file_comments(&h, stream, "a.ts")
        .into_iter()
        .find(|c| c.id != finding)
        .unwrap()
        .id;
    assert_addressing_only(&h, stream, new_id);
}

fn assert_addressing_only(h: &Harness, stream: StreamId, new_id: ReviewCommentId) {
    let workflow_id = h.detail(stream).attached_workflow.run.unwrap().workflow_id;
    let _attached = h
        .dispatch(Action::AttachWorkflow {
            stream_id: stream,
            workflow_id,
        })
        .unwrap();
    let action = h
        .detail(stream)
        .attached_workflow
        .actions
        .into_iter()
        .find_map(|item| {
            if item.label == "Address review"
                && let CallToAction::RunAction { action, .. } = item.action
            {
                Some(action)
            } else {
                None
            }
        })
        .unwrap();
    let _continued = h.dispatch(*action).unwrap();
    let _pass = h.core.run_workflows();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let session = h
        .core
        .session_detail(run.steps.iter().find_map(|step| step.session_id).unwrap())
        .unwrap();
    assert!(matches!(session.summary.session.task,
        Some(mergetray_core::prompts::AgentTask::Definition { comment_ids, .. })
        if comment_ids == vec![new_id]
    ));
}

#[test]
fn readiness_syncs_resolved_threads_and_leaves_wont_fix_waiting_for_a_note() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-ready", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        pr.review_threads = vec![imported_thread("ready"), imported_thread("needs_note")];
        pr.unresolved_threads = 2;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    for comment in file_comments(&h, stream, "a.ts") {
        let status = if comment.github.unwrap().thread_id == "ready" {
            CommentStatus::Resolved
        } else {
            CommentStatus::WontFix
        };
        let _closed = h
            .dispatch(Action::SetReviewCommentStatus {
                comment_id: comment.id,
                status,
            })
            .unwrap();
    }
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(readiness.rule, RuleId::PrReviewSyncPending);
    let CallToAction::RunAction { action, .. } = readiness.actions[0].action.clone() else {
        panic!("expected a sync action");
    };
    let _synced = h.dispatch(*action).unwrap();
    let detail = h.detail(stream);
    assert_ne!(detail.summary.readiness.rule, RuleId::PrReviewSyncPending);
    let pull = detail.pull_request.unwrap();
    assert!(pull.snapshot.review_threads[0].resolved);
    assert!(!pull.snapshot.review_threads[1].resolved);
    assert!(
        file_comments(&h, stream, "a.ts")
            .into_iter()
            .find(|c| c.status == CommentStatus::WontFix)
            .unwrap()
            .github
            .unwrap()
            .pending_sync
    );
}

#[test]
fn batch_sync_skips_a_deleted_thread_and_refresh_removes_it() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-deleted", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        pr.review_threads = vec![imported_thread("deleted"), imported_thread("survives")];
        pr.unresolved_threads = 2;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    for comment in file_comments(&h, stream, "a.ts") {
        let _closed = h
            .dispatch(Action::SetReviewCommentStatus {
                comment_id: comment.id,
                status: CommentStatus::Resolved,
            })
            .unwrap();
    }
    h.github.update_pull_request(number, |pr| {
        let _removed = pr.review_threads.remove(0);
        pr.unresolved_threads = 1;
        pr.review_threads_complete = false;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    assert_eq!(file_comments(&h, stream, "a.ts").len(), 2);
    h.github
        .update_pull_request(number, |pr| pr.review_threads_complete = true);
    let _synced = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![],
        })
        .unwrap();
    let listed = file_comments(&h, stream, "a.ts");
    assert_eq!(listed.len(), 1);
    let link = listed[0].github.as_ref().unwrap();
    assert_eq!(link.thread_id, "survives");
    assert!(link.resolved);
    assert!(!link.pending_sync);
}

#[test]
fn moving_a_pr_preserves_its_threads_and_pending_replies() {
    let mut h = harness();
    let database = h.worktrees.path().join("move-review-threads.sqlite");
    tasks::reopen(&mut h, &database);
    let (source, pr_id, number, _, fixture) =
        pr_stream_with_file(&h, "gh-comments-move", "one\ntwo\n");
    let target = h.create("Destination", Some(fixture.repository), None);
    install_thread(&h, number, "moving_thread");
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    let original = file_comments(&h, source, "a.ts").remove(0).id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: original,
            body: "Pending reply.".to_owned(),
        })
        .unwrap();
    let _added = h
        .dispatch(Action::AddReviewComment {
            stream_id: source,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line: 2,
            line_text: "two".to_owned(),
            body: "Local note.".to_owned(),
        })
        .unwrap();

    // Seed a copy left on the target by an earlier attachment.
    let conn = rusqlite::Connection::open(database).unwrap();
    let duplicate = ReviewCommentId::generate();
    let _rows = conn
        .execute(
            "INSERT INTO review_comments (id, stream_id, path, side, line, line_text, body,
                                     created_at, updated_at, github_thread_id)
         SELECT ?1, ?2, path, side, line, line_text, body, created_at, updated_at, github_thread_id
         FROM review_comments WHERE id = ?3",
            rusqlite::params![duplicate, target, original],
        )
        .unwrap();
    let _moved = h
        .dispatch(Action::LinkPullRequest {
            stream_id: target,
            number,
        })
        .unwrap();
    let local = file_comments(&h, source, "a.ts");
    assert_eq!(local.len(), 1);
    assert_eq!(local[0].body, "Local note.");
    let (moved_to, body): (StreamId, String) = conn
        .query_row(
            "SELECT c.stream_id, r.body FROM review_comments c
         JOIN review_comment_replies r ON r.comment_id = c.id
         WHERE c.id = ?1 AND r.github_comment_id IS NULL",
            [original],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(moved_to, target);
    assert_eq!(body, "Pending reply.");
    assert!(
        !conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM review_comments WHERE id = ?1)",
                [duplicate],
                |row| row.get::<_, bool>(0)
            )
            .unwrap()
    );
}

#[test]
fn retries_recover_a_reply_that_github_accepted_before_the_error() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-retry", "one\ntwo\n");
    install_thread(&h, number, "retry_thread");
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    let comment_id = file_comments(&h, stream, "a.ts")[0].id;
    for body in ["Keeping compatibility.", "Added a regression test."] {
        let _replied = h
            .dispatch(Action::ReplyToReviewComment {
                comment_id,
                body: body.to_owned(),
            })
            .unwrap();
    }
    let _closed = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id,
            status: CommentStatus::WontFix,
        })
        .unwrap();
    let sync = || {
        h.dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment_id],
        })
    };
    *h.github.review_reply_response_lost.lock().unwrap() = true;
    assert!(sync().is_err());
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    assert_eq!(
        file_comments(&h, stream, "a.ts")[0].status,
        CommentStatus::WontFix
    );
    *h.github.review_reply_response_lost.lock().unwrap() = true;
    assert!(sync().is_err());
    let _synced = sync().unwrap();
    let comment = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(comment.status, CommentStatus::WontFix);
    assert_eq!(comment.replies.len(), 2);
    assert_eq!(comment.replies[0].body, "Keeping compatibility.");
    assert!(comment.replies[0].github_comment_id.is_some());
    assert!(!comment.github.as_ref().unwrap().pending_sync);
    assert_eq!(
        h.detail(stream)
            .pull_request
            .unwrap()
            .snapshot
            .review_threads[0]
            .comments,
        3
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end sync, anchoring, permissions, and clear check share one PR worktree"
)]
fn github_pr_threads_sync_into_code_comments_with_replies_and_anchoring() {
    let h = harness();
    let (stream, pr_id, number, path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-sync", "one\ntwo\nthree\n");

    let local_id = match h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "one".to_owned(),
            body: "Local note".to_owned(),
        })
        .unwrap()
    {
        ActionOutcome::ReviewCommentsChanged { comment_id, .. } => comment_id,
        other => panic!("unexpected outcome {other:?}"),
    };

    h.github.update_pull_request(number, |snapshot| {
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![github_thread(
            "PRRT_1",
            "a.ts",
            2,
            CommentSide::New,
            "@@ -0,0 +1,3 @@\n+one\n+two",
            false,
            vec![
                ReviewThreadComment {
                    id: "PRRC_1".to_owned(),
                    author: Some("mona".to_owned()),
                    author_is_bot: false,
                    body: "Rename `two` to something clearer.".to_owned(),
                    url: Some("https://github.com/acme/widgets/pull/1#discussion_r1".to_owned()),
                    created_at: "2026-09-01T10:00:00Z".to_owned(),
                    updated_at: None,
                    viewer_did_author: None,
                    viewer_edit: None,
                },
                ReviewThreadComment {
                    id: "PRRC_2".to_owned(),
                    author: Some("hubot".to_owned()),
                    author_is_bot: true,
                    body: "Seconding this.".to_owned(),
                    url: Some("https://github.com/acme/widgets/pull/1#discussion_r2".to_owned()),
                    created_at: "2026-09-01T10:05:00Z".to_owned(),
                    updated_at: None,
                    viewer_did_author: None,
                    viewer_edit: None,
                },
            ],
        )];
    });

    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();

    let listed = file_comments(&h, stream, "a.ts");
    assert_eq!(listed.len(), 2);
    let gh = listed
        .iter()
        .find(|comment| comment.id != local_id)
        .expect("imported github comment");
    assert_eq!(
        gh.author,
        CommentAuthor::Github {
            login: "mona".to_owned(),
            is_bot: false,
        }
    );
    assert_eq!(gh.body, "Rename `two` to something clearer.");
    assert_eq!(gh.line, 2);
    assert_eq!(gh.line_text, "two");
    assert_eq!(gh.anchor, Some(2));
    assert_eq!(gh.status, CommentStatus::Open);
    let link = gh.github.as_ref().expect("github link");
    assert_eq!(link.thread_id, "PRRT_1");
    assert!(!link.resolved);
    assert!(!link.pending_sync);
    assert_eq!(gh.replies.len(), 1);
    assert_eq!(
        gh.replies[0].author,
        CommentAuthor::Github {
            login: "hubot".to_owned(),
            is_bot: true,
        }
    );
    assert_eq!(gh.replies[0].body, "Seconding this.");
    assert_eq!(gh.replies[0].github_comment_id.as_deref(), Some("PRRC_2"));

    // Editing the file above line 2 moves the GitHub comment's anchor just like a local comment.
    std::fs::write(path.join("a.ts"), "zero\none\ntwo\nthree\n").unwrap();
    let moved = file_comments(&h, stream, "a.ts");
    let moved_gh = moved.iter().find(|c| c.id == gh.id).unwrap();
    assert_eq!(moved_gh.anchor, Some(3));

    // A person cannot edit or delete a GitHub teammate's comment or synced reply.
    assert!(
        h.dispatch(Action::EditReviewComment {
            comment_id: gh.id,
            reply_id: None,
            body: "Nope".to_owned(),
        })
        .is_err()
    );
    assert!(
        h.dispatch(Action::DeleteReviewComment {
            comment_id: gh.id,
            reply_id: Some(gh.replies[0].id),
        })
        .is_err()
    );

    // Clearing local comments deletes local comments without deleting GitHub PR threads.
    let _cleared = h
        .dispatch(Action::ClearReviewComments { stream_id: stream })
        .unwrap();
    let remaining = file_comments(&h, stream, "a.ts");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, gh.id);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "tests full local-pending lifecycle (reply, resolve, reopen, wont-fix) on one PR"
)]
fn local_pending_replies_and_resolutions_survive_sync_and_publish_to_github() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-pending", "one\ntwo\nthree\n");

    h.github.update_pull_request(number, |snapshot| {
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![github_thread(
            "PRRT_1",
            "a.ts",
            2,
            CommentSide::New,
            "@@ -0,0 +1,3 @@\n+one\n+two",
            false,
            vec![ReviewThreadComment {
                id: "PRRC_1".to_owned(),
                author: Some("mona".to_owned()),
                author_is_bot: false,
                body: "Please guard this.".to_owned(),
                url: Some("https://github.com/acme/widgets/pull/1#discussion_r1".to_owned()),
                created_at: "2026-09-01T10:00:00Z".to_owned(),
                updated_at: None,
                viewer_did_author: None,
                viewer_edit: None,
            }],
        )];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();

    let comment_id = file_comments(&h, stream, "a.ts")[0].id;

    // Reply and resolve locally: stays local pending without touching GitHub yet.
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Added the guard.".to_owned(),
        })
        .unwrap();
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id,
            status: CommentStatus::Resolved,
        })
        .unwrap();

    // GitHub still has the thread open and no new reply yet.
    let pr_before = h.detail(stream).pull_request.unwrap();
    assert!(!pr_before.snapshot.review_threads[0].resolved);
    assert_eq!(pr_before.snapshot.review_threads[0].comments, 1);

    // Refreshing while GitHub hasn't changed preserves local pending state.
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
    let pending = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(pending.status, CommentStatus::Resolved);
    assert_eq!(pending.replies.len(), 1);
    assert_eq!(pending.replies[0].github_comment_id, None);
    let link = pending.github.as_ref().unwrap();
    assert!(!link.resolved);
    assert!(link.pending_sync);
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrReviewSyncPending
    );

    // Syncing posts the pending reply and resolves the thread on GitHub.
    let _synced = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment_id],
        })
        .unwrap();
    let entry = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        ("sync_review_comments_to_github", ActionStatus::Succeeded)
    );

    let synced = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(synced.status, CommentStatus::Resolved);
    assert_eq!(synced.replies.len(), 1);
    assert!(synced.replies[0].github_comment_id.is_some());
    let link = synced.github.as_ref().unwrap();
    assert!(link.resolved);
    assert!(!link.pending_sync);
    let pr_after = h.detail(stream).pull_request.unwrap();
    assert!(pr_after.snapshot.review_threads[0].resolved);
    assert_eq!(pr_after.snapshot.review_threads[0].comments, 2);

    // Reopening locally marks pending sync; syncing unresolves the thread on GitHub.
    let _reopened = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id,
            status: CommentStatus::Open,
        })
        .unwrap();
    assert!(
        file_comments(&h, stream, "a.ts")[0]
            .github
            .as_ref()
            .unwrap()
            .pending_sync
    );
    let _synced = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment_id],
        })
        .unwrap();
    assert!(
        !h.detail(stream)
            .pull_request
            .unwrap()
            .snapshot
            .review_threads[0]
            .resolved
    );

    // Won't fix requires an explanatory reply before syncing to GitHub.
    let _wont_fix = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id,
            status: CommentStatus::WontFix,
        })
        .unwrap();
    let detail = h.detail(stream);
    assert_eq!(detail.fixed_review_threads, 0);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrReviewCommentsOpen);
    assert!(
        h.dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment_id],
        })
        .is_err()
    );
    let _explained = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Keeping current behavior for backwards compatibility.".to_owned(),
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrReviewSyncPending
    );
    let _synced = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment_id],
        })
        .unwrap();
    let final_pr = h.detail(stream).pull_request.unwrap();
    assert!(final_pr.snapshot.review_threads[0].resolved);
    assert_eq!(final_pr.snapshot.review_threads[0].comments, 3);
    assert!(
        !file_comments(&h, stream, "a.ts")[0]
            .github
            .as_ref()
            .unwrap()
            .pending_sync
    );
}

fn local_comment(h: &Harness, stream: StreamId) -> ReviewCommentId {
    let ActionOutcome::ReviewCommentsChanged { comment_id, .. } = h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "one".to_owned(),
            body: "Local".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected a local comment")
    };
    comment_id
}

#[test]
fn syncing_reply_blocks_edits_and_deletes_until_the_post_fails() {
    let h = harness();
    let (stream, pr_id, number, _, _fixture) =
        pr_stream_with_file(&h, "gh-comments-claimed", "one\ntwo\n");
    let comment_id = local_comment(&h, stream);
    h.github.update_pull_request(number, |snapshot| {
        let mut thread = imported_thread("claimed");
        thread.body = format!("Local\n\n<!-- mergetray-review-comment:{comment_id} -->");
        thread.thread_comments[0].body.clone_from(&thread.body);
        snapshot.review_threads = vec![thread];
        snapshot.unresolved_threads = 1;
    });
    refresh(&h, pr_id);
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Pending".to_owned(),
        })
        .unwrap();
    let reply_id = Some(file_comments(&h, stream, "a.ts")[0].replies[0].id);
    let changes = [
        Action::EditReviewComment {
            comment_id,
            reply_id,
            body: "Updated".to_owned(),
        },
        Action::DeleteReviewComment {
            comment_id,
            reply_id,
        },
        Action::DeleteReviewComment {
            comment_id,
            reply_id: None,
        },
    ];

    // Block inside the post, then fail it so the reply stays editable.
    let mut failure = h.github.resolve_failure.lock().unwrap();
    *failure = true;
    std::thread::scope(|scope| {
        let sync = scope.spawn(|| {
            h.dispatch(Action::SyncReviewCommentsToGithub {
                stream_id: stream,
                comment_ids: vec![comment_id],
            })
        });
        wait_until("GitHub reply", || {
            h.github
                .review_reply_started
                .load(std::sync::atomic::Ordering::SeqCst)
        });
        for change in &changes {
            let error = h.dispatch(change.clone()).unwrap_err();
            assert!(error.to_string().contains("syncing to GitHub"), "{error}");
        }
        drop(failure);
        assert!(sync.join().unwrap().is_err());
    });
    for change in changes {
        let _changed = h.dispatch(change).unwrap();
    }
}

#[test]
fn local_edits_and_deletes_can_finish_while_github_sync_is_fetching() {
    use std::sync::atomic::Ordering;
    let h = harness();
    let (stream, pr_id, number, _, _fixture) =
        pr_stream_with_file(&h, "gh-comments-concurrent", "one\ntwo\n");
    install_thread(&h, number, "syncing");
    refresh(&h, pr_id);
    let _closed = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: file_comments(&h, stream, "a.ts")[0].id,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    let comment_id = local_comment(&h, stream);

    let pulls = h.github.pulls.lock().unwrap();
    let calls = &h.github.fetch_pull_request_calls;
    let before = calls.load(Ordering::SeqCst);
    std::thread::scope(|scope| {
        let sync = scope.spawn(|| {
            h.dispatch(Action::SyncReviewCommentsToGithub {
                stream_id: stream,
                comment_ids: vec![],
            })
        });
        wait_until("sync fetch", || calls.load(Ordering::SeqCst) > before);
        let edit = scope.spawn(|| {
            let _edited = h
                .dispatch(Action::EditReviewComment {
                    comment_id,
                    reply_id: None,
                    body: "Updated".to_owned(),
                })
                .unwrap();
            let _deleted = h
                .dispatch(Action::DeleteReviewComment {
                    comment_id,
                    reply_id: None,
                })
                .unwrap();
        });
        wait_until("local changes during sync", || edit.is_finished());
        drop(pulls);
        edit.join().unwrap();
        let _synced = sync.join().unwrap().unwrap();
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one sync scenario checks remote changes and agent markers together"
)]
fn remote_changes_and_mergetray_agent_markers_deduplicate_cleanly() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-dedup", "one\ntwo\nthree\n");

    let local_id = match h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line: 2,
            line_text: "two".to_owned(),
            body: "Check null case".to_owned(),
        })
        .unwrap()
    {
        ActionOutcome::ReviewCommentsChanged { comment_id, .. } => comment_id,
        other => panic!("unexpected outcome {other:?}"),
    };

    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: local_id,
            body: "Verified fixed in the follow-up review.".to_owned(),
        })
        .unwrap();
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: local_id,
            status: CommentStatus::Resolved,
        })
        .unwrap();

    // GitHub returns a thread carrying MergeTray's marker for `local_id`, plus a teammate reply.
    h.github.update_pull_request(number, |snapshot| {
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![github_thread(
            "PRRT_posted",
            "a.ts",
            2,
            CommentSide::New,
            "@@ -0,0 +1,3 @@\n+one\n+two",
            false,
            vec![
                ReviewThreadComment {
                    id: "PRRC_posted_1".to_owned(),
                    author: Some("tester".to_owned()),
                    author_is_bot: false,
                    body: format!(
                        "**Blocking:** Check null case\n\n<!-- mergetray-review-comment:{local_id} -->"
                    ),
                    url: Some("https://github.com/acme/widgets/pull/1#discussion_r9".to_owned()),
                    created_at: "2026-09-01T10:00:00Z".to_owned(),
                    updated_at: None,
                    viewer_did_author: None,
                    viewer_edit: None,
                },
                ReviewThreadComment {
                    id: "PRRC_posted_2".to_owned(),
                    author: Some("mona".to_owned()),
                    author_is_bot: false,
                    body: "Good catch!".to_owned(),
                    url: Some("https://github.com/acme/widgets/pull/1#discussion_r10".to_owned()),
                    created_at: "2026-09-01T10:05:00Z".to_owned(),
                    updated_at: None,
                    viewer_did_author: None,
                    viewer_edit: None,
                },
            ],
        )];
    });

    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();

    // Linked to the existing row rather than duplicated; local body preserved, teammate reply imported.
    let listed = file_comments(&h, stream, "a.ts");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, local_id);
    assert_eq!(listed[0].body, "Check null case");
    assert_eq!(listed[0].github.as_ref().unwrap().thread_id, "PRRT_posted");
    assert_eq!(listed[0].replies.len(), 2);
    assert_eq!(listed[0].replies[0].body, "Good catch!");
    assert_eq!(
        listed[0].replies[1].body,
        "Verified fixed in the follow-up review."
    );
    assert_eq!(listed[0].status, CommentStatus::Resolved);
    assert!(!listed[0].github.as_ref().unwrap().pending_sync);

    for (remote_resolved, status) in [
        (true, CommentStatus::Resolved),
        (false, CommentStatus::Open),
    ] {
        h.github.update_pull_request(number, |snapshot| {
            snapshot.unresolved_threads = u32::from(!remote_resolved);
            snapshot.review_threads[0].resolved = remote_resolved;
        });
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pr_id,
            })
            .unwrap();
        let comment = &file_comments(&h, stream, "a.ts")[0];
        assert_eq!(comment.status, status);
        let link = comment.github.as_ref().unwrap();
        assert_eq!(link.resolved, remote_resolved);
        assert!(!link.pending_sync);
    }
}

#[test]
fn addressing_github_comments_tracks_agent_updates_as_local_pending() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-address", "one\ntwo\nthree\n");

    h.github.update_pull_request(number, |snapshot| {
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![github_thread(
            "PRRT_addr",
            "a.ts",
            2,
            CommentSide::New,
            "@@ -0,0 +1,3 @@\n+one\n+two",
            false,
            vec![ReviewThreadComment {
                id: "PRRC_addr".to_owned(),
                author: Some("mona".to_owned()),
                author_is_bot: false,
                body: "Guard against null.".to_owned(),
                url: Some("https://github.com/acme/widgets/pull/1#discussion_r20".to_owned()),
                created_at: "2026-09-01T10:00:00Z".to_owned(),
                updated_at: None,
                viewer_did_author: None,
                viewer_edit: None,
            }],
        )];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();

    let comment_id: ReviewCommentId = file_comments(&h, stream, "a.ts")[0].id;

    let started = h
        .dispatch(Action::AddressPullRequestComments {
            stream_id: stream,
            thread_ids: vec!["PRRT_addr".to_owned()],
            provider: Some(SessionProvider::Codex),
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = started else {
        panic!("expected session");
    };
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .find_map(|record| match &record.item {
            mergetray_core::sessions::SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(prompt.contains(&comment_id.to_string()), "{prompt}");
    assert!(prompt.contains("update_review_comment"), "{prompt}");

    // Agent calls update_review_comment to mark resolved with an explanation.
    let _updated = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::UpdateReviewComment {
                comment_id,
                status: CommentProgress::Resolved,
                reply: Some("Added a null check.".to_owned()),
            },
        )
        .unwrap();

    // Resolved locally, pending sync to GitHub (GitHub is untouched until user syncs).
    let comment = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(comment.status, CommentStatus::Resolved);
    assert_eq!(comment.replies.len(), 1);
    assert_eq!(comment.replies[0].body, "Added a null check.");
    assert_eq!(comment.replies[0].github_comment_id, None);
    assert!(!comment.github.as_ref().unwrap().resolved);
    assert!(comment.github.as_ref().unwrap().pending_sync);
    assert!(
        !h.detail(stream)
            .pull_request
            .unwrap()
            .snapshot
            .review_threads[0]
            .resolved
    );
}

#[test]
fn teammate_pr_github_comments_do_not_trigger_local_comments_open() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-teammate", "one\ntwo\nthree\n");

    h.github.update_pull_request(number, |snapshot| {
        snapshot.viewer_is_author = false;
        snapshot.author = Some("mona".to_owned());
        snapshot.unresolved_threads = 1;
        snapshot.review_threads = vec![github_thread(
            "PRRT_team",
            "a.ts",
            2,
            CommentSide::New,
            "@@ -0,0 +1,3 @@\n+one\n+two",
            false,
            vec![ReviewThreadComment {
                id: "PRRC_team".to_owned(),
                author: Some("other".to_owned()),
                author_is_bot: false,
                body: "Nit here.".to_owned(),
                url: None,
                created_at: "2026-09-01T10:00:00Z".to_owned(),
                updated_at: None,
                viewer_did_author: None,
                viewer_edit: None,
            }],
        )];
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();

    assert_eq!(file_comments(&h, stream, "a.ts").len(), 1);
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::LocalCommentsOpen
    );
}

fn refresh(h: &Harness, pr_id: mergetray_core::ids::PullRequestId) {
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr_id,
        })
        .unwrap();
}

fn stored_status(conn: &rusqlite::Connection, comment: ReviewCommentId) -> String {
    conn.query_row(
        "SELECT status FROM review_comments WHERE id = ?1",
        [comment],
        |row| row.get(0),
    )
    .unwrap()
}

/// GitHub accepted a resolution but the refresh after it failed: the stored
/// snapshot still says the thread is open. Editing file exclusions or moving
/// the PR reuses that snapshot, and must not reopen the comment.
#[test]
fn stored_snapshots_do_not_reopen_confirmed_resolutions() {
    let mut h = harness();
    let database = h.worktrees.path().join("replay-review-threads.sqlite");
    tasks::reopen(&mut h, &database);
    let (source, pr_id, number, _, fixture) =
        pr_stream_with_file(&h, "gh-comments-replay", "one\ntwo\n");
    install_thread(&h, number, "replayed");
    refresh(&h, pr_id);
    let comment = file_comments(&h, source, "a.ts")[0].id;
    let conn = rusqlite::Connection::open(database).unwrap();
    let _resolved = conn
        .execute(
            "UPDATE review_comments SET status = 'resolved', github_resolved = 1 WHERE id = ?1",
            [comment],
        )
        .unwrap();

    let _excluded = h
        .dispatch(Action::SetRepositoryExcludedFiles {
            repository_id: fixture.repository,
            patterns: vec!["*.lock".to_owned()],
        })
        .unwrap();
    assert_eq!(stored_status(&conn, comment), "resolved");

    let target = h.create("Destination", Some(fixture.repository), None);
    let _moved = h
        .dispatch(Action::LinkPullRequest {
            stream_id: target,
            number,
        })
        .unwrap();
    assert_eq!(stored_status(&conn, comment), "resolved");
}

/// A review or addressing run in the source stream that selected a GitHub
/// thread's comment would lose it if the PR moved, so the move waits.
#[test]
fn moving_a_pr_waits_for_runs_that_selected_its_threads() {
    let mut h = harness();
    let database = h.worktrees.path().join("move-active-review.sqlite");
    tasks::reopen(&mut h, &database);
    let (source, pr_id, number, _, fixture) =
        pr_stream_with_file(&h, "gh-comments-move-active", "one\ntwo\n");
    install_thread(&h, number, "selected");
    refresh(&h, pr_id);
    let comment = file_comments(&h, source, "a.ts")[0].id;
    let conn = rusqlite::Connection::open(database).unwrap();
    let _review = conn
        .execute(
            "INSERT INTO code_reviews (id, stream_id, session_id, status, created_at, kind, comment_ids)
             VALUES (?1, ?2, ?3, 'running', 0, 'address', json_array(?4))",
            rusqlite::params![
                CodeReviewId::generate(),
                source,
                SessionId::generate(),
                comment
            ],
        )
        .unwrap();
    let target = h.create("Destination", Some(fixture.repository), None);
    let error = h
        .dispatch(Action::LinkPullRequest {
            stream_id: target,
            number,
        })
        .unwrap_err();
    assert!(error.to_string().contains("Wait for"), "{error}");
    let stream_of: StreamId = conn
        .query_row(
            "SELECT stream_id FROM review_comments WHERE id = ?1",
            [comment],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stream_of, source);
}

/// An outdated thread stays off the current diff even when its old line's
/// text happens to match a line there.
#[test]
fn outdated_threads_are_not_anchored_by_matching_text() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-outdated", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        let mut thread = imported_thread("outdated");
        thread.outdated = true;
        pr.review_threads = vec![thread];
        pr.unresolved_threads = 1;
    });
    refresh(&h, pr_id);
    let comment = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(comment.line_text, "two");
    assert_eq!(comment.anchor, None);
}

/// A reply deleted on GitHub goes from Code once the thread's comments are
/// known in full; an unsent local reply stays.
#[test]
fn replies_deleted_on_github_are_removed() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-deleted-reply", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        let mut thread = imported_thread("with_reply");
        thread
            .thread_comments
            .push(imported_thread("reply").thread_comments.remove(0));
        thread.comments = 2;
        pr.review_threads = vec![thread];
        pr.unresolved_threads = 1;
    });
    refresh(&h, pr_id);
    let comment = file_comments(&h, stream, "a.ts")[0].id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: comment,
            body: "Unsent.".to_owned(),
        })
        .unwrap();
    assert_eq!(file_comments(&h, stream, "a.ts")[0].replies.len(), 2);

    h.github.update_pull_request(number, |pr| {
        let thread = &mut pr.review_threads[0];
        let _deleted = thread.thread_comments.pop();
        thread.comments = 1;
    });
    refresh(&h, pr_id);
    let replies = &file_comments(&h, stream, "a.ts")[0].replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].body, "Unsent.");
}

/// A reviewer answered after the thread was resolved here: syncing posts the
/// pending reply but leaves the thread open, so the new reply is seen.
#[test]
fn sync_reconciles_new_github_replies_before_resolving() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-late-reply", "one\ntwo\n");
    install_thread(&h, number, "late");
    refresh(&h, pr_id);
    let comment = file_comments(&h, stream, "a.ts")[0].id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: comment,
            body: "Fixed in the last commit.".to_owned(),
        })
        .unwrap();
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: comment,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    h.github.update_pull_request(number, |pr| {
        let thread = &mut pr.review_threads[0];
        let mut late = imported_thread("late_reply").thread_comments.remove(0);
        late.body = "One more case: empty input.".to_owned();
        thread.thread_comments.push(late);
        thread.comments = 2;
    });
    let _synced = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![comment],
        })
        .unwrap();
    let thread = h
        .detail(stream)
        .pull_request
        .unwrap()
        .snapshot
        .review_threads[0]
        .clone();
    assert!(!thread.resolved);
    assert_eq!(thread.comments, 3);
    let listed = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(listed.status, CommentStatus::Open);
    assert!(!listed.github.as_ref().unwrap().pending_sync);
}

/// When GitHub's thread list is incomplete and lacks a pending thread, batch
/// sync says so instead of reporting success, and publishes nothing.
#[test]
fn batch_sync_reports_threads_it_could_not_find() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-missing", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        pr.review_threads = vec![imported_thread("hidden"), imported_thread("seen")];
        pr.unresolved_threads = 2;
    });
    refresh(&h, pr_id);
    for comment in file_comments(&h, stream, "a.ts") {
        let _closed = h
            .dispatch(Action::SetReviewCommentStatus {
                comment_id: comment.id,
                status: CommentStatus::Resolved,
            })
            .unwrap();
    }
    let hidden = h.github.pulls.lock().unwrap()[&number].review_threads[0].clone();
    h.github.update_pull_request(number, |pr| {
        let _hidden = pr.review_threads.remove(0);
        pr.review_threads_complete = false;
    });
    let error = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![],
        })
        .unwrap_err();
    assert!(error.to_string().contains("1 review thread"), "{error}");
    h.github.update_pull_request(number, |pr| {
        assert!(!pr.review_threads[0].resolved);
        pr.review_threads.insert(0, hidden);
        pr.review_threads_complete = true;
    });
    assert!(
        file_comments(&h, stream, "a.ts")
            .iter()
            .all(|comment| comment.github.as_ref().unwrap().pending_sync)
    );
}

/// With session reuse on, addressing different threads starts a session
/// whose turn records the new selection, so the agent can work on it.
#[test]
fn addressing_new_threads_does_not_reuse_an_earlier_selection() {
    let h = harness();
    let (stream, pr_id, number, _path, fixture) =
        pr_stream_with_file(&h, "gh-comments-reuse", "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        pr.review_threads = vec![imported_thread("first"), imported_thread("second")];
        pr.unresolved_threads = 2;
    });
    refresh(&h, pr_id);
    let mut settings = h.core.settings().unwrap();
    settings.session_reuse = vec![mergetray_core::settings::SessionReuse {
        repository_id: Some(fixture.repository),
        action: mergetray_core::settings::SessionAction::AddressReview,
    }];
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let address = |thread: &str| match h
        .dispatch(Action::AddressPullRequestComments {
            stream_id: stream,
            thread_ids: vec![thread.to_owned()],
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => {
            let _idle = h.wait_for_state(session.id, SessionState::Idle);
            session.id
        }
        other => panic!("expected a new session, got {other:?}"),
    };
    let first = address("first");
    let second = address("second");
    assert_ne!(first, second);
    let selected = file_comments(&h, stream, "a.ts")
        .into_iter()
        .find(|c| c.github.as_ref().unwrap().thread_id == "second")
        .unwrap()
        .id;
    let session = h.core.session_detail(second).unwrap();
    assert!(matches!(session.summary.session.task,
        Some(mergetray_core::prompts::AgentTask::Definition { comment_ids, .. })
        if comment_ids == vec![selected]
    ));
}

#[test]
fn background_sync_does_not_save_a_snapshot_fetched_before_a_newer_refresh() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-stale-sync", "one\ntwo\n");
    // Background sync looks again only when something changed.
    h.github.update_pull_request(number, |snapshot| {
        snapshot.title = "Retitled".to_owned();
    });
    let (fetched_tx, fetched) = std::sync::mpsc::channel();
    let (resume, resume_rx) = std::sync::mpsc::channel();
    *h.github.pause_after_fetch.lock().unwrap() = Some((fetched_tx, resume_rx));
    std::thread::scope(|scope| {
        let background = scope.spawn(|| h.core.sync_pull_requests());
        fetched.recv().unwrap();
        // GitHub gains a thread after the background fetch, and a newer
        // refresh brings it in before the background answer is saved.
        install_thread(&h, number, "late_thread");
        refresh(&h, pr_id);
        let thread = file_comments(&h, stream, "a.ts").remove(0).id;
        let _replied = h
            .dispatch(Action::ReplyToReviewComment {
                comment_id: thread,
                body: "Pending reply.".to_owned(),
            })
            .unwrap();
        resume.send(()).unwrap();
        let _report = background.join().unwrap();
    });
    let comments = file_comments(&h, stream, "a.ts");
    assert_eq!(comments.len(), 1, "the older snapshot pruned the thread");
    assert_eq!(comments[0].replies.len(), 1);
    assert!(comments[0].replies[0].pending_sync);
}

fn pause_next_fetch(h: &Harness) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (fetched_tx, fetched) = std::sync::mpsc::channel();
    let (resume, resume_rx) = std::sync::mpsc::channel();
    *h.github.pause_after_fetch.lock().unwrap() = Some((fetched_tx, resume_rx));
    (fetched, resume)
}

#[test]
fn sync_stops_when_a_newer_refresh_saved_during_its_fetch() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-sync-stale", "one\ntwo\n");
    install_thread(&h, number, "stale_sync");
    refresh(&h, pr_id);
    let comment_id = file_comments(&h, stream, "a.ts")[0].id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Pending reply.".to_owned(),
        })
        .unwrap();
    let (fetched, resume) = pause_next_fetch(&h);
    let synced = std::thread::scope(|scope| {
        let sync = scope.spawn(|| {
            h.dispatch(Action::SyncReviewCommentsToGithub {
                stream_id: stream,
                comment_ids: vec![],
            })
        });
        fetched.recv().unwrap();
        // GitHub resolves the thread; a newer refresh records it, and the
        // person reopens it here before the older sync answer is used.
        h.github.update_pull_request(number, |snapshot| {
            snapshot.unresolved_threads = 0;
            snapshot.review_threads[0].resolved = true;
        });
        refresh(&h, pr_id);
        assert_eq!(
            file_comments(&h, stream, "a.ts")[0].status,
            CommentStatus::Resolved
        );
        let _reopened = h
            .dispatch(Action::SetReviewCommentStatus {
                comment_id,
                status: CommentStatus::Open,
            })
            .unwrap();
        resume.send(()).unwrap();
        sync.join().unwrap()
    });
    let error = synced.unwrap_err().to_string();
    assert!(error.contains("changed on GitHub"), "{error}");
    let comment = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(comment.status, CommentStatus::Open);
    let link = comment.github.as_ref().unwrap();
    assert!(link.resolved);
    assert!(link.pending_sync);
    assert!(comment.replies[0].pending_sync);
}

#[test]
fn sync_stops_when_the_pr_moves_to_another_stream_during_its_fetch() {
    let mut h = harness();
    let database = h.worktrees.path().join("sync-moved.sqlite");
    tasks::reopen(&mut h, &database);
    let (source, pr_id, number, _path, fixture) =
        pr_stream_with_file(&h, "gh-comments-sync-moved", "one\ntwo\n");
    let target = h.create("Destination", Some(fixture.repository), None);
    install_thread(&h, number, "moved_sync");
    refresh(&h, pr_id);
    let comment_id = file_comments(&h, source, "a.ts")[0].id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Pending reply.".to_owned(),
        })
        .unwrap();
    let (fetched, resume) = pause_next_fetch(&h);
    let synced = std::thread::scope(|scope| {
        let sync = scope.spawn(|| {
            h.dispatch(Action::SyncReviewCommentsToGithub {
                stream_id: source,
                comment_ids: vec![],
            })
        });
        fetched.recv().unwrap();
        let _moved = h
            .dispatch(Action::LinkPullRequest {
                stream_id: target,
                number,
            })
            .unwrap();
        resume.send(()).unwrap();
        sync.join().unwrap()
    });
    let error = synced.unwrap_err().to_string();
    assert!(error.contains("moved"), "{error}");
    assert!(
        file_comments(&h, source, "a.ts").is_empty(),
        "the sync projected threads into the old stream"
    );
    let conn = rusqlite::Connection::open(database).unwrap();
    let (moved_to, pending): (StreamId, bool) = conn
        .query_row(
            "SELECT c.stream_id, r.github_comment_id IS NULL FROM review_comments c
             JOIN review_comment_replies r ON r.comment_id = c.id WHERE c.id = ?1",
            [comment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(moved_to, target);
    assert!(pending);
}

#[test]
fn planning_does_not_reuse_a_session_that_addressed_selected_threads() {
    let h = harness();
    let (stream, pr_id, number, _path, fixture) =
        pr_stream_with_file(&h, "gh-comments-reuse-plan", "one\ntwo\n");
    install_thread(&h, number, "addressed");
    refresh(&h, pr_id);
    let mut settings = h.core.settings().unwrap();
    settings.session_reuse = [
        mergetray_core::settings::SessionAction::AddressReview,
        mergetray_core::settings::SessionAction::StreamWork,
    ]
    .into_iter()
    .map(|action| mergetray_core::settings::SessionReuse {
        repository_id: Some(fixture.repository),
        action,
    })
    .collect();
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let started = |action: Action| match h.dispatch(action).unwrap() {
        ActionOutcome::SessionStarted { session, .. }
        | ActionOutcome::SessionUpdated { session, .. } => {
            let _idle = h.wait_for_state(session.id, SessionState::Idle);
            session.id
        }
        other => panic!("expected a session, got {other:?}"),
    };
    let addressing = started(Action::AddressPullRequestComments {
        stream_id: stream,
        thread_ids: vec!["addressed".to_owned()],
        provider: Some(SessionProvider::Codex),
    });
    let planning = started(Action::StartPlanning {
        approval_level: None,
        stream_id: stream,
        provider: SessionProvider::Codex,
        model: None,
        effort: None,
        prompt: String::new(),
        files: Vec::new(),
    });
    assert_ne!(
        addressing, planning,
        "planning reused the addressing session and its selection"
    );
}

#[test]
fn reopening_a_thread_resolved_on_github_asks_to_address_it() {
    let h = harness();
    let (stream, pr_id, number, _path, _fixture) =
        pr_stream_with_file(&h, "gh-comments-reopen-ready", "one\ntwo\n");
    install_thread(&h, number, "reopened");
    h.github.update_pull_request(number, |pr| {
        pr.unresolved_threads = 0;
        pr.review_threads[0].resolved = true;
    });
    refresh(&h, pr_id);
    let comment = &file_comments(&h, stream, "a.ts")[0];
    assert_eq!(comment.status, CommentStatus::Resolved);
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::LocalCommentsOpen
    );
    let _reopened = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: comment.id,
            status: CommentStatus::Open,
        })
        .unwrap();
    // GitHub counts no unresolved threads, so the reopen is only known here.
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::LocalCommentsOpen
    );
}

/// A pull request stream with one imported thread per id, and a fix not
/// pushed yet.
fn stream_with_unpushed_fix(
    h: &Harness,
    name: &str,
    threads: &[&str],
) -> (StreamId, u32, PathBuf, CloneFixture) {
    let (stream, pr_id, number, path, fixture) = pr_stream_with_file(h, name, "one\ntwo\n");
    h.github.update_pull_request(number, |pr| {
        pr.review_threads = threads.iter().map(|id| imported_thread(id)).collect();
        pr.unresolved_threads = u32::try_from(threads.len()).unwrap();
    });
    refresh(h, pr_id);
    std::fs::write(path.join("fix.ts"), "fixed\n").unwrap();
    (stream, number, path, fixture)
}

fn thread_comment(h: &Harness, stream: StreamId, thread: &str) -> CodeComment {
    file_comments(h, stream, "a.ts")
        .into_iter()
        .find(|c| c.github.as_ref().unwrap().thread_id == thread)
        .unwrap()
}

fn close_thread(
    h: &Harness,
    stream: StreamId,
    thread: &str,
    status: CommentStatus,
    reply: Option<&str>,
) -> ReviewCommentId {
    let comment_id = thread_comment(h, stream, thread).id;
    if let Some(body) = reply {
        let _replied = h
            .dispatch(Action::ReplyToReviewComment {
                comment_id,
                body: body.to_owned(),
            })
            .unwrap();
    }
    let _closed = h
        .dispatch(Action::SetReviewCommentStatus { comment_id, status })
        .unwrap();
    comment_id
}

fn update_pr(
    h: &Harness,
    stream: StreamId,
    reply_comment_ids: Vec<ReviewCommentId>,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::UpdatePullRequest {
        stream_id: stream,
        title: "Fix".to_owned(),
        body: String::new(),
        reply_comment_ids,
    })
}

fn waiting_to_post(h: &Harness, stream: StreamId, thread: &str) -> bool {
    thread_comment(h, stream, thread)
        .github
        .unwrap()
        .pending_sync
}

#[test]
fn updating_the_pull_request_posts_the_replies_the_person_saw() {
    let h = harness();
    let (stream, _number, _path, _fixture) = stream_with_unpushed_fix(
        &h,
        "update-posts",
        &["fixed", "declined", "no_reason", "unseen"],
    );
    let fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));
    let declined = close_thread(
        &h,
        stream,
        "declined",
        CommentStatus::WontFix,
        Some("Kept for old clients."),
    );
    let no_reason = close_thread(&h, stream, "no_reason", CommentStatus::WontFix, None);
    let _unseen = close_thread(
        &h,
        stream,
        "unseen",
        CommentStatus::Resolved,
        Some("Later."),
    );

    let outcome = update_pr(&h, stream, vec![fixed, declined, no_reason]).unwrap();
    let ActionOutcome::PullRequestUpdated {
        pull_request,
        replies_error,
        ..
    } = outcome
    else {
        panic!("Expected an updated pull request");
    };
    assert!(replies_error.is_none(), "{replies_error:?}");
    let resolved: Vec<bool> = pull_request
        .snapshot
        .review_threads
        .iter()
        .map(|thread| thread.resolved)
        .collect();
    assert_eq!(resolved, [true, true, false, false]);
    assert!(!waiting_to_post(&h, stream, "fixed"));
    assert!(!waiting_to_post(&h, stream, "declined"));
    assert!(waiting_to_post(&h, stream, "no_reason"));
    assert!(waiting_to_post(&h, stream, "unseen"));

    let log: Vec<_> = h
        .core
        .action_log(2)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.kind, entry.status))
        .collect();
    assert!(
        log.contains(&("update_pull_request".to_owned(), ActionStatus::Succeeded)),
        "{log:?}"
    );
    assert!(log.contains(&(
        "sync_review_comments_to_github".to_owned(),
        ActionStatus::Succeeded
    )));
}

#[test]
fn a_failed_reply_leaves_the_push_done_and_offers_to_post_again() {
    let h = harness();
    let (stream, _number, path, _fixture) =
        stream_with_unpushed_fix(&h, "update-post-fails", &["fixed"]);
    let fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));
    *h.github.resolve_failure.lock().unwrap() = true;

    let ActionOutcome::PullRequestUpdated { replies_error, .. } =
        update_pr(&h, stream, vec![fixed]).unwrap()
    else {
        panic!("Expected an updated pull request");
    };
    assert!(replies_error.is_some());
    let branch = h.environment(stream).branch;
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    let remote = git_output(&path, &["ls-remote", "origin", &branch]);
    assert!(remote.starts_with(head.trim()), "{remote}");
    let log: Vec<_> = h
        .core
        .action_log(3)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.kind, entry.status))
        .collect();
    assert!(
        log.contains(&("update_pull_request".to_owned(), ActionStatus::Succeeded)),
        "{log:?}"
    );
    assert!(log.contains(&(
        "sync_review_comments_to_github".to_owned(),
        ActionStatus::Failed
    )));

    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(readiness.rule, RuleId::PrReviewSyncPending);
    let CallToAction::RunAction { name, action } = readiness.actions[0].action.clone() else {
        panic!("Expected a button that posts the reply");
    };
    assert_eq!(name, "Post 1 reply to GitHub");
    *h.github.resolve_failure.lock().unwrap() = false;
    let _posted = h.dispatch(*action).unwrap();
    assert!(!waiting_to_post(&h, stream, "fixed"));
}

#[test]
fn a_failed_push_posts_no_replies() {
    let h = harness();
    let (stream, _number, path, _fixture) =
        stream_with_unpushed_fix(&h, "update-push-fails", &["fixed"]);
    let fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));
    git(
        &path,
        &["remote", "set-url", "origin", "/nowhere/missing.git"],
    );

    assert!(update_pr(&h, stream, vec![fixed]).is_err());
    assert!(
        !h.github
            .review_reply_started
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert!(waiting_to_post(&h, stream, "fixed"));
}

#[test]
fn a_reply_with_nothing_to_push_is_offered_on_its_own() {
    let h = harness();
    let (stream, _number, path, _fixture) =
        stream_with_unpushed_fix(&h, "reply-only", &["question"]);
    std::fs::remove_file(path.join("fix.ts")).unwrap();
    let comment_id = thread_comment(&h, stream, "question").id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id,
            body: "Which case do you mean?".to_owned(),
        })
        .unwrap();
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(readiness.rule, RuleId::PrReviewSyncPending);
    assert!(
        readiness.next_action.starts_with("Post 1 reply"),
        "{readiness:?}"
    );
}

/// #296: the sidebar said "Post 12 replies" while the header, which sees the
/// worktree, said otherwise. Both read the same cached git facts now.
#[test]
fn the_sidebar_and_header_agree_on_fixes_waiting_to_be_pushed() {
    let h = harness();
    let (stream, _number, _path, _fixture) =
        stream_with_unpushed_fix(&h, "sidebar-agrees", &["fixed"]);
    let _fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));
    let header = h.detail(stream).summary.readiness;
    assert_eq!(header.rule, RuleId::PrPushNeeded, "{header:#?}");
    let sidebar = h
        .core
        .list_streams()
        .unwrap()
        .into_iter()
        .find(|summary| summary.stream.id == stream)
        .unwrap()
        .readiness;
    assert_eq!(
        (sidebar.rule, &sidebar.next_action),
        (header.rule, &header.next_action)
    );
}

/// GitHub shouldn't hear a comment is fixed before it has the fix.
#[test]
fn posting_a_fixed_reply_waits_for_the_push() {
    let h = harness();
    let (stream, _number, _path, _fixture) =
        stream_with_unpushed_fix(&h, "post-before-push", &["fixed"]);
    let fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));

    let error = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![fixed],
        })
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Push your fixes first. Update PR posts these replies after the push."
    );
    assert!(
        !h.github
            .review_reply_started
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert!(waiting_to_post(&h, stream, "fixed"));
    let log = h.core.action_log(1).unwrap();
    assert_eq!(
        (log[0].kind.as_str(), log[0].status),
        ("sync_review_comments_to_github", ActionStatus::Failed)
    );

    // Update PR pushes, then posts it.
    let _updated = update_pr(&h, stream, vec![fixed]).unwrap();
    assert!(!waiting_to_post(&h, stream, "fixed"));
}

/// The guard still holds while an agent is working in the worktree, which is
/// when the fix is most likely to be unpushed.
#[test]
fn posting_a_fixed_reply_waits_for_the_push_while_an_agent_works() {
    let h = harness();
    let (stream, _number, _path, _fixture) =
        stream_with_unpushed_fix(&h, "post-while-working", &["fixed"]);
    let fixed = close_thread(&h, stream, "fixed", CommentStatus::Resolved, Some("Done."));
    let (_working, _) = h.start_session(stream, "hang").unwrap();

    let error = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![fixed],
        })
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Push your fixes first. Update PR posts these replies after the push."
    );
    assert!(
        !h.github
            .review_reply_started
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert!(waiting_to_post(&h, stream, "fixed"));
}

/// A won't-fix note or a question doesn't claim anything was fixed.
#[test]
fn replies_that_dont_say_fixed_post_before_the_push() {
    let h = harness();
    let (stream, _number, _path, _fixture) =
        stream_with_unpushed_fix(&h, "post-wont-fix", &["declined", "question"]);
    let declined = close_thread(
        &h,
        stream,
        "declined",
        CommentStatus::WontFix,
        Some("Kept for old clients."),
    );
    let question = thread_comment(&h, stream, "question").id;
    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: question,
            body: "Which case do you mean?".to_owned(),
        })
        .unwrap();
    let _posted = h
        .dispatch(Action::SyncReviewCommentsToGithub {
            stream_id: stream,
            comment_ids: vec![declined, question],
        })
        .unwrap();
    assert!(!waiting_to_post(&h, stream, "declined"));
    assert!(!waiting_to_post(&h, stream, "question"));
}
