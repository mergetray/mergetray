//! Removing a repository: refusing while open streams or routines use it,
//! keeping archived streams by default, and optionally removing archived streams.

use mergetray_core::environments::EnvironmentHealth;
use mergetray_core::review_comments::CommentSide;
use mergetray_core::sessions::{ExecutionPolicy, SessionProvider};

use super::*;

fn remove_repository(
    h: &Harness,
    repository_id: RepositoryId,
    remove_archived_streams: bool,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::RemoveRepository {
        repository_id,
        remove_archived_streams,
    })
}

fn archive(h: &Harness, stream_id: StreamId) {
    let _outcome = h
        .dispatch(Action::SetAttention {
            stream_id,
            change: AttentionChange::Done,
        })
        .unwrap();
}

fn run_idle_codex_session(h: &Harness, stream_id: StreamId) -> mergetray_core::ids::SessionId {
    let _started = h
        .dispatch(Action::StartSession {
            stream_id,
            provider: SessionProvider::Codex,
            prompt: "reply done".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
            execution_policy: ExecutionPolicy::Ordinary,
            approval_level: None,
        })
        .unwrap();
    wait_until("codex session idle", || {
        let detail = h.detail(stream_id);
        detail
            .sessions
            .first()
            .is_some_and(|s| s.session.state == mergetray_core::sessions::SessionState::Idle)
    });
    h.detail(stream_id).sessions.first().unwrap().session.id
}

fn populate_rich_stream_records(h: &Harness, stream_id: StreamId) -> PathBuf {
    let _ready = h.dispatch(Action::EnsureEnvironment { stream_id }).unwrap();
    let session_id = run_idle_codex_session(h, stream_id);
    let _agent_rename = h
        .core
        .dispatch(
            Actor::Agent { session_id },
            Action::EditStream {
                stream_id,
                title: Some("Renamed by agent".to_owned()),
                intent: None,
            },
        )
        .unwrap();
    let _comment = h
        .dispatch(Action::AddContextComment {
            stream_id,
            reply_to: None,
            section: None,
            quote: None,
            body: "Note on context".to_owned(),
        })
        .unwrap();
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("shot.png");
    std::fs::write(&shot, b"png").unwrap();
    let ActionOutcome::ContextImageAdded { path: stored, .. } = h
        .dispatch(Action::AddContextImage {
            stream_id,
            path: shot.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    let images_dir = Path::new(&stored).parent().unwrap().to_path_buf();
    assert!(images_dir.exists());

    let _review_comment = h
        .dispatch(Action::AddReviewComment {
            stream_id,
            path: "file.txt".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "hello".to_owned(),
            body: "Looks fine".to_owned(),
        })
        .unwrap();

    let issue_ref = issue(42);
    h.github.add_issue(&issue_ref, "Old issue");
    let ActionOutcome::SourceLinked { link, .. } = h
        .dispatch(Action::LinkSource {
            stream_id,
            source: SourceInput::GithubIssue { issue: issue_ref },
        })
        .unwrap()
    else {
        panic!("expected SourceLinked");
    };
    let _viewed = h
        .dispatch(Action::SetCommentState {
            stream_id,
            link_id: link.id,
            comment_id: "IC_42".to_owned(),
            change: mergetray_core::actions::CommentChange::Viewed,
        })
        .unwrap();
    images_dir
}

#[test]
fn removing_an_unused_repository_deletes_the_record_and_keeps_the_local_clone() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let clone_path = fixture.clone.clone();

    // Non-human actors cannot remove repositories.
    let denied = h
        .core
        .dispatch(
            Actor::Automation,
            Action::RemoveRepository {
                repository_id: fixture.repository,
                remove_archived_streams: false,
            },
        )
        .unwrap_err();
    assert_eq!(ApiError::from(denied).kind, ApiErrorKind::Invalid);

    let outcome = remove_repository(&h, fixture.repository, false).unwrap();
    let ActionOutcome::RepositoryRemoved {
        repository,
        archived_streams_removed,
        worktrees_removed,
    } = outcome
    else {
        panic!("expected RepositoryRemoved, got {outcome:?}");
    };
    assert_eq!(repository.id, fixture.repository);
    assert_eq!(archived_streams_removed, 0);
    assert_eq!(worktrees_removed, 0);

    assert!(h.core.list_repositories().unwrap().is_empty());
    assert!(
        clone_path.exists(),
        "removing a repository must leave its local clone on disk"
    );

    let log = h.log("remove_repository");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[0].repository_id, Some(fixture.repository));
    assert_eq!(log[1].status, ActionStatus::Failed);

    // Removing again returns NotFound.
    let missing = remove_repository(&h, fixture.repository, false).unwrap_err();
    assert_eq!(ApiError::from(missing).kind, ApiErrorKind::NotFound);
}

#[test]
fn removing_a_repository_refuses_while_open_streams_exist() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let active = h.create("Active work", Some(fixture.repository), None);

    let error = ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(
        error.message.contains("1 open stream"),
        "unexpected error: {}",
        error.message
    );

    // Snoozed streams are still open and still block removal.
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: active,
            change: AttentionChange::Snoozed {
                until: None,
                scope: None,
            },
        })
        .unwrap();
    let error = ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(
        error.message.contains("1 open stream"),
        "unexpected error: {}",
        error.message
    );

    // Still present, and failures are logged.
    assert_eq!(h.core.list_repositories().unwrap().len(), 1);
    assert_eq!(h.log("remove_repository").len(), 2);
    assert!(
        h.log("remove_repository")
            .iter()
            .all(|entry| entry.status == ActionStatus::Failed)
    );

    // Moving the stream out unblocks removal.
    let _moved = h
        .dispatch(Action::MoveStream {
            stream_id: active,
            repository_id: None,
        })
        .unwrap();
    let outcome = remove_repository(&h, fixture.repository, false).unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::RepositoryRemoved {
            archived_streams_removed: 0,
            ..
        }
    ));
}

#[test]
fn removing_a_repository_refuses_while_unarchived_routines_or_scoped_workflows_reference_it() {
    let h = harness();
    let fixture = h.register_clone("widgets");

    // Create a routine draft targeting this repository.
    let ActionOutcome::WorkflowSaved { workflow } = h
        .dispatch(Action::CreateWorkflow {
            repository_id: Some(fixture.repository),
            time_zone: "UTC".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowSaved");
    };
    let routine_id = workflow.definition.id;

    // Rename the routine so we can check its name in the refusal.
    let mut renamed = workflow.definition.clone();
    renamed.name = "Nightly check".to_owned();
    let _saved = h
        .dispatch(Action::EditWorkflow {
            expected_revision: workflow.revision,
            definition: renamed,
        })
        .unwrap();

    // Open stream + routine reports both blockers.
    let open = h.create("Open work", Some(fixture.repository), None);
    let both = ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert!(
        both.message.contains("1 open stream") && both.message.contains("Nightly check"),
        "expected both open stream and routine in message: {}",
        both.message
    );

    archive(&h, open);

    // Routine alone still blocks removal.
    let routine_error =
        ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert_eq!(routine_error.kind, ApiErrorKind::Invalid);
    assert!(
        routine_error.message.contains("Nightly check"),
        "expected routine name in message: {}",
        routine_error.message
    );

    // Archiving the routine unblocks it.
    let _archived = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: routine_id,
        })
        .unwrap();

    // A custom stream workflow scoped specifically to this repository also blocks removal.
    let ActionOutcome::WorkflowSaved { workflow: attached } =
        h.dispatch(Action::CreateAttachedWorkflow).unwrap()
    else {
        panic!("expected WorkflowSaved");
    };
    let mut scoped = attached.definition.clone();
    scoped.name = "Widgets flow".to_owned();
    scoped.repository_ids = vec![fixture.repository];
    let _saved = h
        .dispatch(Action::EditWorkflow {
            expected_revision: attached.revision,
            definition: scoped,
        })
        .unwrap();

    let workflow_error =
        ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert_eq!(workflow_error.kind, ApiErrorKind::Invalid);
    assert!(
        workflow_error.message.contains("Widgets flow"),
        "expected workflow name in message: {}",
        workflow_error.message
    );

    // Archiving the repository-scoped workflow unblocks removal; built-in global
    // workflows and default-workflow mappings do not block removal.
    let _archived = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: attached.definition.id,
        })
        .unwrap();

    let outcome = remove_repository(&h, fixture.repository, false).unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::RepositoryRemoved {
            archived_streams_removed: 0,
            ..
        }
    ));
}

#[test]
fn removing_a_repository_keeps_archived_streams_by_default_and_allows_reregistering() {
    let h = harness();
    let fixture = h.register_clone("widgets");

    // Stream 1: worktree + session + context, then archived.
    let worktree_stream = h.create("Shipped feature", Some(fixture.repository), None);
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: worktree_stream,
            title: None,
            intent: Some("Keep this history.".to_owned()),
        })
        .unwrap();
    let _ready = h
        .dispatch(Action::EnsureEnvironment {
            stream_id: worktree_stream,
        })
        .unwrap();
    let _session_id = run_idle_codex_session(&h, worktree_stream);
    archive(&h, worktree_stream);

    // Stream 2: local checkout, archived without explicitly retiring its environment.
    let ActionOutcome::StreamCreated { stream: local } = h
        .dispatch(Action::CreateStream {
            title: "Local work".to_owned(),
            intent: String::new(),
            repository_id: Some(fixture.repository),
            parent_id: None,
            source: None,
            local_checkout: true,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    archive(&h, local.id);

    // Default behavior: keep archived streams.
    let ActionOutcome::RepositoryRemoved {
        archived_streams_removed,
        ..
    } = remove_repository(&h, fixture.repository, false).unwrap()
    else {
        panic!("expected RepositoryRemoved");
    };
    assert_eq!(archived_streams_removed, 0);

    // Both archived streams remain, detached from the removed repository.
    let detail = h.detail(worktree_stream);
    assert_eq!(detail.summary.stream.attention, Attention::Done);
    assert_eq!(detail.summary.stream.repository_id, None);
    assert!(detail.repository.is_none());
    assert_eq!(detail.summary.stream.intent, "Keep this history.");
    assert_eq!(detail.sessions.len(), 1);
    let env = detail.environment.as_ref().expect("environment kept");
    assert_eq!(env.environment.repository_id, None);
    assert_eq!(env.health, EnvironmentHealth::Retired);

    // Inspecting a kept archived stream's environment does not error.
    let inspection = h
        .core
        .inspect_environment(worktree_stream)
        .unwrap()
        .expect("environment inspection");
    assert_eq!(inspection.health, EnvironmentHealth::Retired);

    // Reopening a kept stream and trying to ensure its environment refuses
    // instead of treating its old worktree as a standalone folder.
    let _reopened = h
        .dispatch(Action::SetAttention {
            stream_id: worktree_stream,
            change: AttentionChange::Active,
        })
        .unwrap();
    let ensure_error = ApiError::from(
        h.dispatch(Action::EnsureEnvironment {
            stream_id: worktree_stream,
        })
        .unwrap_err(),
    );
    assert_eq!(ensure_error.kind, ApiErrorKind::Invalid);

    // Re-registering the same local clone works, including creating a new
    // local-checkout stream (the detached archived stream no longer holds the path).
    let ActionOutcome::RepositoryRegistered { repository: again } = h
        .dispatch(Action::RegisterRepository {
            path: fixture.clone.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected RepositoryRegistered");
    };
    let _local_again = h
        .dispatch(Action::CreateStream {
            title: "Fresh local work".to_owned(),
            intent: String::new(),
            repository_id: Some(again.id),
            parent_id: None,
            source: None,
            local_checkout: true,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap();
}

#[test]
fn removing_a_repository_with_remove_archived_streams_deletes_them_and_their_records() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let other_fixture = h.register_clone("gadgets");

    // Parent and child archived streams in the target repository.
    let parent = h.create("Parent archived", Some(fixture.repository), None);
    let child = h.create("Child archived", Some(fixture.repository), Some(parent));

    // A surviving stream in another repository parented under the archived stream.
    let survivor = h.create(
        "Surviving child",
        Some(other_fixture.repository),
        Some(parent),
    );

    // Give the parent rich records: worktree, session, agent MCP action, review comment,
    // context comment, context image, and linked issue + comment state.
    let images_dir = populate_rich_stream_records(&h, parent);

    // Archive both streams in the target repository (child first, then parent).
    archive(&h, child);
    // Detach survivor from parent? No, leave survivor under parent — wait:
    // parent can't be archived while survivor is open work, so archive survivor
    // or test with survivor archived too.
    archive(&h, survivor);
    archive(&h, parent);

    let ActionOutcome::RepositoryRemoved {
        archived_streams_removed,
        ..
    } = remove_repository(&h, fixture.repository, true).unwrap()
    else {
        panic!("expected RepositoryRemoved");
    };
    assert_eq!(archived_streams_removed, 2);

    // Target repo and its archived streams are gone; surviving stream remains with parent cleared.
    let remaining_repos: Vec<RepositoryId> = h
        .core
        .list_repositories()
        .unwrap()
        .into_iter()
        .map(|view| view.repository.id)
        .collect();
    assert_eq!(remaining_repos, vec![other_fixture.repository]);

    let remaining_streams: Vec<StreamId> = h
        .core
        .list_streams()
        .unwrap()
        .into_iter()
        .map(|summary| summary.stream.id)
        .collect();
    assert_eq!(remaining_streams, vec![survivor]);
    assert_eq!(h.detail(survivor).summary.stream.parent_id, None);

    // Context images directory removed, local clone still exists on disk.
    assert!(!images_dir.exists());
    assert!(fixture.clone.exists());

    // Action log still loads cleanly (including the agent's earlier action).
    let actions = h.core.action_log(50).unwrap();
    assert!(
        actions
            .iter()
            .any(|entry| entry.kind == "remove_repository")
    );
    assert!(actions.iter().any(|entry| entry.kind == "edit_stream"));
}

#[test]
fn removing_a_repository_refuses_while_archived_stream_has_working_session_and_revokes_access() {
    use mergetray_core::external_actions::ControlServer;
    use mergetray_core::sessions::SessionState;
    use serde_json::json;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Self-closing work", Some(fixture.repository), None);

    let (session, _) = h.start_session(stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = external_actions::read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("repo-remove.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // The working agent resolves its own stream via MCP while still finishing its turn.
    let resolved = external_actions::tool(&socket, &token, "resolve_stream", &json!({}));
    assert_ne!(resolved["result"]["isError"], true, "{resolved}");
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);

    // Removing the repository must refuse (whether keeping or removing archived streams)
    // while the archived stream still has a working session.
    for remove_archived_streams in [false, true] {
        let error = ApiError::from(
            remove_repository(&h, fixture.repository, remove_archived_streams).unwrap_err(),
        );
        assert_eq!(error.kind, ApiErrorKind::Invalid);
        assert!(
            error.message.contains("agent session is still running"),
            "unexpected error for remove_archived_streams={remove_archived_streams}: {}",
            error.message
        );
    }

    // Stopping the session unblocks removal and revokes its MCP control token.
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _interrupted = h.wait_for_state(session.id, SessionState::Interrupted);

    // Also start an idle Claude Code headless session on a second stream before archiving it,
    // then keep archived streams on removal to verify both headless cleanup and token revocation.
    let headless_stream = h.create("Headless work", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted {
        session: claude_session,
        ..
    } = h
        .dispatch(Action::StartSession {
            stream_id: headless_stream,
            provider: SessionProvider::ClaudeCode,
            prompt: "reply done".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
            execution_policy: ExecutionPolicy::Ordinary,
            approval_level: None,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let _idle = h.wait_for_state(claude_session.id, SessionState::Idle);
    archive(&h, headless_stream);

    let outcome = remove_repository(&h, fixture.repository, false).unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::RepositoryRemoved {
            archived_streams_removed: 0,
            ..
        }
    ));

    let after = external_actions::tool(
        &socket,
        &token,
        "rename_stream",
        &json!({ "title": "Should be revoked" }),
    );
    assert_eq!(after["result"]["isError"], true, "{after}");
    assert!(
        after
            .to_string()
            .contains("This session's MergeTray access has expired."),
        "expected revoked token error, got: {after}"
    );
}

#[test]
fn removing_a_repository_refuses_while_archived_routine_has_executing_run() {
    use mergetray_core::sessions::SessionState;
    use mergetray_core::workflows::{NodeBody, WorkflowRunStatus, WorkflowTriggerSource};

    let h = harness();
    let fixture = h.register_clone("widgets");
    let workflow = h.create_workflow(Some(fixture.repository));
    let workflow_id = workflow.definition.id;

    let mut definition = workflow.definition.clone();
    definition.nodes[0].body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: Vec::new(),
    };
    definition
        .nodes
        .push(workflows::task_node("task", "hang".to_owned()));
    definition.edges = vec![
        workflows::edge("trigger", "next", "task"),
        workflows::edge("task", "next", "end"),
    ];
    h.edit_current(definition);

    let ActionOutcome::WorkflowRunUpdated { run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id,
            request_id: "repo-remove-executing".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let run_id = run.id;

    wait_until("routine run is executing", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(workflow_id)
            .unwrap()
            .runs
            .iter()
            .any(|r| r.id == run_id && r.status == WorkflowRunStatus::Running)
    });

    // Archive both the routine and the stream it created so only the executing run remains.
    let _archived = h.dispatch(Action::ArchiveWorkflow { workflow_id }).unwrap();
    let running = h
        .core
        .workflow(workflow_id)
        .unwrap()
        .runs
        .into_iter()
        .find(|r| r.id == run_id)
        .unwrap();
    if let Some(stream_id) = running.stream_id {
        let session_id = h.detail(stream_id).sessions[0].session.id;
        let _resolved = h
            .core
            .dispatch(
                Actor::Agent { session_id },
                Action::SetAttention {
                    stream_id,
                    change: AttentionChange::Done,
                },
            )
            .unwrap();
    }

    let error = ApiError::from(remove_repository(&h, fixture.repository, false).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(
        error.message.contains("routine run is still in progress"),
        "unexpected error: {}",
        error.message
    );
    let log = h.log("remove_repository");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, ActionStatus::Failed);

    // Cancelling the executing run stops its session and unblocks removal.
    let _cancelled = h.dispatch(Action::CancelWorkflowRun { run_id }).unwrap();
    if let Some(stream_id) = running.stream_id {
        for session in &h.detail(stream_id).sessions {
            if session.session.state != SessionState::Interrupted
                && session.session.state != SessionState::Idle
            {
                let _interrupted = h.wait_for_state(session.session.id, SessionState::Interrupted);
            }
        }
    }
    let outcome = remove_repository(&h, fixture.repository, false).unwrap();
    assert!(matches!(
        outcome,
        ActionOutcome::RepositoryRemoved {
            archived_streams_removed: 0,
            ..
        }
    ));
}

#[test]
fn removing_a_repository_records_stream_activity_events_for_kept_and_reparented_streams() {
    use mergetray_core::events::EventPayload;

    let h = harness();
    let kept_repo = h.register_clone("widgets");
    let purged_repo = h.register_clone("gadgets");
    let other_repo = h.register_clone("sprockets");

    // A worktree with uncommitted changes stays active when archived, so repository
    // removal retires it and detaches the stream.
    let kept_stream = h.create("Dirty worktree", Some(kept_repo.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment {
            stream_id: kept_stream,
        })
        .unwrap();
    let env = h.detail(kept_stream).environment.unwrap().environment;
    std::fs::write(Path::new(&env.path).join("dirty.txt"), b"uncommitted").unwrap();
    archive(&h, kept_stream);
    assert_eq!(
        h.detail(kept_stream).environment.unwrap().environment.state,
        mergetray_core::domain::EnvironmentState::Active
    );

    let _removed = remove_repository(&h, kept_repo.repository, false).unwrap();
    let remove_action_id = h.log("remove_repository")[0].id;
    let detail = h.detail(kept_stream);
    assert!(
        detail.events.iter().any(|event| {
            event.action_id == Some(remove_action_id)
                && matches!(
                    event.payload,
                    EventPayload::EnvironmentRetired { environment_id } if environment_id == env.id
                )
        }),
        "expected EnvironmentRetired in kept stream activity: {:?}",
        detail.events
    );
    assert!(
        detail.events.iter().any(|event| {
            event.action_id == Some(remove_action_id)
                && matches!(
                    event.payload,
                    EventPayload::StreamMoved { from, to }
                        if from == Some(kept_repo.repository) && to.is_none()
                )
        }),
        "expected StreamMoved in kept stream activity: {:?}",
        detail.events
    );

    // Purging an archived parent records ParentChanged on its surviving child.
    let parent = h.create("Purged parent", Some(purged_repo.repository), None);
    let survivor = h.create("Surviving child", Some(other_repo.repository), Some(parent));
    archive(&h, survivor);
    archive(&h, parent);

    let _removed = remove_repository(&h, purged_repo.repository, true).unwrap();
    let purge_action_id = h.log("remove_repository")[0].id;
    let survivor_detail = h.detail(survivor);
    assert_eq!(survivor_detail.summary.stream.parent_id, None);
    assert!(
        survivor_detail.events.iter().any(|event| {
            event.action_id == Some(purge_action_id)
                && matches!(
                    event.payload,
                    EventPayload::ParentChanged { from, to }
                        if from == Some(parent) && to.is_none()
                )
        }),
        "expected ParentChanged in surviving child activity: {:?}",
        survivor_detail.events
    );
}

#[test]
fn retained_workflow_runs_remain_reviewable_after_repository_removal() {
    use mergetray_core::workflows::{NodeBody, WorkflowRunStatus, WorkflowTriggerSource};

    for remove_archived_streams in [false, true] {
        let h = harness();
        let fixture = h.register_clone("widgets");
        let workflow = h.create_workflow(Some(fixture.repository));
        let workflow_id = workflow.definition.id;

        let mut definition = workflow.definition.clone();
        definition.nodes[0].body = NodeBody::Trigger {
            source: WorkflowTriggerSource::Manual,
            bindings: Vec::new(),
        };
        definition
            .nodes
            .push(workflows::task_node("task", "reply finished".to_owned()));
        definition.edges = vec![
            workflows::edge("trigger", "next", "task"),
            workflows::edge("task", "next", "end"),
        ];
        h.edit_current(definition);

        let ActionOutcome::WorkflowRunUpdated { run } = h
            .dispatch(Action::RunWorkflowNow {
                workflow_id,
                request_id: format!("review-after-remove-{remove_archived_streams}"),
            })
            .unwrap()
        else {
            panic!("expected WorkflowRunUpdated");
        };
        let run_id = run.id;

        wait_until("routine run completed", || {
            let _pass = h.core.run_workflows();
            h.core
                .workflow(workflow_id)
                .unwrap()
                .runs
                .iter()
                .any(|r| r.id == run_id && r.status == WorkflowRunStatus::Succeeded)
        });

        let completed = h
            .core
            .workflow(workflow_id)
            .unwrap()
            .runs
            .into_iter()
            .find(|r| r.id == run_id)
            .unwrap();
        assert!(completed.reviewed_at.is_none());
        if let Some(stream_id) = completed.stream_id {
            archive(&h, stream_id);
        }
        let _archived = h.dispatch(Action::ArchiveWorkflow { workflow_id }).unwrap();

        let _removed = remove_repository(&h, fixture.repository, remove_archived_streams).unwrap();

        let ActionOutcome::WorkflowRunUpdated { run: reviewed } = h
            .dispatch(Action::ReviewWorkflowRun { run_id })
            .unwrap_or_else(|error| {
                panic!(
                    "expected ReviewWorkflowRun to succeed with remove_archived_streams={remove_archived_streams}, got: {error}"
                )
            })
        else {
            panic!("expected WorkflowRunUpdated");
        };
        assert!(reviewed.reviewed_at.is_some());
        assert!(!reviewed.needs_attention);
        if remove_archived_streams {
            assert_eq!(reviewed.stream_id, None);
        }
    }
}

#[test]
fn removing_a_repository_refuses_while_queued_routine_run_targets_it() {
    use mergetray_core::workflows::{NodeBody, WorkflowTriggerSource};

    let h = harness();
    let repo_a = h.register_clone("widgets");
    let repo_b = h.register_clone("gadgets");
    let workflow = h.create_workflow(Some(repo_a.repository));
    let workflow_id = workflow.definition.id;

    let mut definition = workflow.definition.clone();
    definition.nodes[0].body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: Vec::new(),
    };
    definition
        .nodes
        .push(workflows::task_node("task", "reply done".to_owned()));
    definition.edges = vec![
        workflows::edge("trigger", "next", "task"),
        workflows::edge("task", "next", "end"),
    ];
    h.edit_current(definition);

    // Queue a run targeting repo A without running the runner yet.
    let ActionOutcome::WorkflowRunUpdated { run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id,
            request_id: "queued-target-a".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let run_id = run.id;

    // Retarget the routine to repo B so the routine definition no longer references repo A.
    let current = h.core.workflow(workflow_id).unwrap().workflow;
    let mut retargeted = current.definition.clone();
    retargeted.repository_ids = vec![repo_b.repository];
    let _saved = h
        .dispatch(Action::EditWorkflow {
            expected_revision: current.revision,
            definition: retargeted,
        })
        .unwrap();

    // Removing repo A must still refuse because the queued run targets repo A.
    let error = ApiError::from(remove_repository(&h, repo_a.repository, false).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert!(
        error.message.contains("queued"),
        "expected queued run message, got: {}",
        error.message
    );

    // Cancelling the queued run unblocks removal.
    let _cancelled = h.dispatch(Action::CancelWorkflowRun { run_id }).unwrap();
    let _removed = remove_repository(&h, repo_a.repository, false).unwrap();
}

/// A worktree of the clone at `path` that no stream knows about, with uncommitted work.
fn dirty_stray_worktree(fixture: &CloneFixture, path: &Path, branch: &str) {
    git(
        &fixture.clone,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            path.to_str().unwrap(),
        ],
    );
    std::fs::write(path.join("draft.txt"), "unsaved").unwrap();
}

#[test]
fn removing_a_repository_deletes_its_worktrees_in_mergetrays_folder() {
    let h = harness();
    let fixture = h.register_clone("widgets");

    // An archived stream whose worktree was kept because of uncommitted changes.
    let stream = h.create("Kept worktree", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected EnvironmentReady");
    };
    let kept = PathBuf::from(&environment.path);
    std::fs::write(kept.join("draft.txt"), "unsaved").unwrap();
    archive(&h, stream);
    assert!(kept.exists(), "a dirty worktree survives archiving");

    // A worktree in MergeTray's folder that no stream uses.
    let orphan = h.worktrees.path().join("acme-widgets").join("orphan");
    dirty_stray_worktree(&fixture, &orphan, "orphan");

    // A worktree of the user's own, outside MergeTray's folder.
    let elsewhere = tempfile::tempdir().unwrap();
    let outside = elsewhere.path().join("mine");
    dirty_stray_worktree(&fixture, &outside, "mine");

    let ActionOutcome::RepositoryRemoved {
        worktrees_removed, ..
    } = remove_repository(&h, fixture.repository, false).unwrap()
    else {
        panic!("expected RepositoryRemoved");
    };
    assert_eq!(worktrees_removed, 2);
    assert!(!kept.exists(), "the archived stream's worktree is deleted");
    assert!(!orphan.exists(), "the orphaned worktree is deleted");
    assert!(
        outside.join("draft.txt").exists(),
        "worktrees outside MergeTray's folder are never touched"
    );
    let listed = git_output(&fixture.clone, &["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("orphan"), "{listed}");
    assert!(listed.contains("mine"), "{listed}");
    // Branches stay in the clone.
    let branches = git_output(&fixture.clone, &["branch", "--list", "orphan"]);
    assert!(branches.contains("orphan"), "{branches}");
    assert!(fixture.clone.exists());
}

#[test]
fn removing_a_repository_with_a_missing_clone_still_deletes_its_stream_worktrees() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Kept worktree", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected EnvironmentReady");
    };
    let kept = PathBuf::from(&environment.path);
    std::fs::write(kept.join("draft.txt"), "unsaved").unwrap();
    archive(&h, stream);
    std::fs::remove_dir_all(&fixture.clone).unwrap();

    let ActionOutcome::RepositoryRemoved {
        worktrees_removed, ..
    } = remove_repository(&h, fixture.repository, false).unwrap()
    else {
        panic!("expected RepositoryRemoved");
    };
    assert_eq!(worktrees_removed, 1);
    assert!(!kept.exists());
}

#[test]
fn removing_a_repository_puts_worktrees_back_when_the_removal_fails() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Kept worktree", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected EnvironmentReady");
    };
    let kept = PathBuf::from(&environment.path);
    std::fs::write(kept.join("draft.txt"), "unsaved").unwrap();
    archive(&h, stream);

    // Break context-image cleanup so the removal's transaction fails after
    // the worktrees have been set aside.
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("shot.png");
    std::fs::write(&shot, b"png").unwrap();
    let ActionOutcome::ContextImageAdded { path: stored, .. } = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: shot.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    let bad_entry = Path::new(&stored).parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&bad_entry).unwrap();
    std::fs::write(&bad_entry, b"not a directory").unwrap();

    let _error = remove_repository(&h, fixture.repository, true).unwrap_err();
    assert_eq!(h.core.list_repositories().unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(kept.join("draft.txt")).unwrap(),
        "unsaved",
        "the worktree and its uncommitted work are back where they were"
    );
    let status = git_output(&kept, &["status", "--porcelain"]);
    assert!(status.contains("draft.txt"), "{status}");
    let listed = git_output(&fixture.clone, &["worktree", "list", "--porcelain"]);
    assert!(
        listed.contains(kept.file_name().unwrap().to_str().unwrap()),
        "git still knows the worktree: {listed}"
    );

    std::fs::remove_file(&bad_entry).unwrap();
    let ActionOutcome::RepositoryRemoved {
        worktrees_removed, ..
    } = remove_repository(&h, fixture.repository, true).unwrap()
    else {
        panic!("expected RepositoryRemoved");
    };
    assert_eq!(worktrees_removed, 1);
    assert!(!kept.exists());
}

#[test]
fn removing_a_repository_refuses_while_archived_stream_has_running_terminal() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Terminal work", Some(fixture.repository), None);
    archive(&h, stream);

    // Archiving closes a stream's terminals; this one is opened after it.
    let ActionOutcome::TerminalOpened { terminal, .. } = h
        .dispatch(Action::OpenTerminal {
            stream_id: stream,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    else {
        panic!("expected TerminalOpened");
    };

    // Both keeping and purging archived streams must refuse while a terminal is still running.
    for remove_archived_streams in [false, true] {
        let error = ApiError::from(
            remove_repository(&h, fixture.repository, remove_archived_streams).unwrap_err(),
        );
        assert_eq!(error.kind, ApiErrorKind::Invalid);
        assert!(
            error.message.contains("terminal"),
            "expected terminal blocker message for remove_archived_streams={remove_archived_streams}, got: {}",
            error.message
        );
    }

    // Closing the terminal unblocks removal once the shell exits.
    let _closed = h
        .dispatch(Action::CloseTerminal {
            terminal_id: terminal.id,
        })
        .unwrap();
    wait_until("terminal ended", || {
        h.detail(stream)
            .terminals
            .iter()
            .all(|t| t.session.ended_at.is_some())
    });
    let _removed = remove_repository(&h, fixture.repository, true).unwrap();
}

#[test]
fn removing_a_repository_aborts_purge_when_context_images_cleanup_fails() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Image work", Some(fixture.repository), None);
    archive(&h, stream);

    // Add a context image to discover the stream's context-images path, then replace the
    // directory with an unexpected regular file so cleanup fails instead of silently succeeding.
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("shot.png");
    std::fs::write(&shot, b"png").unwrap();
    let ActionOutcome::ContextImageAdded { path: stored, .. } = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: shot.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    let bad_entry = Path::new(&stored).parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&bad_entry).unwrap();
    std::fs::write(&bad_entry, b"not a directory").unwrap();

    let error = ApiError::from(remove_repository(&h, fixture.repository, true).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    // Repository and archived stream remain intact so the user can retry after fixing disk state.
    assert_eq!(h.core.list_repositories().unwrap().len(), 1);
    assert_eq!(h.core.list_streams().unwrap().len(), 1);

    std::fs::remove_file(&bad_entry).unwrap();
    let _removed = remove_repository(&h, fixture.repository, true).unwrap();
    assert!(h.core.list_repositories().unwrap().is_empty());
}

#[test]
fn removing_a_repository_removes_and_guards_uploaded_stream_files() {
    use base64::Engine as _;

    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Attachment work", Some(fixture.repository), None);
    archive(&h, stream);

    let ActionOutcome::StreamFileUploaded { path: stored, .. } = h
        .dispatch(Action::UploadStreamFile {
            stream_id: stream,
            file_name: "notes.txt".to_owned(),
            data_base64: base64::engine::general_purpose::STANDARD.encode(b"hello"),
        })
        .unwrap()
    else {
        panic!("expected StreamFileUploaded");
    };
    let stream_dir = Path::new(&stored)
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    assert!(stream_dir.exists());

    // Replace the stream-files directory with a regular file so cleanup fails and aborts purge.
    std::fs::remove_dir_all(&stream_dir).unwrap();
    std::fs::write(&stream_dir, b"not a directory").unwrap();
    let error = ApiError::from(remove_repository(&h, fixture.repository, true).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Invalid);
    assert_eq!(h.core.list_repositories().unwrap().len(), 1);

    // Restoring a clean directory lets removal succeed and delete the uploaded file.
    std::fs::remove_file(&stream_dir).unwrap();
    let ActionOutcome::StreamFileUploaded {
        path: stored_two, ..
    } = h
        .dispatch(Action::UploadStreamFile {
            stream_id: stream,
            file_name: "notes.txt".to_owned(),
            data_base64: base64::engine::general_purpose::STANDARD.encode(b"hello"),
        })
        .unwrap()
    else {
        panic!("expected StreamFileUploaded");
    };
    assert!(Path::new(&stored_two).exists());
    let _removed = remove_repository(&h, fixture.repository, true).unwrap();
    assert!(!stream_dir.exists());
}

#[test]
fn purging_archived_streams_keeps_event_sequences_monotonic_for_workflows() {
    use mergetray_core::workflows::{NodeBody, WorkflowRunStatus, WorkflowTriggerSource};

    let h = harness();
    let repo_a = h.register_clone("widgets");
    let repo_b = h.register_clone("gadgets");

    // Set up an enabled webhook workflow targeting repo B.
    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    let source = h.first_source(trigger.id);
    let workflow = h.create_workflow(Some(repo_b.repository));
    let mut definition = workflow.definition.clone();
    definition.nodes[0].body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Webhook {
            trigger_id: Some(trigger.id),
        },
        bindings: vec!["alert_name".to_owned()],
    };
    definition.nodes.push(workflows::task_node(
        "task",
        "reply {{ alert_name }}".to_owned(),
    ));
    definition.edges = vec![
        workflows::edge("trigger", "next", "task"),
        workflows::edge("task", "next", "end"),
    ];
    let workflow_id = definition.id;
    h.edit_current(definition);
    let _enabled = h.dispatch(Action::EnableWorkflow { workflow_id }).unwrap();

    // Create and archive a stream in repo A so its events are the newest in the log,
    // then advance workflow event cursors past those events.
    let doomed = h.create("Doomed work", Some(repo_a.repository), None);
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: doomed,
            title: Some("Doomed renamed".to_owned()),
            intent: None,
        })
        .unwrap();
    archive(&h, doomed);
    let _pass = h.core.run_workflows();

    // Remove repo A and purge its archived streams (deleting the newest events).
    let _removed = remove_repository(&h, repo_a.repository, true).unwrap();

    // Deliver a matching webhook for repo B's workflow. It must receive a sequence
    // strictly greater than the workflow's cursor so the workflow admits a run.
    let headers = std::collections::BTreeMap::from([(
        "Authorization".to_owned(),
        format!("Bearer {}", triggers::SECRET),
    )]);
    let body = r#"{"status":"firing","groupKey":"after-purge-1","alerts":[{"labels":{"alertname":"post-purge"}}]}"#;
    let _delivered = h.deliver(&source, headers, body);

    wait_until("webhook workflow admits run after purge", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(workflow_id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
}

#[test]
fn purging_archived_parent_recomputes_surviving_child_parent_relation() {
    use mergetray_core::domain::ParentRelation;
    use mergetray_core::events::EventPayload;

    let h = harness();
    let repo_a = h.register_clone("widgets");
    let repo_b = h.register_clone("gadgets");

    // Grandparent and survivor live in repo B with stacked PRs, separated by an
    // intermediate parent in repo A. While parented under the repo-A stream,
    // survivor's relation is Work; purging repo A reparents survivor directly
    // under grandparent, which must update its relation to Stack.
    let grandparent = h.create("Base PR", Some(repo_b.repository), None);
    let base_number = h
        .github
        .add_pull_request("feat/base", "main", "Base PR", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: grandparent,
            number: Some(base_number),
        })
        .unwrap();

    let parent = h.create("Intermediate", Some(repo_a.repository), Some(grandparent));
    let survivor = h.create("Stacked PR", Some(repo_b.repository), Some(parent));
    let stacked_number =
        h.github
            .add_pull_request("feat/stacked", "feat/base", "Stacked PR", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: survivor,
            number: Some(stacked_number),
        })
        .unwrap();
    assert_eq!(
        h.detail(survivor).summary.stream.parent_relation,
        ParentRelation::Work
    );

    archive(&h, survivor);
    archive(&h, parent);
    let _removed = remove_repository(&h, repo_a.repository, true).unwrap();
    let purge_action_id = h.log("remove_repository")[0].id;

    let detail = h.detail(survivor);
    assert_eq!(detail.summary.stream.parent_id, Some(grandparent));
    assert_eq!(
        detail.summary.stream.parent_relation,
        ParentRelation::Stack,
        "reparenting onto stacked grandparent must update parent_relation to Stack"
    );
    assert!(
        detail.events.iter().any(|event| {
            event.action_id == Some(purge_action_id)
                && matches!(
                    event.payload,
                    EventPayload::ParentRelationChanged {
                        from: ParentRelation::Work,
                        to: ParentRelation::Stack,
                    }
                )
        }),
        "expected ParentRelationChanged in surviving child activity: {:?}",
        detail.events
    );
}

#[test]
fn a_stream_cant_move_while_its_worktree_is_being_prepared() {
    use mergetray_core::test_support::write_executable;
    let h = harness();
    let first = h.register_clone("prepare-first");
    let second = h.register_clone("prepare-second");
    let stream = h.create("Preparing", Some(first.repository), None);

    // Hold the fetch that starts preparation until the gate opens. MergeTray
    // turns off hooks, but a fetch from a local origin runs `uploadpack`.
    let dir = tempfile::tempdir().unwrap();
    let started = dir.path().join("started");
    let gate = dir.path().join("gate");
    let wrapper = dir.path().join("upload-pack");
    write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\ntouch '{}'\ni=0\nwhile [ ! -f '{}' ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done\nexec git-upload-pack \"$@\"\n",
            started.display(),
            gate.display()
        ),
    )
    .unwrap();
    git(
        &first.clone,
        &[
            "config",
            "remote.origin.uploadpack",
            wrapper.to_str().unwrap(),
        ],
    );

    let core = h.core.clone();
    let preparing = std::thread::spawn(move || {
        core.dispatch(
            Actor::Human,
            Action::EnsureEnvironment { stream_id: stream },
        )
    });
    for _ in 0..400 {
        if started.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(started.exists(), "the worktree never started");

    let refused = h
        .dispatch(Action::MoveStream {
            stream_id: stream,
            repository_id: Some(second.repository),
        })
        .unwrap_err();
    let error = ApiError::from(refused);
    assert_eq!(error.kind, ApiErrorKind::Conflict);
    assert!(
        error.message.contains("being prepared"),
        "unexpected error: {}",
        error.message
    );

    std::fs::write(&gate, "").unwrap();
    let _prepared = preparing.join().unwrap().unwrap();
    let detail = h.detail(stream);
    assert_eq!(detail.summary.stream.repository_id, Some(first.repository));
    assert_eq!(
        detail.environment.unwrap().environment.repository_id,
        Some(first.repository)
    );
    let log = h.log("move_stream");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, ActionStatus::Failed);
}
