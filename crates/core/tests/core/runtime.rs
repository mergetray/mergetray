//! The engine lifecycle runs without a desktop or a transport event loop.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;

use mergetray_core::ChangeNotifier;
use mergetray_core::runtime::{Runtime, Timing};

use super::*;

/// Workers that look again every few milliseconds, so a test waits on the
/// work rather than on the runtime's real-time ticks.
fn quick() -> Timing {
    Timing {
        poll_tick: Duration::from_millis(50),
        ..Timing::default()
    }
}

/// Gives up on a held data directory at once. A refusal doesn't depend on the
/// wait; a claim that should succeed keeps it, to outlast other tests' child
/// processes between fork and exec.
fn refusing() -> Timing {
    Timing {
        ownership_wait: Duration::ZERO,
        ..quick()
    }
}

#[test]
fn runtime_refuses_another_database_in_the_same_data_directory() {
    let dir = tempfile::tempdir().unwrap();
    let make_deps = || {
        deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(1))),
            dir.path(),
        )
    };
    let first =
        Runtime::start_in_data_dir_timed(&dir.path().join("first.sqlite"), make_deps(), 0, quick())
            .unwrap();
    let error = Runtime::start_in_data_dir_timed(
        &dir.path().join("second.sqlite"),
        make_deps(),
        0,
        refusing(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("already using"), "{error}");
    let core = Arc::clone(first.core());
    drop(first);
    // An outstanding transport request must retain ownership through cleanup.
    let error = Runtime::start_in_data_dir_timed(
        &dir.path().join("second.sqlite"),
        make_deps(),
        0,
        refusing(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("already using"), "{error}");
    drop(core);
    let second = Runtime::start_in_data_dir_timed(
        &dir.path().join("second.sqlite"),
        make_deps(),
        0,
        quick(),
    )
    .unwrap();
    assert!(!second.core().is_stopping());
    drop(second);
    // Default desktop debug/release databases share their parent directory,
    // but have separate worktree roots and keep their per-database ownership.
    let _first = Runtime::start(&dir.path().join("first.sqlite"), make_deps(), 0).unwrap();
    let _second = Runtime::start(&dir.path().join("second.sqlite"), make_deps(), 0).unwrap();
}

fn path_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::symlink_metadata(path)
        .unwrap_or_else(|err| panic!("missing {}: {err}", path.display()))
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn data_folders_and_sqlite_files_use_owner_only_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let outer = tempfile::tempdir().unwrap();
    let data_dir = outer.path().join("app-data");
    let database = data_dir.join("mergetray.sqlite");
    let worktrees_root = outer.path().join("mt/worktrees");
    let chats_root = outer.path().join("mt/chats");
    let context_images_root = outer.path().join("mt/context-images");
    let make_deps = || {
        let mut d = deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(1))),
            &worktrees_root,
        );
        d.chats_root = chats_root.clone();
        d
    };

    let core = Core::open(&database, make_deps()).unwrap();
    let lock_file = database.with_extension("lock");
    assert_eq!(path_mode(&data_dir), 0o700);
    assert_eq!(path_mode(&database), 0o600);
    assert_eq!(path_mode(&lock_file), 0o600);

    // Write to the database so WAL and SHM sidecars are active.
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Standalone".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let wal = PathBuf::from(format!("{}-wal", database.display()));
    let shm = PathBuf::from(format!("{}-shm", database.display()));
    assert!(wal.exists(), "expected WAL file");
    assert_eq!(path_mode(&wal), 0o600);
    if shm.exists() {
        assert_eq!(path_mode(&shm), 0o600);
    }

    // Standalone chat folder and context image folder/file use private modes.
    let _ready = core
        .dispatch(
            Actor::Human,
            Action::EnsureEnvironment {
                stream_id: stream.id,
            },
        )
        .unwrap();
    assert_eq!(path_mode(&chats_root), 0o700);
    assert_eq!(path_mode(&chats_root.join(stream.id.to_string())), 0o700);

    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("shot.png");
    std::fs::write(&shot, b"png").unwrap();
    let ActionOutcome::ContextImageAdded { path: stored, .. } = core
        .dispatch(
            Actor::Human,
            Action::AddContextImage {
                stream_id: stream.id,
                path: shot.to_str().unwrap().to_owned(),
            },
        )
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    assert_eq!(path_mode(&context_images_root), 0o700);
    assert_eq!(
        path_mode(&context_images_root.join(stream.id.to_string())),
        0o700
    );
    assert_eq!(path_mode(Path::new(&stored)), 0o600);
    drop(core);

    // Pre-existing loose permissions on an existing install are tightened on open.
    std::fs::create_dir_all(&worktrees_root).unwrap();
    let dirs = [
        &data_dir,
        &worktrees_root,
        &chats_root,
        &context_images_root,
    ];
    let files = [&database, &lock_file, &wal, &shm];
    for dir in dirs {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    for file in files.iter().filter(|f| f.exists()) {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let _reopened = Core::open(&database, make_deps()).unwrap();
    for dir in dirs {
        assert_eq!(path_mode(dir), 0o700, "dir {}", dir.display());
    }
    for file in files.iter().filter(|f| f.exists()) {
        assert_eq!(path_mode(file), 0o600, "file {}", file.display());
    }
}

#[test]
fn stream_files_folder_uses_owner_only_permissions_and_tightens_on_open() {
    use std::os::unix::fs::PermissionsExt as _;

    let outer = tempfile::tempdir().unwrap();
    let database = outer.path().join("app-data/mergetray.sqlite");
    let worktrees_root = outer.path().join("mt/worktrees");
    let chats_root = outer.path().join("mt/chats");
    let stream_files_root = outer.path().join("mt/stream-files");
    let make_deps = || {
        let mut d = deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(1))),
            &worktrees_root,
        );
        d.chats_root = chats_root.clone();
        d
    };

    let core = Core::open(&database, make_deps()).unwrap();
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Uploads".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let ActionOutcome::StreamFileUploaded { path, .. } = core
        .dispatch(
            Actor::Human,
            Action::UploadStreamFile {
                stream_id: stream.id,
                file_name: "notes.txt".to_owned(),
                data_base64: "aGVsbG8=".to_owned(),
            },
        )
        .unwrap()
    else {
        panic!("expected StreamFileUploaded");
    };
    assert_eq!(path_mode(&stream_files_root), 0o700);
    assert_eq!(
        path_mode(&stream_files_root.join(stream.id.to_string())),
        0o700
    );
    assert_eq!(path_mode(Path::new(&path)), 0o600);
    drop(core);

    std::fs::set_permissions(&stream_files_root, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _reopened = Core::open(&database, make_deps()).unwrap();
    assert_eq!(path_mode(&stream_files_root), 0o700);
}

#[test]
fn runtime_names_streams_notifies_and_stops_its_workers_and_servers() {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("engine.sqlite");
    let (notify, changes) = mpsc::channel();
    let mut deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(1))),
        dir.path(),
    );
    deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        notify.send(()).unwrap();
    })));
    let mut runtime = Runtime::start(&database, deps, 0).unwrap();
    assert!(runtime.webhook_error().is_none());
    let core = Arc::clone(runtime.core());
    let _trigger = core
        .dispatch(
            Actor::Human,
            Action::CreateTrigger {
                definition: triggers::grafana(),
                source: triggers::grafana_http(),
            },
        )
        .unwrap();
    let url = webhook_url(&core).unwrap();
    let address = url::Url::parse(&url)
        .unwrap()
        .socket_addrs(|| None)
        .unwrap()[0];
    let socket = database.with_extension("control.sock");
    let mut control = UnixStream::connect(&socket).unwrap();
    control.write_all(b"{}").unwrap();
    control.shutdown(std::net::Shutdown::Write).unwrap();
    let mut reply = String::new();
    let _read = control.read_to_string(&mut reply).unwrap();
    assert!(reply.contains("Missing token"), "{reply}");
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: String::new(),
                intent: "reply Shared engine lifecycle".to_owned(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected stream");
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        changes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if core.stream_detail(stream.id).unwrap().summary.stream.title == "Shared engine lifecycle"
        {
            break;
        }
    }
    runtime.shutdown();
    runtime.shutdown();
    assert!(core.is_stopping());
    assert_eq!(webhook_url(&core), None);
    assert!(!socket.exists());
    assert!(UnixStream::connect(&socket).is_err());
    assert!(
        !serves_source(address, &url),
        "the webhook server still listens"
    );
    assert!(
        core.dispatch(Actor::Human, Action::CheckForUpdates)
            .is_err()
    );
    drop(runtime);
    assert_eq!(Arc::strong_count(&core), 1, "no worker retains the core");
    drop(core);
    // Shutdown also releases the database owner, so another engine can start.
    let reopened = Runtime::start(
        &database,
        super::deps(
            Arc::new(FakeGitHub::default()),
            Arc::new(ManualClock::new(Timestamp::from_millis(2))),
            dir.path(),
        ),
        0,
    )
    .unwrap();
    let weak = Arc::downgrade(reopened.core());
    drop(reopened);
    assert!(
        weak.upgrade().is_none(),
        "dropping the runtime shuts it down"
    );
}

/// Whether something at `address` still serves the source behind `url`. A
/// closed port doesn't. Neither does a listener the OS gave the freed port to
/// for another test: it resets the connection or doesn't know this source.
/// A connection held open without an answer counts as served.
fn serves_source(address: std::net::SocketAddr, url: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect(address) else {
        return false;
    };
    // Fails (EINVAL on macOS) once the peer has reset it; the read says so too.
    let _timeout = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let path = url::Url::parse(url).unwrap().path().to_owned();
    let _sent = stream.write_all(
        format!("POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n").as_bytes(),
    );
    let mut reply = String::new();
    match stream.read_to_string(&mut reply) {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => true,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => true,
        _ => !reply.is_empty() && !reply.contains("No source has that ID"),
    }
}

fn webhook_url(core: &Core) -> Option<String> {
    core.list_triggers()
        .unwrap()
        .first()
        .unwrap()
        .sources
        .first()
        .unwrap()
        .url
        .clone()
}

#[test]
fn runtime_periodic_workers_observe_pull_requests_sources_and_updates_and_notify() {
    use mergetray_core::triggers::sources::GithubWatch;
    use mergetray_core::updates::UpdatePhase;
    use serde_json::json;

    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGitHub::default());
    let updater = Arc::new(updates::FakeUpdater::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let (notify, changes) = mpsc::channel();
    let mut deps = deps(github.clone(), clock, dir.path());
    deps.updater = Some(updater);
    deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = notify.send(());
    })));
    let runtime =
        Runtime::start_timed(&dir.path().join("engine.sqlite"), deps, 0, quick()).unwrap();
    // Seed each observer separately so another worker's notification cannot
    // satisfy the check. No pass is called directly.
    wait_for_notification(&changes, || {
        runtime.core().update_status().unwrap().phase == UpdatePhase::Available
    });
    // Seed the fake pull request before registering the repository: with a
    // frozen clock, a listing before it exists would mark the repo already listed.
    let number = github.add_pull_request("new-work", "trunk", "Discovered by the runtime", false);
    let (repository, _clone) = register_runtime_repository(runtime.core(), "periodic");
    wait_for_notification(&changes, || {
        runtime
            .core()
            .list_pull_requests()
            .unwrap()
            .iter()
            .any(|pull| pull.snapshot.number == number)
    });
    let _previous = github.api.lock().unwrap().insert(
        "repos/acme/periodic/releases?per_page=30".to_owned(),
        Ok(json!([{"id": 7, "draft": false, "published_at": "2027-01-15T08:00:00Z", "tag_name": "v1"}])),
    );
    let ActionOutcome::TriggerSaved { trigger } = runtime
        .core()
        .dispatch(
            Actor::Human,
            Action::CreateTrigger {
                definition: triggers::named("Runtime releases"),
                source: triggers::github(repository, GithubWatch::ReleasePublished, true),
            },
        )
        .unwrap()
    else {
        panic!("expected trigger");
    };
    wait_for_notification(&changes, || {
        !runtime
            .core()
            .trigger_deliveries(trigger.id, 10)
            .unwrap()
            .is_empty()
    });
}

#[test]
fn runtime_shutdown_kills_an_entered_gh_process() {
    use mergetray_core::test_support::write_executable;
    use mergetray_core::tools::github::GhCli;

    let dir = tempfile::tempdir().unwrap();
    let entered = dir.path().join("entered");
    let script = dir.path().join("gh");
    write_executable(
        &script,
        format!(
            "#!/bin/sh\ncase \"$*\" in\n  *pullRequests\\(states:OPEN*)\n    touch '{}'\n    exec sleep 30\n    ;;\n  *defaultBranchRef*)\n    printf '%s' '{{\"data\":{{\"repository\":{{\"defaultBranchRef\":{{\"name\":\"trunk\"}}}}}}}}'\n    ;;\n  *viewer*)\n    printf '%s' '{{\"data\":{{\"viewer\":{{\"login\":\"mona\"}}}}}}'\n    ;;\n  *rate_limit*)\n    printf '5000 5000\\n'\n    ;;\n  *)\n    printf '%s' '{{\"data\":{{}}}}'\n    ;;\nesac\n",
            entered.display()
        ),
    )
    .unwrap();
    let mut deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(1))),
        dir.path(),
    );
    deps.github = Arc::new(GhCli::new(Some(script), deps.tools.path_env.clone()));
    let runtime =
        Runtime::start_timed(&dir.path().join("engine.sqlite"), deps, 0, quick()).unwrap();
    let (_repository, _clone) = register_runtime_repository(runtime.core(), "cancel-gh");
    wait_until("gh list entered", || entered.exists());
    let result = shutdown_with_deadline(runtime, || {});
    assert!(
        result.is_ok(),
        "shutdown waited for gh's timeout: {result:?}"
    );
}

fn register_runtime_repository(core: &Core, name: &str) -> (RepositoryId, TempDir) {
    let repo = make_repo(Some(&format!("https://github.com/acme/{name}.git")), true);
    match core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: path_of(&repo),
            },
        )
        .unwrap()
    {
        ActionOutcome::RepositoryRegistered { repository } => (repository.id, repo),
        other => panic!("expected repository, got {other:?}"),
    }
}

fn shutdown_with_deadline(
    mut runtime: Runtime,
    release_on_failure: impl FnOnce(),
) -> Result<(), mpsc::RecvTimeoutError> {
    let (done, completion) = mpsc::channel();
    let shutdown = std::thread::spawn(move || {
        runtime.shutdown();
        let _sent = done.send(());
    });
    let result = completion.recv_timeout(Duration::from_secs(2));
    release_on_failure();
    shutdown.join().unwrap();
    result
}

fn wait_for_notification(changes: &mpsc::Receiver<()>, mut observed: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        changes
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if observed() {
            return;
        }
    }
}

fn wait_for_completed_turns(
    core: &Core,
    session_id: mergetray_core::ids::SessionId,
    count: usize,
) -> mergetray_core::queries::SessionDetail {
    use mergetray_core::sessions::TurnStatus;
    wait_until(&format!("{count} completed turn(s)"), || {
        let detail = core.session_detail(session_id).unwrap();
        !detail.summary.session.state.is_active()
            && detail.turns.len() == count
            && detail
                .turns
                .iter()
                .all(|turn| turn.status == TurnStatus::Completed)
    });
    core.session_detail(session_id).unwrap()
}

fn send_follow_up(core: &Core, session_id: mergetray_core::ids::SessionId, text: &str) {
    let _sent = core
        .dispatch(
            Actor::Human,
            Action::SendFollowUp {
                approval_level: None,
                session_id,
                text: text.to_owned(),
                spoken: false,
                files: Vec::new(),
                model: None,
                effort: None,
            },
        )
        .unwrap();
}

#[test]
fn runtime_reaps_idle_headless_agent_processes_in_the_background() {
    use mergetray_core::sessions::{
        ExecutionPolicy, HEADLESS_IDLE_TIMEOUT_MILLIS, SessionItem, SessionProvider, SessionState,
    };

    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_000)));
    let runtime = Runtime::start_timed(
        &dir.path().join("reaper.sqlite"),
        deps(
            Arc::new(FakeGitHub::default()),
            Arc::clone(&clock),
            dir.path(),
        ),
        0,
        quick(),
    )
    .unwrap();
    let core = Arc::clone(runtime.core());
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Background reap".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };
    let ActionOutcome::SessionStarted { session, .. } = core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                execution_policy: ExecutionPolicy::Ordinary,
                provider: SessionProvider::Antigravity,
                stream_id: stream.id,
                prompt: "pid".to_owned(),
                spoken: false,
                files: Vec::new(),
                model: Some("fake-gemini".to_owned()),
                effort: Some("low".to_owned()),
            },
        )
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let first = wait_for_completed_turns(&core, session.id, 1);
    let first_pid: i32 = first
        .items
        .iter()
        .find_map(|entry| match &entry.item {
            SessionItem::AgentMessage { text, .. } => text.parse().ok(),
            _ => None,
        })
        .unwrap();
    let pid = rustix::process::Pid::from_raw(first_pid).unwrap();
    assert!(
        rustix::process::test_kill_process(pid).is_ok(),
        "child process {first_pid} should be alive right after turn 1"
    );

    // Advancing past the idle timeout lets the Runtime worker reap the OS process.
    clock.advance_millis(HEADLESS_IDLE_TIMEOUT_MILLIS);
    wait_until("idle Antigravity OS process to exit", || {
        rustix::process::test_kill_process(pid).is_err()
    });

    // Follow-up transparently resumes the conversation in a new process.
    send_follow_up(&core, session.id, "whoami");
    let detail = wait_for_completed_turns(&core, session.id, 2);
    assert_eq!(detail.summary.session.state, SessionState::Idle);
    assert!(detail.summary.session.ended_at.is_none());
    let resumed_reply = detail
        .items
        .iter()
        .filter_map(|entry| match &entry.item {
            SessionItem::AgentMessage { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert!(
        resumed_reply.starts_with("resumed=true "),
        "{resumed_reply}"
    );
}
