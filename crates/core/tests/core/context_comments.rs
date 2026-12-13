//! Threaded comments on the stream's context doc, from people and agents:
//! threads as trees, where any comment can be answered, reactions, resolving,
//! and each comment pinned to the doc's revision when it was written.
use mergetray_core::context_comments::ContextThread;
use mergetray_core::ids::ContextCommentId;
use mergetray_core::sessions::{Session, SessionState};
use serde_json::{Value, json};

use super::external_actions::{body, tool};
use super::*;

const DOC: &str =
    "## Problem\n\nRefreshes lag.\n\n## Approach\n\nRefresh **everything**, every\ntime.";

fn agent(session: &Session) -> Actor {
    Actor::Agent {
        session_id: session.id,
    }
}

fn comment_as(
    h: &Harness,
    actor: Actor,
    stream: StreamId,
    thread: Option<ContextCommentId>,
    section: Option<&str>,
    text: &str,
) -> Result<ContextCommentId, CoreError> {
    quote_as(h, actor, stream, thread, section, None, text)
}

fn quote_as(
    h: &Harness,
    actor: Actor,
    stream: StreamId,
    thread: Option<ContextCommentId>,
    section: Option<&str>,
    quote: Option<&str>,
    text: &str,
) -> Result<ContextCommentId, CoreError> {
    let outcome = h.core.dispatch(
        actor,
        Action::AddContextComment {
            stream_id: stream,
            reply_to: thread,
            section: section.map(ToOwned::to_owned),
            quote: quote.map(ToOwned::to_owned),
            body: text.to_owned(),
        },
    )?;
    let ActionOutcome::ContextCommentsChanged { comment_id, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    Ok(comment_id)
}

fn comment(
    h: &Harness,
    stream: StreamId,
    thread: Option<ContextCommentId>,
    text: &str,
) -> Result<ContextCommentId, CoreError> {
    comment_as(h, Actor::Human, stream, thread, None, text)
}

fn threads(h: &Harness, stream: StreamId) -> Vec<ContextThread> {
    h.detail(stream).context_threads
}

/// A stream with `DOC` at revision 1.
fn stream_with_doc(h: &Harness) -> StreamId {
    let stream = h.create("Debounce", None, None);
    let _outcome = h
        .dispatch(Action::EditContext {
            stream_id: stream,
            base_revision: 0,
            markdown: DOC.to_owned(),
            reason: String::new(),
        })
        .unwrap();
    stream
}

/// A stream with `DOC`, and an idle session on it.
fn stream_with_session(h: &Harness) -> (StreamId, Session, CloneFixture) {
    let fixture = h.register_clone("widgets");
    let stream = h.create("Debounce", Some(fixture.repository), None);
    let _outcome = h
        .dispatch(Action::EditContext {
            stream_id: stream,
            base_revision: 0,
            markdown: DOC.to_owned(),
            reason: String::new(),
        })
        .unwrap();
    let (session, _) = h.start_session(stream, "reply Plan").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    (stream, session, fixture)
}

#[test]
fn a_person_starts_a_thread_on_a_section_and_replies_in_it() {
    let h = harness();
    let stream = stream_with_doc(&h);

    let root = comment_as(
        &h,
        Actor::Human,
        stream,
        None,
        Some("approach"),
        "  Why all of it?  ",
    )
    .unwrap();
    let reply = comment(&h, stream, Some(root), "Because it's simple.").unwrap();
    // A reply answers the comment it was given, at any depth, in the same thread.
    let nested = comment(&h, stream, Some(reply), "Fair.").unwrap();
    let deeper = comment(&h, stream, Some(nested), "Agreed.").unwrap();
    let sibling = comment(&h, stream, Some(root), "Or debounce?").unwrap();

    let list = threads(&h, stream);
    assert_eq!(list.len(), 1);
    let thread = &list[0];
    assert_eq!(thread.id, root);
    assert_eq!(
        thread.section.as_deref(),
        Some("Approach"),
        "named as the doc spells it"
    );
    assert_eq!(thread.resolved_at, None);
    assert_eq!(thread.quote, None);
    let ids: Vec<_> = thread.comments.iter().map(|c| c.id).collect();
    assert_eq!(
        ids,
        vec![root, reply, nested, deeper, sibling],
        "oldest first"
    );
    let parents: Vec<_> = thread.comments.iter().map(|c| c.parent_id).collect();
    assert_eq!(
        parents,
        vec![None, Some(root), Some(reply), Some(nested), Some(root)]
    );
    let first = &thread.comments[0];
    assert_eq!(first.body, "Why all of it?");
    assert_eq!(first.actor, ActorKind::Human);
    assert_eq!(first.session_id, None);
    assert_eq!(
        first.revision, 1,
        "pinned to the doc's version when written"
    );
    assert!(thread.comments.iter().all(|c| c.thread_id == root));

    let events = &h.detail(stream).events;
    let commented = events
        .iter()
        .filter(|event| matches!(&event.payload, EventPayload::ContextCommented { .. }))
        .count();
    assert_eq!(commented, 5, "{events:?}");
    assert!(events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ContextCommented { comment_id, reply: false, section: Some(section), .. }
            if *comment_id == root && section == "Approach"
    )));
    let log = h.core.action_log(1).unwrap();
    assert_eq!(log[0].kind, "add_context_comment");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

#[test]
fn a_person_edits_their_own_comments_and_deletes_any() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let root = comment(&h, stream, None, "Tpyo").unwrap();
    let update = comment_as(&h, agent(&session), stream, None, None, "Built it.").unwrap();
    let reply = comment(&h, stream, Some(root), "Reply").unwrap();

    let _edited = h
        .dispatch(Action::EditContextComment {
            stream_id: stream,
            comment_id: root,
            base: None,
            body: "Typo".to_owned(),
        })
        .unwrap();
    let first = &threads(&h, stream)[0].comments[0];
    assert_eq!(first.body, "Typo");
    assert!(first.edited_at.is_some());

    let theirs = h
        .dispatch(Action::EditContextComment {
            stream_id: stream,
            comment_id: update,
            base: None,
            body: "Didn't".to_owned(),
        })
        .unwrap_err();
    assert!(theirs.to_string().contains("your own comments"), "{theirs}");

    // A deleted comment with replies stays as a marker, so the thread still reads.
    let delete = |id| {
        h.dispatch(Action::DeleteContextComment {
            stream_id: stream,
            comment_id: id,
        })
    };
    let _deleted = delete(root).unwrap();
    let list = threads(&h, stream);
    assert_eq!(list.len(), 2);
    let kept = &list[0].comments[0];
    assert_eq!(kept.id, root);
    assert!(kept.deleted_at.is_some());
    assert_eq!(kept.body, "", "a deleted comment's text is gone");
    assert!(kept.reactions.is_empty());
    let twice = delete(root).unwrap_err();
    assert!(twice.to_string().contains("already deleted"), "{twice}");
    let gone = h
        .dispatch(Action::EditContextComment {
            stream_id: stream,
            comment_id: root,
            base: None,
            body: "Back".to_owned(),
        })
        .unwrap_err();
    assert!(gone.to_string().contains("deleted"), "{gone}");

    // With nothing left in it, the thread goes.
    let _reply_deleted = delete(reply).unwrap();
    let list = threads(&h, stream);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, update);

    // A person deletes an agent's comment too: they own the stream.
    let _update_deleted = delete(update).unwrap();
    assert!(threads(&h, stream).is_empty());
    assert!(h.detail(stream).events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ContextCommentDeleted { comment_id } if *comment_id == update
    )));
}

fn control(
    h: &Harness,
    session: &Session,
) -> (
    String,
    PathBuf,
    mergetray_core::external_actions::ControlServer,
) {
    let params = sessions::thread_start_params(session);
    let token = external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let server =
        mergetray_core::external_actions::ControlServer::start(Arc::clone(&h.core), socket.clone())
            .unwrap();
    (token, socket, server)
}

#[test]
fn session_mcp_lists_adds_reacts_and_resolves_comments() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let (token, socket, _server) = control(&h, &session);
    let question = comment(&h, stream, None, "Which approach?").unwrap();

    let listed = body(&tool(&socket, &token, "list_context_comments", &json!({})));
    assert_eq!(listed["revision"], 1);
    assert_eq!(listed["threads"][0]["id"], question.to_string());
    assert_eq!(listed["threads"][0]["comments"][0]["author"], "person");
    assert_eq!(
        listed["threads"][0]["comments"][0]["body"],
        "Which approach?"
    );
    assert_eq!(listed["resolvedThreads"], 0);

    let added = body(&tool(
        &socket,
        &token,
        "add_context_comment",
        &json!({"replyTo": question.to_string(), "body": "Debounce per stream."}),
    ));
    let reply = added["commentId"].as_str().unwrap().to_owned();
    assert_eq!(added["threadId"], question.to_string());

    let update = body(&tool(
        &socket,
        &token,
        "add_context_comment",
        &json!({"section": "Approach", "body": "Built the debounce."}),
    ));
    assert_eq!(update["threadId"], update["commentId"]);

    let _reacted = body(&tool(
        &socket,
        &token,
        "react_to_context_comment",
        &json!({"commentId": question.to_string(), "emoji": "✅"}),
    ));
    let _resolved = body(&tool(
        &socket,
        &token,
        "resolve_context_thread",
        &json!({"threadId": question.to_string()}),
    ));

    let open = body(&tool(&socket, &token, "list_context_comments", &json!({})));
    assert_eq!(open["threads"].as_array().unwrap().len(), 1);
    assert_eq!(open["resolvedThreads"], 1);
    let all = body(&tool(
        &socket,
        &token,
        "list_context_comments",
        &json!({"includeResolved": true}),
    ));
    let asked = &all["threads"][0];
    assert_eq!(asked["resolved"], true);
    assert_eq!(asked["comments"][0]["reactions"][0]["emoji"], "✅");
    assert_eq!(asked["comments"][1]["id"], reply);
    assert_eq!(asked["comments"][1]["author"], "you");
    assert_eq!(asked["comments"][1]["parentId"], question.to_string());
    assert_eq!(asked["comments"][0]["parentId"], Value::Null);

    let refused = tool(
        &socket,
        &token,
        "add_context_comment",
        &json!({"section": "Nowhere", "body": "Hm"}),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
}
