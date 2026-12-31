//! The stream's context doc: versions for every applied change, a person's
//! edits checked against the revision they started from, and agents' edits,
//! which land at once and wait for a person to accept or undo them.
use mergetray_core::context::{ContextEdit, ProposalStatus};
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::ContextProposalId;
use mergetray_core::sessions::{ExecutionPolicy, Session, SessionProvider, SessionState};
use serde_json::{Value, json};

use super::external_actions::{body, tool};
use super::*;

const DOC: &str = "## Problem\n\nRefreshes lag.\n\n## Approach\n\nRefresh everything.";

fn edit(h: &Harness, stream: StreamId, base: u32, markdown: &str) -> Result<u32, CoreError> {
    let outcome = h.dispatch(Action::EditContext {
        stream_id: stream,
        base_revision: base,
        markdown: markdown.to_owned(),
        reason: String::new(),
    })?;
    let ActionOutcome::ContextChanged { revision, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    Ok(revision)
}

fn agent(session: &Session) -> Actor {
    Actor::Agent {
        session_id: session.id,
    }
}

/// An agent's edit: its id and the revision it wrote.
fn agent_edit(
    h: &Harness,
    session: &Session,
    section: Option<&str>,
    edit: ContextEdit,
    base: u32,
) -> Result<(ContextProposalId, u32), CoreError> {
    let outcome = h.core.dispatch(
        agent(session),
        Action::AgentEditContext {
            stream_id: session.stream_id,
            doc: None,
            section: section.map(ToOwned::to_owned),
            edit,
            reason: "Debounce per stream".to_owned(),
            base_revision: base,
        },
    )?;
    let ActionOutcome::AgentContextEdited {
        proposal, revision, ..
    } = outcome
    else {
        panic!("unexpected outcome {outcome:?}");
    };
    Ok((proposal.id, revision))
}

fn replace(body: &str) -> ContextEdit {
    ContextEdit::Replace {
        body: body.to_owned(),
    }
}

fn undo(h: &Harness, stream: StreamId, ids: Vec<ContextProposalId>) -> Result<u32, CoreError> {
    let outcome = h.dispatch(Action::UndoContextEdits {
        stream_id: stream,
        proposal_ids: ids,
    })?;
    let ActionOutcome::ContextChanged { revision, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    Ok(revision)
}

/// A stream with `DOC` at revision 1, and an idle session on it.
fn stream_with_session(h: &Harness) -> (StreamId, Session, CloneFixture) {
    let fixture = h.register_clone("widgets");
    let stream = h.create("Debounce", Some(fixture.repository), None);
    assert_eq!(edit(h, stream, 0, DOC).unwrap(), 1);
    let (session, _) = h.start_session(stream, "reply Plan").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    (stream, session, fixture)
}

#[test]
fn a_persons_edit_writes_a_version_and_a_stale_base_is_refused() {
    let h = harness();
    let stream = h.create("Context", None, None);
    assert_eq!(h.detail(stream).context.revision, 0);

    assert_eq!(edit(&h, stream, 0, DOC).unwrap(), 1);
    let detail = h.detail(stream);
    assert_eq!(detail.summary.stream.intent, DOC);
    assert_eq!(detail.context.revision, 1);

    // Someone else wrote revision 1; an editor still on revision 0 must not overwrite it.
    let error = edit(&h, stream, 0, "Mine").unwrap_err();
    assert!(matches!(error, CoreError::Conflict { .. }), "{error}");
    assert_eq!(h.detail(stream).summary.stream.intent, DOC);
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );

    let unchanged = edit(&h, stream, 1, DOC).unwrap();
    assert_eq!(unchanged, 1, "saving the same text writes no version");

    let versions = h.core.context_history(stream).unwrap();
    assert_eq!(versions.len(), 1);
    let version = &versions[0];
    assert_eq!((version.revision, version.markdown.as_str()), (1, DOC));
    assert_eq!(version.actor, ActorKind::Human);
    assert_eq!(version.session_id, None);
    assert_eq!(version.review, None);
    assert_eq!(version.sections, vec!["Problem", "Approach"]);
    let events = &h.detail(stream).events;
    assert!(
        events.iter().any(|event| matches!(
            &event.payload,
            EventPayload::ContextEdited { revision: 1, .. }
        )),
        "{events:?}"
    );
}

#[test]
fn an_agents_edit_lands_at_once_and_waits_for_review() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);

    let (id, revision) = agent_edit(
        &h,
        &session,
        Some("approach"),
        replace("Debounce refreshes per stream."),
        1,
    )
    .unwrap();
    assert_eq!(revision, 2);
    let detail = h.detail(stream);
    assert_eq!(
        detail.summary.stream.intent,
        "## Problem\n\nRefreshes lag.\n\n## Approach\n\nDebounce refreshes per stream."
    );
    assert_eq!(detail.context.revision, 2);
    let pending = &detail.context.proposals[0];
    assert_eq!(pending.id, id);
    assert_eq!(pending.status, ProposalStatus::Pending);
    assert_eq!(pending.section.as_deref(), Some("Approach"));
    assert_eq!(pending.before.as_deref(), Some("Refresh everything."));
    assert_eq!(pending.after, "Debounce refreshes per stream.");
    assert_eq!(pending.reason, "Debounce per stream");
    assert_eq!(pending.session_id, session.id);
    assert_eq!(pending.revision, 2);
    let logged = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(logged.actor_session_id, Some(session.id));
    let version = h.core.context_history(stream).unwrap().remove(0);
    assert_eq!(version.actor, ActorKind::Agent);
    assert_eq!(version.session_id, Some(session.id));
    assert_eq!(version.review, Some(ProposalStatus::Pending));
    assert_eq!(version.sections, vec!["Approach"]);
    assert_eq!(version.reason, "Debounce per stream");

    let accepted = h
        .dispatch(Action::AcceptContextEdits {
            stream_id: stream,
            proposal_ids: vec![id],
        })
        .unwrap();
    let ActionOutcome::ContextChanged { revision, .. } = accepted else {
        panic!("unexpected outcome {accepted:?}");
    };
    assert_eq!(revision, 2, "accepting changes no text");
    assert!(h.detail(stream).context.proposals.is_empty());
    let version = h.core.context_history(stream).unwrap().remove(0);
    assert_eq!(version.review, Some(ProposalStatus::Accepted));

    let again = undo(&h, stream, vec![id]);
    assert!(again.is_err(), "an accepted edit can't be undone");
}

#[test]
fn undo_goes_back_one_turn_at_a_time() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    // First turn: Approach twice, then Acceptance added.
    let (one, rev) = agent_edit(&h, &session, Some("Approach"), replace("One"), 1).unwrap();
    let (two, rev) = agent_edit(&h, &session, Some("Approach"), replace("Two"), rev).unwrap();
    let (added, rev) =
        agent_edit(&h, &session, Some("Acceptance"), replace("- [ ] Done"), rev).unwrap();
    let first_turn = h.detail(stream).summary.stream.intent;
    // Second turn.
    let _turn = h.follow_up(session.id, "reply Again").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let (problem, _) =
        agent_edit(&h, &session, Some("Problem"), replace("Bursts lag."), rev).unwrap();
    let pending = h.detail(stream).context.proposals;
    assert_eq!(pending.len(), 4);
    assert_eq!(pending[0].batch, pending[2].batch);
    assert_ne!(pending[2].batch, pending[3].batch);

    // Undo the latest turn: only Problem goes back.
    let revision = undo(&h, stream, vec![problem]).unwrap();
    assert_eq!(h.detail(stream).summary.stream.intent, first_turn);
    let version = h.core.context_history(stream).unwrap().remove(0);
    assert_eq!(version.revision, revision);
    assert_eq!(version.actor, ActorKind::Human);
    assert_eq!(version.action, "undo_context_edits");
    assert_eq!(version.sections, vec!["Problem"]);

    // Then the turn before, in reverse: Acceptance goes, Approach is the person's again.
    let _revision = undo(&h, stream, vec![one, two, added]).unwrap();
    let detail = h.detail(stream);
    assert_eq!(detail.summary.stream.intent, DOC);
    assert!(detail.context.proposals.is_empty());
    assert!(detail.events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::ContextEditsDecided {
            accepted: false,
            ..
        }
    )));
}

#[test]
fn undo_refuses_to_overwrite_what_a_person_changed_since() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let (approach, r) = agent_edit(&h, &session, Some("Approach"), replace("Agent's"), 1).unwrap();
    let (problem, r) =
        agent_edit(&h, &session, Some("Problem"), replace("Agent's problem"), r).unwrap();
    let person = h
        .detail(stream)
        .summary
        .stream
        .intent
        .replace("## Approach\n\nAgent's", "## Approach\n\nPerson's");
    assert_eq!(edit(&h, stream, r, &person).unwrap(), r + 1);

    let error = undo(&h, stream, vec![approach, problem]).unwrap_err();
    assert!(error.to_string().contains("Approach"), "{error}");
    assert_eq!(h.detail(stream).summary.stream.intent, person);
}

#[test]
fn only_people_edit_and_decide_and_only_open_sessions_edit_as_agents() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let other = h.create("Other", None, None);
    for action in [
        Action::EditContext {
            stream_id: stream,
            base_revision: 1,
            markdown: "Agent wrote this".to_owned(),
            reason: String::new(),
        },
        Action::EditStream {
            stream_id: stream,
            title: None,
            intent: Some("Agent wrote this".to_owned()),
        },
        Action::AcceptContextEdits {
            stream_id: stream,
            proposal_ids: vec![],
        },
        Action::UndoContextEdits {
            stream_id: stream,
            proposal_ids: vec![],
        },
        Action::RestoreContextVersion {
            stream_id: stream,
            revision: 1,
            base_revision: 1,
        },
    ] {
        let error = h.core.dispatch(agent(&session), action).unwrap_err();
        assert!(
            error.to_string().contains("cannot take this action"),
            "{error}"
        );
    }
    h.set_cross_stream_and_automation_mcp(false);
    let cross_stream_denied = h
        .core
        .dispatch(
            agent(&session),
            Action::AgentEditContext {
                stream_id: other,
                doc: None,
                section: Some("Approach".to_owned()),
                edit: replace("Elsewhere"),
                reason: String::new(),
                base_revision: 0,
            },
        )
        .unwrap_err();
    assert!(
        cross_stream_denied
            .to_string()
            .contains("must be in this session's stream tree"),
        "{cross_stream_denied}"
    );
    let person = h.dispatch(Action::AgentEditContext {
        stream_id: stream,
        doc: None,
        section: Some("Approach".to_owned()),
        edit: replace("Mine"),
        reason: String::new(),
        base_revision: 1,
    });
    assert!(person.is_err(), "people edit with edit_context");

    let _ended = h
        .dispatch(Action::EndSession {
            session_id: session.id,
        })
        .unwrap();
    let ended = agent_edit(&h, &session, Some("Approach"), replace("Late"), 1).unwrap_err();
    assert!(ended.to_string().contains("session has ended"), "{ended}");
}

fn control(h: &Harness, session: &Session) -> (String, PathBuf, ControlServer) {
    let params = sessions::thread_start_params(session);
    let token = external_actions::read_thread_token(&params);
    let socket = h.worktrees.path().join("signals.control.sock");
    let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    (token, socket, server)
}

#[test]
fn session_mcp_reads_and_edits_the_context() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let (token, socket, _server) = control(&h, &session);

    let read = body(&tool(&socket, &token, "read_context", &json!({})));
    assert_eq!(read["revision"], 1);
    assert_eq!(read["markdown"], DOC);
    assert_eq!(read["docs"][0]["doc"], Value::Null);
    assert_eq!(read["docs"][0]["sections"], json!(["Problem", "Approach"]));

    let edited = body(&tool(
        &socket,
        &token,
        "edit_context",
        &json!({"section": "Approach", "replace": "Debounce per stream.", "reason": "Bursts", "baseRevision": 1}),
    ));
    assert_eq!(edited["status"], "applied");
    assert_eq!(edited["revision"], 2);
    let id = edited["editId"].as_str().unwrap();
    let pending = h.detail(stream).context.proposals;
    assert_eq!(pending[0].id.to_string(), id);

    let theirs = h
        .detail(stream)
        .summary
        .stream
        .intent
        .replace("Refreshes lag.", "Refreshes lag a lot.");
    assert_eq!(edit(&h, stream, 2, &theirs).unwrap(), 3);
    let conflict = body(&tool(
        &socket,
        &token,
        "edit_context",
        &json!({"section": "Approach", "replace": "Again", "reason": "Bursts", "baseRevision": 2}),
    ));
    assert_eq!(conflict["status"], "conflict");
    assert_eq!(conflict["revision"], 3);
    assert_eq!(conflict["markdown"], theirs);

    let invalid = tool(
        &socket,
        &token,
        "edit_context",
        &json!({"section": "Approach", "reason": "Neither", "baseRevision": 3}),
    );
    assert_eq!(invalid["result"]["isError"], true, "{invalid}");

    let history = body(&tool(&socket, &token, "context_history", &json!({})));
    assert_eq!(history["versions"][0]["revision"], 3);
    assert_eq!(history["versions"][0]["actor"], "human");
}

#[test]
fn an_agent_adds_an_image_to_its_own_streams_context() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let other = h.create("Elsewhere", None, None);
    let worktree = PathBuf::from(&h.detail(stream).environment.unwrap().environment.path);
    let shots_dir = worktree.join("screenshots");
    std::fs::create_dir_all(&shots_dir).unwrap();
    let shot = shots_dir.join("drafting.png");
    std::fs::write(&shot, b"png").unwrap();
    let add = |stream_id: StreamId, path: &Path| {
        h.core.dispatch(
            agent(&session),
            Action::AddContextImage {
                stream_id,
                path: path.to_str().unwrap().to_owned(),
            },
        )
    };

    // The stream has no images yet; a symlink-free image inside the worktree copies without prompting.
    let ActionOutcome::ContextImageAdded { path: stored, .. } = add(stream, &shot).unwrap() else {
        panic!("expected ContextImageAdded");
    };
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "add_context_image");
    assert_eq!(record.status, ActionStatus::Succeeded);
    assert_eq!(
        h.core.context_image(stream, &stored).unwrap(),
        "data:image/png;base64,cG5n"
    );

    // Not another stream's doc outside the session's stream tree when cross-stream orchestration is off.
    h.set_cross_stream_and_automation_mcp(false);
    let elsewhere = add(other, &shot).unwrap_err();
    assert!(
        !matches!(elsewhere, CoreError::NotFound { .. }),
        "refused, not missing: {elsewhere}"
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );

    // Unsupported extension, final symlink, and symlinked intermediate directory inside the worktree are refused.
    let notes = worktree.join("notes.txt");
    std::fs::write(&notes, b"text").unwrap();
    assert!(matches!(add(stream, &notes), Err(CoreError::Invalid(_))));
    let link = worktree.join("link.png");
    std::os::unix::fs::symlink(&shot, &link).unwrap();
    assert!(matches!(add(stream, &link), Err(CoreError::Invalid(_))));

    let outside = tempfile::tempdir().unwrap();
    let outside_shot = outside.path().join("outside.png");
    std::fs::write(&outside_shot, b"outside").unwrap();
    let dir_link = worktree.join("dir-link");
    std::os::unix::fs::symlink(outside.path(), &dir_link).unwrap();
    assert!(matches!(
        add(stream, &dir_link.join("outside.png")),
        Err(CoreError::Invalid(_))
    ));

    // Path outside the worktree requires human approval via dispatch. Traversal via `..` is
    // outside too, and refused before asking, since the copy never follows `..`.
    assert!(matches!(
        add(stream, &outside_shot),
        Err(CoreError::ContextImageApprovalRequired)
    ));
    std::fs::write(worktree.join("..").join("escaped.png"), b"escaped").unwrap();
    let escaped = add(stream, &worktree.join("..").join("escaped.png")).unwrap_err();
    assert!(
        escaped.to_string().contains("parent directory"),
        "{escaped}"
    );

    // Human file-picker uploads outside any worktree remain unrestricted.
    let ActionOutcome::ContextImageAdded {
        path: human_stored, ..
    } = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: outside_shot.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    assert_eq!(
        h.core.context_image(stream, &human_stored).unwrap(),
        "data:image/png;base64,b3V0c2lkZQ=="
    );
}

#[test]
fn session_mcp_adds_a_context_image_ready_to_link() {
    let h = harness();
    let (stream, session, _fixture) = stream_with_session(&h);
    let (token, socket, _server) = control(&h, &session);
    let worktree = PathBuf::from(&h.detail(stream).environment.unwrap().environment.path);
    let shot = worktree.join("drafting.png");
    std::fs::write(&shot, b"png").unwrap();

    let added = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": shot.to_str().unwrap()}),
    ));
    let stored = added["path"].as_str().unwrap();
    assert_ne!(stored, shot.to_str().unwrap());
    assert_eq!(added["markdown"], format!("![]({stored})"));
    assert_eq!(
        h.core.context_image(stream, stored).unwrap(),
        "data:image/png;base64,cG5n"
    );

    let notes = worktree.join("notes.txt");
    std::fs::write(&notes, b"text").unwrap();
    let refused = tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": notes.to_str().unwrap()}),
    );
    assert_eq!(refused["result"]["isError"], true, "{refused}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test exercises request, decline, approve, single-use claim, and re-prompting for outside images"
)]
fn session_mcp_requests_human_approval_for_context_image_outside_worktree() {
    use mergetray_core::sessions::{ApprovalDecision, ApprovalKind, ApprovalStatus};

    let h = harness();
    let fixture = h.register_clone("ctx-img-approval");
    let stream = h.create("External screenshot", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let (token, socket, _server) = control(&h, &session);

    let outside = tempfile::tempdir().unwrap();
    let host_image = outside.path().join("desktop-shot.png");
    std::fs::write(&host_image, b"host-png").unwrap();
    let host_path = host_image.to_str().unwrap();

    // First request creates a pending ContextImage approval showing the path, without copying yet.
    let first = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": host_path}),
    ));
    assert_eq!(first["status"], "approval_required");
    assert_eq!(first["path"], host_path);
    let declined_id: mergetray_core::ids::ApprovalId =
        serde_json::from_value(first["approvalId"].clone()).unwrap();
    let detail = h.session(session.id);
    assert_eq!(
        detail.summary.session.state,
        SessionState::WaitingForApproval
    );
    let pending = detail
        .approvals
        .iter()
        .find(|approval| approval.id == declined_id)
        .unwrap();
    assert_eq!(pending.kind, ApprovalKind::ContextImage);
    assert_eq!(pending.status, ApprovalStatus::Pending);
    assert_eq!(pending.request.path.as_deref(), Some(host_path));
    assert!(pending.request.copied_path.is_none());

    // AcceptForSession is refused: external images must be approved individually.
    assert!(
        h.dispatch(Action::ResolveApproval {
            approval_id: declined_id,
            decision: ApprovalDecision::AcceptForSession,
        })
        .is_err()
    );

    // Declining resolves the approval without copying anything.
    let _declined = h
        .dispatch(Action::ResolveApproval {
            approval_id: declined_id,
            decision: ApprovalDecision::Decline,
        })
        .unwrap();
    let after_decline = h.session(session.id);
    let declined_entry = after_decline
        .approvals
        .iter()
        .find(|approval| approval.id == declined_id)
        .unwrap();
    assert_eq!(declined_entry.status, ApprovalStatus::Declined);
    assert!(declined_entry.request.copied_path.is_none());
    assert!(
        !h.worktrees
            .path()
            .with_file_name("context-images")
            .join(stream.to_string())
            .exists(),
        "declined approval must not copy the image"
    );

    // The next call says the person declined, once, without asking again.
    let told = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": host_path}),
    ));
    assert_eq!(told["status"], "declined", "{told}");
    assert_eq!(told["approvalId"], first["approvalId"]);

    // Requesting again and approving copies the file into the stream's context images.
    let second = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": host_path}),
    ));
    assert_eq!(second["status"], "approval_required");
    let accepted_id: mergetray_core::ids::ApprovalId =
        serde_json::from_value(second["approvalId"].clone()).unwrap();
    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: accepted_id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let after_accept = h.session(session.id);
    let accepted_entry = after_accept
        .approvals
        .iter()
        .find(|approval| approval.id == accepted_id)
        .unwrap();
    assert_eq!(accepted_entry.status, ApprovalStatus::Accepted);
    let copied_path = accepted_entry
        .request
        .copied_path
        .as_deref()
        .expect("approved context image records its copied path");
    assert_eq!(
        h.core.context_image(stream, copied_path).unwrap(),
        "data:image/png;base64,aG9zdC1wbmc="
    );

    // Re-calling add_context_image with the same path in the same session returns the already-copied
    // image without re-reading the host path (even after the original file is removed).
    std::fs::remove_file(&host_image).unwrap();
    let claimed = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": host_path}),
    ));
    assert_eq!(claimed["path"], copied_path);
    assert_eq!(claimed["markdown"], format!("![]({copied_path})"));

    // A different outside path still requires a fresh approval.
    let other_image = outside.path().join("other.png");
    std::fs::write(&other_image, b"other").unwrap();
    let third = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": other_image.to_str().unwrap()}),
    ));
    assert_eq!(third["status"], "approval_required");
}

#[test]
fn a_linked_image_outside_a_stream_without_images_says_so() {
    let h = harness();
    let stream = h.create("No images yet", None, None);
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("drafting.png");
    std::fs::write(&shot, b"png").unwrap();
    let outside = |h: &Harness| {
        let error = h
            .core
            .context_image(stream, shot.to_str().unwrap())
            .unwrap_err();
        assert!(matches!(error, CoreError::Invalid(_)), "{error}");
        assert_eq!(
            error.to_string(),
            "That image isn't in this stream's context."
        );
    };

    // No stream has images yet.
    outside(&h);

    // Other streams have images, but this one has no folder of its own.
    let other = h.create("Has images", None, None);
    let _added = h
        .dispatch(Action::AddContextImage {
            stream_id: other,
            path: shot.to_str().unwrap().to_owned(),
        })
        .unwrap();
    outside(&h);
}

fn session_with_policy(h: &Harness, stream: StreamId, policy: ExecutionPolicy) -> Session {
    let outcome = h
        .dispatch(Action::StartSession {
            approval_level: None,
            provider: SessionProvider::Codex,
            execution_policy: policy,
            stream_id: stream,
            prompt: "reply Done".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = outcome else {
        panic!("unexpected outcome {outcome:?}");
    };
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    *session
}

#[test]
fn automatic_steps_add_context_images_and_observation_sessions_cannot() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Screenshots", Some(fixture.repository), None);
    let automatic = session_with_policy(&h, stream, ExecutionPolicy::WorktreeOnly);
    let worktree = PathBuf::from(&h.detail(stream).environment.unwrap().environment.path);
    let shot = worktree.join("drafting.png");
    std::fs::write(&shot, b"png").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let outside_shot = outside.path().join("outside.png");
    std::fs::write(&outside_shot, b"outside").unwrap();
    let add = |session: &Session, path: &Path| {
        h.core.dispatch(
            agent(session),
            Action::AddContextImage {
                stream_id: stream,
                path: path.to_str().unwrap().to_owned(),
            },
        )
    };

    // An automatic step may add symlink-free images from its own worktree without prompting.
    let ActionOutcome::ContextImageAdded { path: stored, .. } = add(&automatic, &shot).unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    assert_eq!(
        h.core.context_image(stream, &stored).unwrap(),
        "data:image/png;base64,cG5n"
    );
    // An automatic step cannot attach images outside its worktree (no human prompt path).
    let outside_error = add(&automatic, &outside_shot).unwrap_err();
    assert!(
        matches!(outside_error, CoreError::Invalid(_)),
        "expected refusal for WorktreeOnly outside image: {outside_error}"
    );
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: automatic.id,
        })
        .unwrap();

    let observing = session_with_policy(
        &h,
        stream,
        ExecutionPolicy::Observation { tools: Vec::new() },
    );
    let error = add(&observing, &shot).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Observation sessions cannot change"),
        "{error}"
    );
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "add_context_image");
    assert_eq!(record.status, ActionStatus::Failed);
    assert_eq!(record.actor_session_id, Some(observing.id));
}

#[test]
fn session_mcp_adds_context_image_for_another_stream_in_scope() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let fixture = h.register_clone("widgets");
    let parent = h.create("Parent stream", Some(fixture.repository), None);
    let child = h.create("Child stream", Some(fixture.repository), Some(parent));
    let unrelated = h.create("Unrelated stream", Some(fixture.repository), None);
    let oracle_id = match h.dispatch(Action::EnsureOracleStream).unwrap() {
        ActionOutcome::OracleStreamReady { stream, .. } => stream.id,
        other => panic!("expected OracleStreamReady, got {other:?}"),
    };

    let (session, _) = h.start_session(parent, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = external_actions::read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("context-image-scope.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Worktree image copied into child stream is readable under child, not parent.
    let worktree = PathBuf::from(&h.detail(parent).environment.unwrap().environment.path);
    let shot = worktree.join("child-shot.png");
    std::fs::write(&shot, b"png-child").unwrap();

    let added = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({
            "streamId": child,
            "path": shot.to_str().unwrap(),
        }),
    ));
    let stored = added["path"].as_str().unwrap();
    assert_eq!(added["markdown"], format!("![]({stored})"));
    assert_eq!(
        h.core.context_image(child, stored).unwrap(),
        "data:image/png;base64,cG5nLWNoaWxk"
    );
    assert!(
        h.core.context_image(parent, stored).is_err(),
        "image-serving boundary must reject reading child's image under parent"
    );

    // Outside-worktree image targeting child requires human approval, then copies into child.
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("external.png");
    std::fs::write(&external, b"png-ext").unwrap();
    let pending = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({
            "streamId": child,
            "path": external.to_str().unwrap(),
        }),
    ));
    assert_eq!(pending["status"], "approval_required", "{pending}");
    let approval_id =
        mergetray_core::ids::ApprovalId::parse(pending["approvalId"].as_str().unwrap()).unwrap();
    let _approved = h
        .dispatch(Action::ResolveApproval {
            approval_id,
            decision: mergetray_core::sessions::ApprovalDecision::Accept,
        })
        .unwrap();
    let claimed = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({
            "streamId": child,
            "path": external.to_str().unwrap(),
        }),
    ));
    let claimed_path = claimed["path"].as_str().unwrap();
    assert_eq!(
        h.core.context_image(child, claimed_path).unwrap(),
        "data:image/png;base64,cG5nLWV4dA=="
    );
    assert!(h.core.context_image(parent, claimed_path).is_err());

    // Unrelated stream is refused when cross-stream orchestration is off, and Oracle is always refused.
    let denied_unrelated = tool(
        &socket,
        &token,
        "add_context_image",
        &json!({
            "streamId": unrelated,
            "path": shot.to_str().unwrap(),
        }),
    );
    assert_eq!(
        denied_unrelated["result"]["isError"], true,
        "{denied_unrelated}"
    );
    let denied_oracle = tool(
        &socket,
        &token,
        "add_context_image",
        &json!({
            "streamId": oracle_id,
            "path": shot.to_str().unwrap(),
        }),
    );
    assert_eq!(denied_oracle["result"]["isError"], true, "{denied_oracle}");
}

/// A session waiting on a hung turn, with its MCP control socket.
fn outside_image_session(
    h: &Harness,
    name: &str,
) -> (StreamId, Session, String, PathBuf, ControlServer) {
    let fixture = h.register_clone(name);
    let stream = h.create("External screenshot", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    let (token, socket, server) = control(h, &session);
    (stream, session, token, socket, server)
}

fn approval_id(response: &Value) -> mergetray_core::ids::ApprovalId {
    assert_eq!(response["status"], "approval_required", "{response}");
    serde_json::from_value(response["approvalId"].clone()).unwrap()
}

fn tool_error(response: &Value) -> String {
    assert_eq!(
        response.pointer("/result/isError"),
        Some(&json!(true)),
        "{response}"
    );
    response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap()
        .to_owned()
}

#[test]
fn session_mcp_refuses_a_missing_outside_image_without_asking() {
    let h = harness();
    let (_stream, session, token, socket, _server) = outside_image_session(&h, "ctx-img-missing");
    let outside = tempfile::tempdir().unwrap();
    let missing = outside.path().join("never-saved.png");

    let error = tool_error(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": missing.to_str().unwrap()}),
    ));
    assert!(error.contains("No image at"), "{error}");
    assert!(
        h.session(session.id).approvals.is_empty(),
        "a missing file must not create an approval"
    );
}

#[test]
fn session_mcp_finds_a_screenshot_named_with_a_narrow_no_break_space() {
    use mergetray_core::sessions::ApprovalDecision;

    let h = harness();
    let (stream, session, token, socket, _server) = outside_image_session(&h, "ctx-img-nnbsp");
    let outside = tempfile::tempdir().unwrap();
    let real = outside
        .path()
        .join("Screenshot 2026-12-29 at 9.36.51\u{202f}PM.png");
    std::fs::write(&real, b"shot").unwrap();
    let typed = outside
        .path()
        .join("Screenshot 2026-12-29 at 9.36.51 PM.png");
    let typed = typed.to_str().unwrap();

    let requested = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": typed}),
    ));
    let id = approval_id(&requested);
    let detail = h.session(session.id);
    let pending = detail.approvals.iter().find(|a| a.id == id).unwrap();
    assert_eq!(pending.request.path.as_deref(), real.to_str());

    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let claimed = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": typed}),
    ));
    let copied = claimed["path"].as_str().unwrap();
    assert_eq!(
        h.core.context_image(stream, copied).unwrap(),
        "data:image/png;base64,c2hvdA=="
    );
}

#[test]
fn approving_a_request_made_before_resolved_paths_finds_the_look_alike_file() {
    use mergetray_core::sessions::ApprovalDecision;

    let mut h = harness();
    let database = h.worktrees.path().join("ctx-img-legacy.sqlite");
    tasks::reopen(&mut h, &database);
    let (stream, _session, token, socket, _server) = outside_image_session(&h, "ctx-img-legacy");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(
        outside
            .path()
            .join("Screenshot 2026-12-29 at 9.36.51\u{202f}PM.png"),
        b"shot",
    )
    .unwrap();
    let typed = outside
        .path()
        .join("Screenshot 2026-12-29 at 9.36.51 PM.png");
    let typed = typed.to_str().unwrap();
    let id = approval_id(&body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": typed}),
    )));

    // Requests made before this fix stored only the path the agent typed.
    let conn = rusqlite::Connection::open(&database).unwrap();
    let updated = conn
        .execute(
            "UPDATE approvals SET rpc_request_id = json_remove(rpc_request_id, '$.resolvedPath')
             WHERE id = ?1",
            rusqlite::params![id],
        )
        .unwrap();
    assert_eq!(updated, 1);
    drop(conn);

    let _accepted = h
        .dispatch(Action::ResolveApproval {
            approval_id: id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap();
    let claimed = body(&tool(
        &socket,
        &token,
        "add_context_image",
        &json!({"path": typed}),
    ));
    let copied = claimed["path"].as_str().unwrap();
    assert_eq!(
        h.core.context_image(stream, copied).unwrap(),
        "data:image/png;base64,c2hvdA=="
    );
}

#[test]
fn session_mcp_retry_while_pending_returns_the_same_request() {
    let h = harness();
    let (_stream, session, token, socket, _server) = outside_image_session(&h, "ctx-img-pending");
    let outside = tempfile::tempdir().unwrap();
    let image = outside.path().join("shot.png");
    std::fs::write(&image, b"png").unwrap();
    let path = json!({"path": image.to_str().unwrap()});

    let first = approval_id(&body(&tool(&socket, &token, "add_context_image", &path)));
    let again = approval_id(&body(&tool(&socket, &token, "add_context_image", &path)));
    assert_eq!(first, again);
    assert_eq!(h.session(session.id).approvals.len(), 1);
}

#[test]
fn a_failed_copy_on_approve_resolves_the_request_and_tells_the_agent() {
    use mergetray_core::sessions::{ApprovalDecision, ApprovalStatus};

    let h = harness();
    let (_stream, session, token, socket, _server) = outside_image_session(&h, "ctx-img-failed");
    let outside = tempfile::tempdir().unwrap();
    let image = outside.path().join("moved.png");
    std::fs::write(&image, b"png").unwrap();
    let path = json!({"path": image.to_str().unwrap()});

    let id = approval_id(&body(&tool(&socket, &token, "add_context_image", &path)));
    std::fs::remove_file(&image).unwrap();

    // Approve shows the real error, and the request is no longer pending.
    let error = h
        .dispatch(Action::ResolveApproval {
            approval_id: id,
            decision: ApprovalDecision::Accept,
        })
        .unwrap_err();
    assert!(error.to_string().contains("No such file"), "{error}");
    let detail = h.session(session.id);
    let resolved = detail.approvals.iter().find(|a| a.id == id).unwrap();
    assert_ne!(resolved.status, ApprovalStatus::Pending);
    assert!(resolved.request.copied_path.is_none());
    assert_ne!(
        detail.summary.session.state,
        SessionState::WaitingForApproval
    );

    // The retry returns that error once, without a new request.
    let told = tool_error(&tool(&socket, &token, "add_context_image", &path));
    assert!(told.contains("No such file"), "{told}");
    assert_eq!(h.session(session.id).approvals.len(), 1);

    // After that, the missing file is refused up front, still without a new request.
    let refused = tool_error(&tool(&socket, &token, "add_context_image", &path));
    assert!(refused.contains("No image at"), "{refused}");
    assert_eq!(h.session(session.id).approvals.len(), 1);
}
