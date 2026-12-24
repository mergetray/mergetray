use super::*;
use mergetray_core::device::{DeviceIdentity, MAX_DEVICE_NAME_CHARS};
use mergetray_core::ids::DeviceId;

#[test]
fn device_identity_persists_across_reopens_and_defaults_to_computer_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));

    let first_identity = {
        let mut d = deps(github.clone(), clock.clone(), dir.path());
        d.default_device_name = Some("Studio".to_owned());
        let core = Core::open(&path, d).unwrap();
        let identity = core.device_identity().unwrap();
        assert_eq!(identity.id, core.device_id());
        assert_eq!(identity.name, "Studio");
        core.shutdown();
        identity
    };

    // Reopening keeps both the generated id and saved name, even if the computer name changed.
    let second_identity = {
        let mut d = deps(github.clone(), clock.clone(), dir.path());
        d.default_device_name = Some("Different Machine".to_owned());
        let core = Core::open(&path, d).unwrap();
        let identity = core.device_identity().unwrap();
        assert_eq!(identity, first_identity);
        assert_eq!(core.device_id(), first_identity.id);
        core.shutdown();
        identity
    };
    assert_eq!(second_identity, first_identity);

    // Distinct in-memory cores get distinct device identities (not shared via template).
    let a = harness();
    let b = harness();
    assert_ne!(a.core.device_id(), b.core.device_id());
}

#[test]
fn rename_device_updates_identity_persists_validates_and_checks_policy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));

    let mut d = deps(github.clone(), clock.clone(), dir.path());
    d.default_device_name = Some("Initial Mac".to_owned());
    let core = Core::open(&path, d).unwrap();
    let initial = core.device_identity().unwrap();

    // Valid rename trims whitespace and preserves device id.
    let outcome = core
        .dispatch(
            Actor::Human,
            Action::RenameDevice {
                name: "  MacBook Pro  ".to_owned(),
            },
        )
        .unwrap();
    let expected = DeviceIdentity {
        id: initial.id,
        name: "MacBook Pro".to_owned(),
    };
    assert_eq!(
        outcome,
        ActionOutcome::DeviceRenamed {
            device: expected.clone(),
        }
    );
    assert_eq!(core.device_identity().unwrap(), expected);

    // Invalid names fail and are logged as failed actions.
    for bad_name in [
        String::new(),
        "   ".to_owned(),
        "Line 1\nLine 2".to_owned(),
        "a".repeat(MAX_DEVICE_NAME_CHARS + 1),
    ] {
        let error = core
            .dispatch(Actor::Human, Action::RenameDevice { name: bad_name })
            .unwrap_err();
        assert_eq!(ApiError::from(error).kind, ApiErrorKind::Invalid);
    }

    // Non-human actors cannot rename the device.
    for actor in [Actor::Automation, Actor::Sync, Actor::Hook] {
        let error = core
            .dispatch(
                actor,
                Action::RenameDevice {
                    name: "Hijacked".to_owned(),
                },
            )
            .unwrap_err();
        assert_eq!(ApiError::from(error).kind, ApiErrorKind::Invalid);
    }

    assert_eq!(core.device_identity().unwrap(), expected);

    let log = core.action_log(20).unwrap();
    let rename_entries: Vec<_> = log
        .iter()
        .filter(|entry| entry.kind == "rename_device")
        .collect();
    assert_eq!(rename_entries.len(), 8);
    assert_eq!(
        rename_entries
            .iter()
            .filter(|entry| entry.status == ActionStatus::Succeeded)
            .count(),
        1
    );
    assert_eq!(
        rename_entries
            .iter()
            .filter(|entry| entry.status == ActionStatus::Failed)
            .count(),
        7
    );
    assert!(
        rename_entries
            .iter()
            .all(|entry| entry.actor_device_id.is_none())
    );

    core.shutdown();
    drop(core);

    // Renamed name survives reopening the database.
    let reopened = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    assert_eq!(reopened.device_identity().unwrap(), expected);
    reopened.shutdown();
}

fn create_stream_on(core: &Core, title: &str, parent_id: Option<StreamId>) -> Stream {
    match core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: title.to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[test]
fn new_streams_stamp_device_id_across_stream_creation_paths() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));

    let mut d = deps(github.clone(), clock, dir.path());
    d.default_device_name = Some("Studio".to_owned());
    let core = Core::open(&path, d).unwrap();
    let local_id = core.device_id();

    let parent = create_stream_on(&core, "Parent stream", None);
    let child = create_stream_on(&core, "Child stream", Some(parent.id));
    assert_eq!(parent.device_id, Some(local_id));
    assert_eq!(child.device_id, Some(local_id));

    let oracle = match core
        .dispatch(Actor::Human, Action::EnsureOracleStream)
        .unwrap()
    {
        ActionOutcome::OracleStreamReady { stream, created } => {
            assert!(created);
            stream
        }
        other => panic!("unexpected outcome {other:?}"),
    };
    assert_eq!(oracle.device_id, Some(local_id));

    let repo_dir = make_repo(Some("git@github.com:acme/widgets.git"), true);
    let repository_id = match core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: path_of(&repo_dir),
            },
        )
        .unwrap()
    {
        ActionOutcome::RepositoryRegistered { repository } => repository.id,
        other => panic!("unexpected outcome {other:?}"),
    };
    let pr_number = github.add_pull_request("pr-branch", "main", "Tracked PR", false);
    let pr_stream = match core
        .dispatch(
            Actor::Sync,
            Action::TrackPullRequest {
                repository_id,
                number: pr_number,
            },
        )
        .unwrap()
    {
        ActionOutcome::PullRequestRecorded { stream, .. } => stream,
        other => panic!("unexpected outcome {other:?}"),
    };
    assert_eq!(pr_stream.device_id, Some(local_id));

    core.shutdown();
}

#[test]
fn older_null_device_id_rows_resolve_to_local_device_in_summaries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));

    let mut d = deps(github.clone(), clock.clone(), dir.path());
    d.default_device_name = Some("Studio".to_owned());
    let core = Core::open(&path, d).unwrap();
    let local_id = core.device_id();

    let parent = create_stream_on(&core, "Parent stream", None);
    let child = create_stream_on(&core, "Child stream", Some(parent.id));

    // Simulate an older pre-migration row whose streams.device_id is NULL.
    core.shutdown();
    drop(core);
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let updated = conn
            .execute(
                "UPDATE streams SET device_id = NULL WHERE id = ?1",
                [parent.id],
            )
            .unwrap();
        assert_eq!(updated, 1);
    }

    let core = Core::open(&path, deps(github, clock, dir.path())).unwrap();

    // Editing the legacy stream keeps its stored device_id as NULL.
    let edited = match core
        .dispatch(
            Actor::Human,
            Action::EditStream {
                stream_id: parent.id,
                title: Some("Parent stream renamed".to_owned()),
                intent: None,
            },
        )
        .unwrap()
    {
        ActionOutcome::StreamEdited { stream } => stream,
        other => panic!("unexpected outcome {other:?}"),
    };
    assert_eq!(edited.device_id, None);

    // StreamSummary fills device_id and device_name for both legacy (NULL) and stamped rows.
    let summaries = core.list_streams().unwrap();
    let parent_summary = summaries
        .iter()
        .find(|summary| summary.stream.id == parent.id)
        .unwrap();
    assert_eq!(parent_summary.stream.device_id, None);
    assert_eq!(parent_summary.device_id, local_id);
    assert_eq!(parent_summary.device_name, "Studio");

    let child_summary = summaries
        .iter()
        .find(|summary| summary.stream.id == child.id)
        .unwrap();
    assert_eq!(child_summary.stream.device_id, Some(local_id));
    assert_eq!(child_summary.device_id, local_id);
    assert_eq!(child_summary.device_name, "Studio");

    // Renaming the device updates StreamSummary.device_name everywhere (list, detail, ancestors, descendants).
    let _renamed = core
        .dispatch(
            Actor::Human,
            Action::RenameDevice {
                name: "Office Studio".to_owned(),
            },
        )
        .unwrap();

    let parent_detail = core.stream_detail(parent.id).unwrap();
    assert_eq!(parent_detail.summary.device_id, local_id);
    assert_eq!(parent_detail.summary.device_name, "Office Studio");
    assert_eq!(parent_detail.descendants.len(), 1);
    assert_eq!(parent_detail.descendants[0].summary.device_id, local_id);
    assert_eq!(
        parent_detail.descendants[0].summary.device_name,
        "Office Studio"
    );

    let child_detail = core.stream_detail(child.id).unwrap();
    assert_eq!(child_detail.summary.device_id, local_id);
    assert_eq!(child_detail.summary.device_name, "Office Studio");
    assert_eq!(child_detail.ancestors.len(), 1);
    assert_eq!(child_detail.ancestors[0].device_id, local_id);
    assert_eq!(child_detail.ancestors[0].device_name, "Office Studio");

    core.shutdown();
}

#[test]
fn action_log_records_optional_actor_device_id() {
    let h = harness();
    let host_device_id = h.core.device_id();
    let remote_device_id = DeviceId::generate();
    assert_ne!(host_device_id, remote_device_id);

    // Local dispatch leaves actor_device_id as None.
    let local_stream = match h
        .dispatch(Action::CreateStream {
            title: "Local stream".to_owned(),
            intent: String::new(),
            repository_id: None,
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => panic!("unexpected outcome {other:?}"),
    };

    // Remote-originated dispatch records actor_device_id on the action log,
    // while still stamping the host's own device_id on the created stream.
    let remote_created = match h
        .core
        .dispatch_with_device(
            Actor::Human,
            Some(remote_device_id),
            Action::CreateStream {
                title: "Remote-triggered stream".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => panic!("unexpected outcome {other:?}"),
    };
    assert_eq!(remote_created.device_id, Some(host_device_id));

    // Failed actions dispatched from a remote device also keep actor_device_id.
    let _failed = h
        .core
        .dispatch_with_device(
            Actor::Human,
            Some(remote_device_id),
            Action::EditStream {
                stream_id: remote_created.id,
                title: Some("   ".to_owned()),
                intent: None,
            },
        )
        .unwrap_err();

    let all_actions = h.core.action_log(20).unwrap();
    let local_action = all_actions
        .iter()
        .find(|entry| entry.stream_id == Some(local_stream.id))
        .unwrap();
    assert_eq!(local_action.actor, ActorKind::Human);
    assert_eq!(local_action.actor_device_id, None);

    let remote_detail = h.core.stream_detail(remote_created.id).unwrap();
    assert_eq!(remote_detail.actions.len(), 2);
    assert_eq!(remote_detail.actions[0].kind, "edit_stream");
    assert_eq!(remote_detail.actions[0].status, ActionStatus::Failed);
    assert_eq!(
        remote_detail.actions[0].actor_device_id,
        Some(remote_device_id)
    );
    assert_eq!(remote_detail.actions[1].kind, "create_stream");
    assert_eq!(remote_detail.actions[1].status, ActionStatus::Succeeded);
    assert_eq!(
        remote_detail.actions[1].actor_device_id,
        Some(remote_device_id)
    );
}
