//! Comments on lines of a stream's diff: a person's own, before any pull
//! request. They anchor by line text, so they follow the code as it moves.
use super::*;
use mergetray_core::ids::ReviewCommentId;
use mergetray_core::review_comments::CodeComment;
use mergetray_core::review_comments::{CommentAuthor, CommentSide, CommentStatus};
use mergetray_core::stream_code::CodeScope;

/// A stream whose branch commits `a.ts`. The fixture comes back too: dropping it deletes the clone.
fn stream_with_file(h: &Harness, name: &str, text: &str) -> (StreamId, PathBuf, CloneFixture) {
    let fixture = h.register_clone(name);
    let stream = h.create("Comments", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    let path = PathBuf::from(&environment.path);
    std::fs::write(path.join("a.ts"), text).unwrap();
    git(&path, &["add", "."]);
    let _sha = commit(&path, "Add a");
    (stream, path, fixture)
}

fn add(h: &Harness, stream: StreamId, line: u32, text: &str, body: &str) -> ReviewCommentId {
    let outcome = h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.ts".to_owned(),
            side: CommentSide::New,
            line,
            line_text: text.to_owned(),
            body: body.to_owned(),
        })
        .unwrap();
    let ActionOutcome::ReviewCommentsChanged { comment_id, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    comment_id
}

fn read_code(
    h: &Harness,
    stream: StreamId,
    scope: CodeScope,
) -> mergetray_core::stream_code::StreamCode {
    h.core.stream_code(stream, scope).unwrap().unwrap()
}

fn comments(h: &Harness, stream: StreamId) -> Vec<CodeComment> {
    let code = read_code(h, stream, CodeScope::Branch);
    code.files
        .into_iter()
        .find(|file| file.path == "a.ts")
        .map_or_default(|file| file.comments)
}

#[test]
fn a_person_comments_replies_edits_resolves_and_deletes() {
    let mut h = harness();
    let database = h.worktrees.path().join("comments.sqlite");
    let open = || {
        Arc::new(
            Core::open(
                &database,
                deps(h.github.clone(), h.clock.clone(), h.worktrees.path()),
            )
            .unwrap(),
        )
    };
    let original = std::mem::replace(&mut h.core, open());
    let (stream, _path, _fixture) = stream_with_file(&h, "comment-life", "one\ntwo\nthree\n");

    let id = add(&h, stream, 2, "two", "Why two?");
    let listed = comments(&h, stream);
    assert_eq!(listed.len(), 1);
    let comment = &listed[0];
    assert_eq!(comment.id, id);
    assert_eq!(comment.anchor, Some(2));
    assert_eq!(comment.author, CommentAuthor::Person);
    assert_eq!(comment.status, CommentStatus::Open);
    let code = read_code(&h, stream, CodeScope::Branch);
    assert_eq!(code.open_comments, 1);

    let _replied = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: id,
            body: "Because one came first.".to_owned(),
        })
        .unwrap();
    let reply = comments(&h, stream)[0].replies[0].clone();
    assert_eq!(reply.body, "Because one came first.");

    let _edited = h
        .dispatch(Action::EditReviewComment {
            comment_id: id,
            reply_id: None,
            body: "Why two here?".to_owned(),
        })
        .unwrap();
    let edited = &comments(&h, stream)[0];
    assert_eq!(
        (edited.body.as_str(), edited.edited),
        ("Why two here?", true)
    );

    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: id,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    let resolved = &comments(&h, stream)[0];
    assert_eq!(resolved.status, CommentStatus::Resolved);
    assert_eq!(resolved.resolved_by, Some(CommentAuthor::Person));
    let saved = comments(&h, stream);
    h.core.shutdown();
    drop(std::mem::replace(&mut h.core, original));
    h.core = open();
    assert_eq!(comments(&h, stream), saved);
    let code = read_code(&h, stream, CodeScope::Branch);
    assert_eq!(code.open_comments, 0);
    let _reopened = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: id,
            status: CommentStatus::Open,
        })
        .unwrap();
    assert_eq!(comments(&h, stream)[0].resolved_by, None);

    let _reply_gone = h
        .dispatch(Action::DeleteReviewComment {
            comment_id: id,
            reply_id: Some(reply.id),
        })
        .unwrap();
    assert!(comments(&h, stream)[0].replies.is_empty());
    let _gone = h
        .dispatch(Action::DeleteReviewComment {
            comment_id: id,
            reply_id: None,
        })
        .unwrap();
    assert!(comments(&h, stream).is_empty());

    let events = h.detail(stream).events;
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ReviewCommentAdded { path, line: 2, .. } if path == "a.ts"
    )));
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ReviewCommentStatusChanged {
            status: CommentStatus::Resolved,
            ..
        }
    )));
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "delete_review_comment");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[0].stream_id, Some(stream));
}

#[test]
fn comments_follow_their_line_and_are_outdated_when_it_goes() {
    let h = harness();
    let (stream, path, _fixture) =
        stream_with_file(&h, "comment-anchor", "one\ntwo\n}\nthree\n}\n");
    let _two = add(&h, stream, 2, "two", "On two");
    let _brace = add(&h, stream, 5, "}", "On the second brace");

    // Lines added above move both comments down.
    std::fs::write(path.join("a.ts"), "zero\none\ntwo\n}\nthree\n}\n").unwrap();
    let moved = comments(&h, stream);
    let anchor = |body: &str| moved.iter().find(|c| c.body == body).unwrap().anchor;
    assert_eq!(anchor("On two"), Some(3));
    // Of the lines with the same text, the nearest to where it was.
    assert_eq!(anchor("On the second brace"), Some(6));

    // Its line is gone: the comment stays on the file, outdated.
    std::fs::write(path.join("a.ts"), "zero\none\n}\nthree\n}\n").unwrap();
    let outdated = comments(&h, stream);
    let two = outdated.iter().find(|c| c.body == "On two").unwrap();
    assert_eq!(two.anchor, None);
    assert_eq!(two.line, 2);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one session proves ownership and stream denials without repeating agent startup"
)]
fn authorship_and_stream_permissions_apply_to_comments_and_replies() {
    let h = harness();
    let (stream, _path, _fixture) = stream_with_file(&h, "comment-permissions", "one\ntwo\n");
    let other = h.create("Other", None, None);
    let mine = add(&h, stream, 1, "one", "Human comment");
    let (session, _) = h.start_session(stream, "reply Hello").unwrap();
    let run = |actor, action| h.core.dispatch(actor, action);
    let actor = Actor::Agent {
        session_id: session.id,
    };
    let action = |stream_id| Action::AddReviewComment {
        stream_id,
        path: "a.ts".to_owned(),
        side: CommentSide::New,
        line: 2,
        line_text: "two".to_owned(),
        body: "Agent comment".to_owned(),
    };
    assert!(run(actor, action(other)).is_err());
    let ActionOutcome::ReviewCommentsChanged {
        comment_id: agents, ..
    } = run(actor, action(stream)).unwrap()
    else {
        panic!("comment outcome")
    };
    assert_eq!(
        comments(&h, stream)[1].author,
        CommentAuthor::Agent {
            session_id: session.id
        }
    );
    for comment_id in [mine, agents] {
        let wrong = if comment_id == mine {
            actor
        } else {
            Actor::Human
        };
        assert!(
            run(
                wrong,
                Action::EditReviewComment {
                    comment_id,
                    reply_id: None,
                    body: "Changed".to_owned(),
                }
            )
            .is_err()
        );
        assert!(
            run(
                wrong,
                Action::DeleteReviewComment {
                    comment_id,
                    reply_id: None
                }
            )
            .is_err()
        );
    }
    let _reply = run(
        actor,
        Action::ReplyToReviewComment {
            comment_id: mine,
            body: "Agent reply".to_owned(),
        },
    )
    .unwrap();
    let reply = comments(&h, stream)[0].replies[0].id;
    // A reply ID from another thread must never authorize or delete that reply.
    assert!(
        run(
            actor,
            Action::DeleteReviewComment {
                comment_id: agents,
                reply_id: Some(reply),
            }
        )
        .is_err()
    );
    assert!(
        h.dispatch(Action::DeleteReviewComment {
            comment_id: mine,
            reply_id: Some(reply)
        })
        .is_err()
    );
    let _edited = run(
        actor,
        Action::EditReviewComment {
            comment_id: mine,
            reply_id: Some(reply),
            body: "Edited reply".to_owned(),
        },
    )
    .unwrap();
    assert_eq!(comments(&h, stream)[0].replies[0].body, "Edited reply");
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].actor_session_id, Some(session.id));
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    let _deleted = run(
        actor,
        Action::DeleteReviewComment {
            comment_id: mine,
            reply_id: Some(reply),
        },
    )
    .unwrap();
    assert!(comments(&h, stream)[0].replies.is_empty());
    let _closed = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: agents,
            status: CommentStatus::WontFix,
        })
        .unwrap();
    let other_comment = add(&h, other, 1, "one", "Elsewhere");
    for action in [
        Action::ReplyToReviewComment {
            comment_id: other_comment,
            body: "No".to_owned(),
        },
        Action::SetReviewCommentStatus {
            comment_id: other_comment,
            status: CommentStatus::Resolved,
        },
    ] {
        assert!(run(actor, action).is_err());
    }
    assert!(
        run(
            Actor::Sync,
            Action::SetReviewCommentStatus {
                comment_id: mine,
                status: CommentStatus::Resolved,
            }
        )
        .is_err()
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload,
        EventPayload::ReviewCommentEdited { reply_id: Some(id), .. } if id == reply))
    );
    assert!(
        h.detail(stream)
            .events
            .iter()
            .any(|event| matches!(event.payload,
        EventPayload::ReviewCommentDeleted { reply_id: Some(id), .. } if id == reply))
    );
}
