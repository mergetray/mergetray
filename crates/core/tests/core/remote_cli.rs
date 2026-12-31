use std::net::{Ipv4Addr, TcpListener};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::ids::DeviceId;
use mergetray_core::remote::cli::{AdminServer, admin_socket_path, run_command_with_tools};
use mergetray_core::remote::client::{
    ClientOptions, RemoteClient, RemoteClientIdentity, RemoteClientNotice, RemoteDisconnect,
};
use mergetray_core::remote::host::RemoteHostManager;
use mergetray_core::remote::protocol::DisconnectCode;
use mergetray_core::tools::env::{PathSource, ToolPaths};
use mergetray_core::{Core, time::Timestamp};

use crate::{FakeGitHub, ManualClock, deps};

fn empty_tools() -> ToolPaths {
    ToolPaths::from_path_env("", PathSource::Fallback, None)
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn extract_field<'a>(output: &'a str, prefix: &str) -> &'a str {
    output
        .lines()
        .find_map(|line| line.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("expected line starting with `{prefix}` in:\n{output}"))
        .trim()
}

#[test]
fn remote_cli_validates_arguments_and_prints_help() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mergetray-dev.sqlite");
    let tools = empty_tools();

    let help = run_command_with_tools(&args(&["--help"]), dir.path(), &db, tools.clone()).unwrap();
    assert!(help.contains("remote status"), "{help}");
    assert!(help.contains("remote enable"), "{help}");
    assert!(help.contains("remote revoke"), "{help}");

    let short_help =
        run_command_with_tools(&args(&["-h"]), dir.path(), &db, tools.clone()).unwrap();
    assert_eq!(short_help, help);

    for bad in [
        &[][..],
        &["unknown"],
        &["status", "extra"],
        &["disable", "extra"],
        &["devices", "extra"],
        &["enable", "--port"],
        &["enable", "--port", "0"],
        &["enable", "--port", "70000"],
        &["enable", "--port", "abc"],
        &["enable", "--port", "47323", "--port", "47324"],
        &["enable", "--bogus"],
        &["pair", "--bogus"],
        &["revoke"],
        &["revoke", "not-a-uuid"],
        &["revoke", "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b", "extra"],
    ] {
        let error = run_command_with_tools(&args(bad), dir.path(), &db, tools.clone()).unwrap_err();
        assert!(!error.trim().is_empty(), "empty error for {bad:?}");
    }
    assert!(
        !db.exists(),
        "invalid CLI arguments must not create a database"
    );
}

fn assert_uninitialized_directory_stays_clean(data_dir: &std::path::Path, db: &std::path::Path) {
    let tools = empty_tools();
    let status = run_command_with_tools(&args(&["status"]), data_dir, db, tools.clone()).unwrap();
    assert!(
        status.contains("Engine: stopped (not initialized)"),
        "{status}"
    );
    assert!(
        status.contains("Remote access: disabled (port 47323)"),
        "{status}"
    );
    assert!(status.contains("Tailscale: not installed"), "{status}");
    assert!(!db.exists());

    assert_eq!(
        run_command_with_tools(&args(&["devices"]), data_dir, db, tools.clone()).unwrap(),
        "No paired devices."
    );
    assert!(
        run_command_with_tools(&args(&["disable"]), data_dir, db, tools.clone())
            .unwrap()
            .contains("disabled")
    );
    assert!(
        run_command_with_tools(&args(&["pair", "--cancel"]), data_dir, db, tools.clone())
            .unwrap()
            .contains("No active pairing code")
    );

    let missing_id = DeviceId::generate().to_string();
    let revoke_err =
        run_command_with_tools(&args(&["revoke", &missing_id]), data_dir, db, tools.clone())
            .unwrap_err();
    assert!(revoke_err.contains(&missing_id), "{revoke_err}");

    let pair_err = run_command_with_tools(&args(&["pair"]), data_dir, db, tools).unwrap_err();
    assert!(pair_err.contains("not running"), "{pair_err}");
    assert!(!db.exists());
}

#[test]
fn offline_queries_leave_interrupted_actions_for_engine_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("host.sqlite");
    let run = |cmd| run_command_with_tools(&args(&[cmd]), dir.path(), &db, empty_tools()).unwrap();
    let _enabled = run("enable");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let _rows = conn
        .execute(
            "UPDATE actions SET status = 'running', finished_at = NULL",
            [],
        )
        .unwrap();

    for cmd in ["status", "devices"] {
        let _output = run(cmd);
        let status: String = conn
            .query_row("SELECT status FROM actions", [], |row| row.get(0))
            .unwrap();
        assert_eq!(status, "running", "{cmd} ran startup recovery");
    }
}

#[test]
fn remote_cli_handles_uninitialized_and_stopped_directories_offline() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("fresh-host");
    let db = data_dir.join("mergetray-dev.sqlite");
    let tools = empty_tools();

    assert_uninitialized_directory_stays_clean(&data_dir, &db);

    // Offline enable initializes the directory and persists config + action log entry.
    let enabled = run_command_with_tools(
        &args(&["enable", "--port", "48123"]),
        &data_dir,
        &db,
        tools.clone(),
    )
    .unwrap();
    assert!(
        enabled.contains("Remote access enabled (port 48123)."),
        "{enabled}"
    );
    assert!(enabled.contains("Engine is stopped"), "{enabled}");
    assert!(enabled.contains("Tailscale: not installed"), "{enabled}");
    assert!(db.exists());

    let status = run_command_with_tools(&args(&["status"]), &data_dir, &db, tools.clone()).unwrap();
    assert!(status.contains("Engine: stopped"), "{status}");
    assert!(
        status.contains("Remote access: enabled (port 48123)"),
        "{status}"
    );
    assert!(status.contains("Host listener: stopped"), "{status}");

    // Seed a paired device while stopped and verify offline devices + revoke.
    let client_id = DeviceId::generate();
    {
        let core = Core::open_in_data_dir(
            &db,
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(1_700_000_000_000))),
                &data_dir,
            ),
        )
        .unwrap();
        let ActionOutcome::PairingCodeCreated {
            code: pairing_code, ..
        } = core
            .dispatch(Actor::Human, Action::CreatePairingCode)
            .unwrap()
        else {
            panic!("expected PairingCodeCreated");
        };
        let _grant = core
            .redeem_pairing_code(&pairing_code, client_id, "Travel MacBook")
            .unwrap();
        core.shutdown();
    }

    let devices =
        run_command_with_tools(&args(&["devices"]), &data_dir, &db, tools.clone()).unwrap();
    assert!(devices.contains(&client_id.to_string()), "{devices}");
    assert!(devices.contains("Travel MacBook"), "{devices}");

    let revoked = run_command_with_tools(
        &args(&["revoke", &client_id.to_string()]),
        &data_dir,
        &db,
        tools.clone(),
    )
    .unwrap();
    assert!(revoked.contains("Travel MacBook"), "{revoked}");
    assert!(revoked.contains(&client_id.to_string()), "{revoked}");

    assert_eq!(
        run_command_with_tools(&args(&["devices"]), &data_dir, &db, tools.clone()).unwrap(),
        "No paired devices."
    );
    assert_eq!(
        run_command_with_tools(&args(&["disable"]), &data_dir, &db, tools.clone()).unwrap(),
        "Remote access disabled."
    );
    let status = run_command_with_tools(&args(&["status"]), &data_dir, &db, tools).unwrap();
    assert!(
        status.contains("Remote access: disabled (port 48123)"),
        "{status}"
    );
}

fn pair_live_client(
    listen_addr: &str,
    app_version: &str,
    client_id: DeviceId,
    pairing_code: &str,
) -> (RemoteClient, mpsc::Receiver<RemoteDisconnect>) {
    let (disconnect_tx, disconnect_rx) = mpsc::channel();
    let identity = RemoteClientIdentity {
        device_id: client_id,
        device_name: "Field Laptop".to_owned(),
        app_version: app_version.to_owned(),
    };
    let (client, _host_info) = RemoteClient::pair(
        listen_addr,
        &identity,
        pairing_code,
        ClientOptions::default(),
        Arc::new(move |notice| {
            if let RemoteClientNotice::Disconnected(reason) = notice {
                let _sent = disconnect_tx.send(reason);
            }
        }),
    )
    .unwrap();
    (client, disconnect_rx)
}

#[test]
fn live_admin_server_manages_listening_host_pairing_devices_and_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mergetray-dev.sqlite");
    let mut core_deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(1_700_000_000_000))),
        dir.path(),
    );
    core_deps.default_device_name = Some("Office Mac Mini".to_owned());
    let core = Arc::new(Core::open_in_data_dir(&db, core_deps).unwrap());
    let manager = RemoteHostManager::start_with_binder(
        Arc::clone(&core),
        Duration::from_millis(50),
        Box::new(|_core, _port| {
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|error| error.to_string())
        }),
    )
    .unwrap();
    let socket = admin_socket_path(&db);
    let admin = AdminServer::start(Arc::clone(&core), socket.clone()).unwrap();
    assert_eq!(
        std::fs::symlink_metadata(&socket)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let run = |cmd: &[&str]| run_command_with_tools(&args(cmd), dir.path(), &db, empty_tools());

    let status = run(&["status"]).unwrap();
    assert!(status.contains("Engine: running"), "{status}");
    assert!(status.contains("Device: Office Mac Mini"), "{status}");
    assert!(status.contains("Host listener: disabled"), "{status}");
    assert!(
        run(&["pair"])
            .unwrap_err()
            .contains("Turn on remote access")
    );

    // Enable starts the listener synchronously (waits for reconcile) and reports the bind address.
    let enabled = run(&["enable"]).unwrap();
    let listen_addr = extract_field(&enabled, "Host listener: listening on ").to_owned();
    assert!(listen_addr.starts_with("127.0.0.1:"), "{enabled}");
    assert!(
        run(&["status"])
            .unwrap()
            .contains(&format!("Host listener: listening on {listen_addr}"))
    );

    // Generate a one-time pairing code and pair a real RemoteClient over WebSocket.
    let paired_out = run(&["pair"]).unwrap();
    let pairing_code = extract_field(&paired_out, "Pairing code: ").to_owned();
    assert_eq!(pairing_code.len(), 9, "{paired_out}");
    assert!(paired_out.contains(&format!("Host listener: listening on {listen_addr}")));

    let client_id = DeviceId::generate();
    let (client, disconnect_rx) =
        pair_live_client(&listen_addr, core.app_version(), client_id, &pairing_code);

    let devices = run(&["devices"]).unwrap();
    assert!(devices.contains(&client_id.to_string()), "{devices}");
    assert!(devices.contains("Field Laptop"), "{devices}");
    assert!(run(&["status"]).unwrap().contains("Paired devices: 1"));

    // Revoking via CLI revokes in DB AND kicks the live WebSocket connection immediately.
    let revoked = run(&["revoke", &client_id.to_string()]).unwrap();
    assert!(revoked.contains("Field Laptop"), "{revoked}");
    let disconnect = disconnect_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("revoked client should disconnect promptly");
    assert!(
        matches!(
            disconnect,
            RemoteDisconnect::Server {
                code: DisconnectCode::Revoked,
                ..
            }
        ),
        "{disconnect:?}"
    );
    client.close();

    // Generate then cancel a pairing code, then disable the host.
    let _created = run(&["pair"]).unwrap();
    assert!(run(&["status"]).unwrap().contains("Pairing code: active"));
    assert_eq!(
        run(&["pair", "--cancel"]).unwrap(),
        "Pairing code cancelled."
    );
    assert!(run(&["status"]).unwrap().contains("Pairing code: none"));

    assert_eq!(run(&["disable"]).unwrap(), "Remote access disabled.");
    let status = run(&["status"]).unwrap();
    assert!(status.contains("Remote access: disabled"), "{status}");
    assert!(status.contains("Host listener: disabled"), "{status}");

    drop(admin);
    assert!(!socket.exists(), "dropping AdminServer removes admin.sock");
    drop(manager);
    core.shutdown();
}

#[test]
fn live_admin_server_surfaces_listener_errors_in_enable_status_and_pair() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mergetray-dev.sqlite");
    let core = Arc::new(
        Core::open_in_data_dir(
            &db,
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(1_700_000_000_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    let manager = RemoteHostManager::start_with_binder(
        Arc::clone(&core),
        Duration::from_secs(60),
        Box::new(|_core, _port| {
            Err("Tailscale is stopped. Start Tailscale to use hosting.".to_owned())
        }),
    )
    .unwrap();
    let admin = AdminServer::start(Arc::clone(&core), admin_socket_path(&db)).unwrap();
    let tools = empty_tools();

    let enabled =
        run_command_with_tools(&args(&["enable"]), dir.path(), &db, tools.clone()).unwrap();
    assert!(
        enabled.contains("Tailscale is stopped. Start Tailscale to use hosting."),
        "{enabled}"
    );
    assert!(enabled.contains("keep retrying"), "{enabled}");

    let status =
        run_command_with_tools(&args(&["status"]), dir.path(), &db, tools.clone()).unwrap();
    assert!(
        status.contains(
            "Host listener: error: Tailscale is stopped. Start Tailscale to use hosting."
        ),
        "{status}"
    );

    let paired = run_command_with_tools(&args(&["pair"]), dir.path(), &db, tools).unwrap();
    assert!(paired.contains("Pairing code: "), "{paired}");
    assert!(
        paired.contains("Warning: host listener error: Tailscale is stopped."),
        "{paired}"
    );

    drop(admin);
    drop(manager);
    core.shutdown();
}

#[test]
fn live_admin_server_reports_pending_reconciliation_when_wait_does_not_complete() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mergetray-dev.sqlite");
    let core = Arc::new(
        Core::open_in_data_dir(
            &db,
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(1_700_000_000_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    // Start AdminServer without a RemoteHostManager so `wait_for_remote_host_reconcile`
    // returns `false` immediately, exercising the pending-reconciliation output path.
    let admin = AdminServer::start(Arc::clone(&core), admin_socket_path(&db)).unwrap();
    let tools = empty_tools();

    let enabled =
        run_command_with_tools(&args(&["enable"]), dir.path(), &db, tools.clone()).unwrap();
    assert!(enabled.contains("pending"), "{enabled}");
    assert!(core.remote_access_config().unwrap().enabled);

    let disabled = run_command_with_tools(&args(&["disable"]), dir.path(), &db, tools).unwrap();
    assert!(disabled.contains("pending"), "{disabled}");
    assert!(!core.remote_access_config().unwrap().enabled);

    drop(admin);
    core.shutdown();
}

#[test]
fn remote_status_does_not_report_stopped_while_directory_lock_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("mergetray-dev.sqlite");
    let lock_path = db.with_file_name(".mergetray-engine.lock");
    let lock_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    lock_file.try_lock().unwrap();

    // Directory is locked by a starting (or non-headless) engine, and neither
    // the database nor admin.sock exists yet.
    let err =
        run_command_with_tools(&args(&["status"]), dir.path(), &db, empty_tools()).unwrap_err();
    assert!(!err.contains("stopped (not initialized)"), "{err}");
    assert!(
        err.contains("starting") || err.contains("already using"),
        "{err}"
    );
    assert!(!db.exists());
    drop(lock_file);

    // When admin.sock comes up while a retry is waiting on a locked directory,
    // `remote status` connects seamlessly.
    let core = Arc::new(
        Core::open_in_data_dir(
            &db,
            deps(
                Arc::new(FakeGitHub::default()),
                Arc::new(ManualClock::new(Timestamp::from_millis(1_700_000_000_000))),
                dir.path(),
            ),
        )
        .unwrap(),
    );
    let socket = admin_socket_path(&db);
    let server_core = Arc::clone(&core);
    let server_socket = socket.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        AdminServer::start(server_core, server_socket).unwrap()
    });

    let status =
        run_command_with_tools(&args(&["status"]), dir.path(), &db, empty_tools()).unwrap();
    assert!(status.contains("Engine: running"), "{status}");

    let admin = handle.join().unwrap();
    drop(admin);
    core.shutdown();
}
