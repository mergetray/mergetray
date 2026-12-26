//! Ticking task boxes in a pull request's description and comments, as
//! ticking them on GitHub does: the text is edited on GitHub, only when the
//! box is still where the person saw it.

use mergetray_core::actions::ActionStatus;
use mergetray_core::pulls::{PullRequestTimelineItem, ReviewThread, ReviewThreadComment};

use super::*;

const BOT_COMMENT: &str = "<details>\n<summary>Finishing touches</summary>\n\n- [ ] <!-- trigger --> Trigger review\n- [ ] <!-- autofix --> Autofix\n\n</details>";

/// A pull request whose description, bot comment, review, and review comment
/// each have task boxes.
fn with_tasks(name: &str) -> (Harness, StreamId, u32) {
    let h = harness();
    let fixture = h.register_clone(name);
    let stream = h.create("Tasks", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Tasks").unwrap();
    let number = pr.snapshot.number;
    h.github.update_pull_request(number, |snapshot| {
        "## Checklist\n\n- [x] Tests\n- [ ] Docs\n".clone_into(&mut snapshot.body);
        snapshot.timeline = vec![
            PullRequestTimelineItem {
                kind: TimelineKind::Comment,
                id: Some("IC_bot".to_owned()),
                text: "coderabbitai commented".to_owned(),
                occurred_at: "2026-09-01T00:00:00Z".to_owned(),
                actor: Some("coderabbitai".to_owned()),
                actor_is_bot: true,
                body: BOT_COMMENT.to_owned(),
                ..PullRequestTimelineItem::default()
            },
            PullRequestTimelineItem {
                kind: TimelineKind::Review,
                id: Some("PRR_locked".to_owned()),
                is_review: true,
                text: "someone reviewed".to_owned(),
                occurred_at: "2026-09-01T00:01:00Z".to_owned(),
                body: "- [ ] Looked at it".to_owned(),
                viewer_edit: Some(EditAccess {
                    allowed: false,
                    reason: Some("The conversation is locked.".to_owned()),
                }),
                ..PullRequestTimelineItem::default()
            },
        ];
        snapshot.review_threads = vec![ReviewThread {
            id: Some("PRRT_a".to_owned()),
            resolved: false,
            outdated: false,
            path: Some("src/cards.ts".to_owned()),
            line: Some(3),
            side: None,
            author: Some("coderabbitai".to_owned()),
            body: "- [ ] Commit suggestion".to_owned(),
            url: None,
            created_at: "2026-09-01T00:00:00Z".to_owned(),
            comments: 1,
            thread_comments: vec![ReviewThreadComment {
                id: "PRRC_a".to_owned(),
                author: Some("coderabbitai".to_owned()),
                author_is_bot: true,
                body: "- [ ] Commit suggestion".to_owned(),
                url: None,
                created_at: "2026-09-01T00:00:00Z".to_owned(),
                updated_at: None,
                viewer_did_author: Some(false),
                viewer_edit: None,
            }],
            comments_complete: true,
            review_id: None,
            diff_hunk: String::new(),
        }];
        snapshot.unresolved_threads = 1;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    (h, stream, number)
}

fn tick(
    h: &Harness,
    stream: StreamId,
    comment_id: Option<&str>,
    index: u32,
    checked: bool,
    from_body: &str,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::SetPullRequestTask {
        stream_id: stream,
        comment_id: comment_id.map(ToOwned::to_owned),
        index,
        checked,
        from_body: from_body.to_owned(),
    })
}

fn last_log(h: &Harness) -> (String, ActionStatus) {
    let entry = h.core.action_log(1).unwrap().remove(0);
    (entry.kind, entry.status)
}

fn snapshot(h: &Harness, stream: StreamId) -> PullRequestSnapshot {
    h.detail(stream).pull_request.unwrap().snapshot
}

#[test]
fn ticking_a_box_edits_the_comment_on_github_and_shows_the_result() {
    let (h, stream, number) = with_tasks("tasks-comment");

    let _ticked = tick(&h, stream, Some("IC_bot"), 1, true, BOT_COMMENT).unwrap();

    let expected = BOT_COMMENT.replace("- [ ] <!-- autofix -->", "- [x] <!-- autofix -->");
    let github = h.github.pulls.lock().unwrap()[&number].timeline[0]
        .body
        .clone();
    assert_eq!(github, expected);
    assert_eq!(snapshot(&h, stream).timeline[0].body, expected);
    assert_eq!(
        last_log(&h),
        ("set_pull_request_task".to_owned(), ActionStatus::Succeeded)
    );

    // Unticking puts it back.
    let _unticked = tick(&h, stream, Some("IC_bot"), 1, false, &expected).unwrap();
    assert_eq!(snapshot(&h, stream).timeline[0].body, BOT_COMMENT);
}

#[test]
fn boxes_tick_in_the_description_and_in_review_comments() {
    let (h, stream, number) = with_tasks("tasks-description");
    let description = snapshot(&h, stream).body;

    let _docs = tick(&h, stream, None, 1, true, &description).unwrap();
    let _tests = tick(
        &h,
        stream,
        None,
        0,
        false,
        "## Checklist\n\n- [x] Tests\n- [x] Docs\n",
    )
    .unwrap();
    assert_eq!(
        h.github.pulls.lock().unwrap()[&number].body,
        "## Checklist\n\n- [ ] Tests\n- [x] Docs\n"
    );

    let _suggestion = tick(
        &h,
        stream,
        Some("PRRC_a"),
        0,
        true,
        "- [ ] Commit suggestion",
    )
    .unwrap();
    let thread = &snapshot(&h, stream).review_threads[0];
    assert_eq!(thread.thread_comments[0].body, "- [x] Commit suggestion");
    assert_eq!(
        *h.github.body_updates.lock().unwrap(),
        vec![
            format!("#{number}"),
            format!("#{number}"),
            "PRRC_a".to_owned()
        ]
    );
}

#[test]
fn a_box_whose_line_changed_on_github_is_not_ticked() {
    let (h, stream, number) = with_tasks("tasks-stale");
    // The bot rewrites its comment after MergeTray loaded it.
    h.github.update_pull_request(number, |pr| {
        pr.timeline[0].body = BOT_COMMENT.replace("Autofix", "Autofix (running)");
    });

    let error = ApiError::from(tick(&h, stream, Some("IC_bot"), 1, true, BOT_COMMENT).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(error.message.contains("changed on GitHub"), "{error:?}");
    assert!(h.github.body_updates.lock().unwrap().is_empty());
    assert_eq!(
        last_log(&h),
        ("set_pull_request_task".to_owned(), ActionStatus::Failed)
    );

    // A box added above it moves it, and that's refused too.
    h.github.update_pull_request(number, |pr| {
        pr.timeline[0].body = format!("- [ ] New first\n{BOT_COMMENT}");
    });
    assert!(tick(&h, stream, Some("IC_bot"), 1, true, BOT_COMMENT).is_err());

    // An edit elsewhere in the text leaves the box where it was, so it ticks
    // without undoing the bot's edit.
    let edited = format!("{BOT_COMMENT}\n\nUpdated by the bot.");
    h.github
        .update_pull_request(number, |pr| pr.timeline[0].body.clone_from(&edited));
    let _ticked = tick(&h, stream, Some("IC_bot"), 0, true, BOT_COMMENT).unwrap();
    assert_eq!(
        h.github.pulls.lock().unwrap()[&number].timeline[0].body,
        edited.replace("- [ ] <!-- trigger -->", "- [x] <!-- trigger -->")
    );
}

#[test]
fn a_box_already_set_that_way_on_github_is_left_alone() {
    let (h, stream, number) = with_tasks("tasks-already");
    h.github.update_pull_request(number, |pr| {
        pr.body = "## Checklist\n\n- [x] Tests\n- [x] Docs\n".to_owned();
    });

    let _ticked = tick(
        &h,
        stream,
        None,
        1,
        true,
        "## Checklist\n\n- [x] Tests\n- [ ] Docs\n",
    )
    .unwrap();
    assert!(h.github.body_updates.lock().unwrap().is_empty());
    assert_eq!(
        snapshot(&h, stream).body,
        "## Checklist\n\n- [x] Tests\n- [x] Docs\n"
    );
}

#[test]
fn ticking_is_refused_where_github_does_not_let_you_edit() {
    let (h, stream, _number) = with_tasks("tasks-refused");

    let locked = ApiError::from(
        tick(
            &h,
            stream,
            Some("PRR_locked"),
            0,
            true,
            "- [ ] Looked at it",
        )
        .unwrap_err(),
    );
    assert_eq!(locked.kind, ApiErrorKind::Invalid);
    assert!(locked.message.contains("locked"), "{locked:?}");

    let missing = ApiError::from(
        tick(&h, stream, Some("IC_elsewhere"), 0, true, "- [ ] Anything").unwrap_err(),
    );
    assert!(missing.message.contains("Refresh"), "{missing:?}");

    let no_box =
        ApiError::from(tick(&h, stream, Some("IC_bot"), 5, true, BOT_COMMENT).unwrap_err());
    assert_eq!(no_box.kind, ApiErrorKind::Invalid);
    assert!(h.github.body_updates.lock().unwrap().is_empty());
}

#[test]
fn github_errors_are_shown_and_logged() {
    let (h, stream, _number) = with_tasks("tasks-github-error");
    *h.github.body_update_failure.lock().unwrap() =
        Some("GraphQL: Resource not accessible by integration".to_owned());

    let error = ApiError::from(tick(&h, stream, Some("IC_bot"), 0, true, BOT_COMMENT).unwrap_err());
    let detail = error.detail.clone().unwrap_or_default();
    assert!(detail.contains("Resource not accessible"), "{error:?}");
    assert_eq!(
        last_log(&h),
        ("set_pull_request_task".to_owned(), ActionStatus::Failed)
    );
}
