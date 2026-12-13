//! Local handoff from Linear's Custom script to the running desktop window.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mergetray_core::handoff::LinearHandoff;
use mergetray_core::local_socket::{
    BoundUnixListener, ConnectionLimiter, SocketGuard, reject_busy, verify_same_user,
};
use tauri::{AppHandle, Emitter, Manager, State};

pub(crate) const EVENT: &str = "mergetray://linear-handoff";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_CONNECTIONS: usize = 16;
const BUSY_REPLY: &[u8] = b"MergeTray is busy handling other requests. Try again.";

type OnHandoff = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub(crate) struct Inbox {
    pending: Arc<Mutex<Option<LinearHandoff>>>,
    guard: SocketGuard,
    stopping: Arc<AtomicBool>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Inbox {
    pub(crate) fn start(socket: PathBuf, app: AppHandle) -> std::io::Result<Arc<Self>> {
        Self::start_with_notifier(
            socket,
            Arc::new(move || {
                if let Some(window) = app.get_window("main") {
                    let _shown = window.show();
                    let _focused = window.set_focus();
                }
                let _notified = app.emit(EVENT, ());
            }),
        )
    }

    fn start_with_notifier(socket: PathBuf, on_handoff: OnHandoff) -> std::io::Result<Arc<Self>> {
        let listener = BoundUnixListener::bind(socket)?;
        let guard = listener.socket_guard();
        let stopping = Arc::new(AtomicBool::new(false));
        let limiter = ConnectionLimiter::new(MAX_CONCURRENT_CONNECTIONS);
        let pending = Arc::new(Mutex::new(None));
        let worker_pending = Arc::clone(&pending);
        let worker_stopping = Arc::clone(&stopping);
        let thread = std::thread::Builder::new()
            .name("linear-handoff".to_owned())
            .spawn(move || {
                let mut workers: Vec<(UnixStream, std::thread::JoinHandle<()>)> = Vec::new();
                for connection in listener.incoming() {
                    if worker_stopping.load(Ordering::SeqCst) {
                        break;
                    }
                    match connection {
                        Ok(stream) => {
                            if let Err(error) = verify_same_user(&stream) {
                                tracing::warn!(%error, "rejected unauthorized Linear handoff peer");
                                continue;
                            }
                            workers.retain(|(_, worker)| !worker.is_finished());
                            let Some(permit) = limiter.try_acquire() else {
                                tracing::warn!(
                                    limit = MAX_CONCURRENT_CONNECTIONS,
                                    "rejected Linear handoff connection: too many concurrent requests"
                                );
                                reject_busy(stream, BUSY_REPLY);
                                continue;
                            };
                            let pending = Arc::clone(&worker_pending);
                            let on_handoff = Arc::clone(&on_handoff);
                            let spawned = stream.try_clone().and_then(|connection| {
                                std::thread::Builder::new()
                                    .name("linear-handoff-request".to_owned())
                                    .spawn(move || {
                                        let _permit = permit;
                                        receive(stream, &pending, &on_handoff);
                                    })
                                    .map(|worker| (connection, worker))
                            });
                            match spawned {
                                Ok(worker) => workers.push(worker),
                                Err(error) => {
                                    tracing::error!(%error, "could not start Linear handoff worker");
                                }
                            }
                        }
                        Err(error) => tracing::warn!(%error, "Linear handoff connection failed"),
                    }
                }
                for (connection, worker) in workers {
                    let _closed = connection.shutdown(std::net::Shutdown::Both);
                    let _joined = worker.join();
                }
            })?;
        Ok(Arc::new(Self {
            pending,
            guard,
            stopping,
            thread: Mutex::new(Some(thread)),
        }))
    }

    fn take(&self) -> Option<LinearHandoff> {
        self.pending.lock().ok()?.take()
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _woken = UnixStream::connect(self.guard.path());
        if let Ok(mut slot) = self.thread.lock()
            && let Some(thread) = slot.take()
        {
            let _joined = thread.join();
        }
        self.guard.remove_if_owned();
    }
}

fn receive(mut stream: UnixStream, pending: &Mutex<Option<LinearHandoff>>, on_handoff: &OnHandoff) {
    let _timeout = stream.set_read_timeout(Some(TIMEOUT));
    let _timeout = stream.set_write_timeout(Some(TIMEOUT));
    let mut body = Vec::new();
    let parsed = Read::by_ref(&mut stream)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut body)
        .ok()
        .filter(|_| u64::try_from(body.len()).is_ok_and(|len| len <= MAX_BYTES))
        .and_then(|_| serde_json::from_slice::<LinearHandoff>(&body).ok());
    let Some(handoff) = parsed else {
        let _sent = stream.write_all(b"Invalid Linear handoff");
        let _closed = stream.shutdown(std::net::Shutdown::Write);
        return;
    };
    if let Err(error) = handoff.validate() {
        let _sent = stream.write_all(error.as_bytes());
        let _closed = stream.shutdown(std::net::Shutdown::Write);
        return;
    }
    if let Ok(mut slot) = pending.lock() {
        *slot = Some(handoff);
    }
    on_handoff();
    let _sent = stream.write_all(b"OK");
    let _closed = stream.shutdown(std::net::Shutdown::Write);
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri command state is passed by value"
)]
pub(crate) fn take_linear_handoff(inbox: State<'_, Arc<Inbox>>) -> Option<LinearHandoff> {
    inbox.take()
}

pub(crate) fn forward_from_env(identifier: &str) -> Result<(), String> {
    let issue_identifier = std::env::var("LINEAR_ISSUE_IDENTIFIER")
        .map_err(|_missing| "Linear did not provide LINEAR_ISSUE_IDENTIFIER".to_owned())?;
    let prompt = std::env::var("LINEAR_PROMPT")
        .map_err(|_missing| "Linear did not provide LINEAR_PROMPT".to_owned())?;
    let handoff = LinearHandoff {
        identifier: issue_identifier,
        prompt,
        work_dir: std::env::var("LINEAR_WORK_DIR").ok(),
        url: issue_url_arg(std::env::args().skip(2))?,
    };
    handoff.validate()?;
    let socket = crate::links::socket_path(identifier, crate::DATABASE_FILE, "linear.sock")?;
    let mut stream = connect(&socket)?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|error| error.to_string())?;
    stream
        .write_all(&serde_json::to_vec(&handoff).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    stream
        .shutdown(std::net::Shutdown::Write)
        .map_err(|error| error.to_string())?;
    let mut reply = String::new();
    let _read = stream
        .read_to_string(&mut reply)
        .map_err(|error| error.to_string())?;
    if reply == "OK" { Ok(()) } else { Err(reply) }
}

/// The value of `--issue-url`, from the arguments after `linear-handoff`.
fn issue_url_arg(mut args: impl Iterator<Item = String>) -> Result<Option<String>, String> {
    let mut url = None;
    while let Some(arg) = args.next() {
        if arg == "--issue-url" {
            url = Some(args.next().ok_or("--issue-url needs a URL")?);
        } else {
            return Err(format!("Unknown linear-handoff argument: {arg}"));
        }
    }
    Ok(url)
}

fn connect_verified(socket: &Path) -> std::io::Result<UnixStream> {
    let stream = UnixStream::connect(socket)?;
    verify_same_user(&stream)?;
    Ok(stream)
}

fn is_not_running_error(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
    )
}

fn connect(socket: &Path) -> Result<UnixStream, String> {
    match connect_verified(socket) {
        Ok(stream) => return Ok(stream),
        Err(error) if !is_not_running_error(&error) => return Err(error.to_string()),
        Err(_) => {}
    }
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let bundle = executable
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
        .ok_or("Open MergeTray before using Linear Custom script")?;
    #[expect(
        clippy::disallowed_methods,
        reason = "Ask Launch Services to open the existing app bundle"
    )]
    let status = Command::new("/usr/bin/open")
        .arg("-a")
        .arg(bundle)
        .status()
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!("Could not open MergeTray: {status}"));
    }
    for _attempt in 0..20 {
        match connect_verified(socket) {
            Ok(stream) => return Ok(stream),
            Err(error) if !is_not_running_error(&error) => return Err(error.to_string()),
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Err("MergeTray did not open in time".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    fn try_send(socket: &Path, handoff: &LinearHandoff) -> std::io::Result<String> {
        let mut stream = connect_verified(socket)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.write_all(&serde_json::to_vec(handoff).unwrap())?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut reply = String::new();
        let _read = stream.read_to_string(&mut reply)?;
        Ok(reply)
    }

    fn send(socket: &Path, handoff: &LinearHandoff) -> String {
        try_send(socket, handoff).unwrap()
    }

    #[test]
    fn linear_inbox_protects_live_sockets_reclaims_stale_and_delivers() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("regular.sock");
        std::fs::write(&regular, b"keep").unwrap();
        let err = Inbox::start_with_notifier(regular.clone(), Arc::new(|| {})).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&regular).unwrap(), b"keep");

        let socket = dir.path().join("linear.sock");
        let stale = UnixListener::bind(&socket).unwrap();
        drop(stale);

        let notifications = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&notifications);
        let inbox = Inbox::start_with_notifier(
            socket.clone(),
            Arc::new(move || {
                let _prev = count.fetch_add(1, Ordering::SeqCst);
            }),
        )
        .unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&socket)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );

        // Live instance must not be clobbered.
        let err = Inbox::start_with_notifier(socket.clone(), Arc::new(|| {})).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);

        let payload = LinearHandoff {
            identifier: "ENG-42".to_owned(),
            prompt: "Investigate".to_owned(),
            work_dir: None,
            url: None,
        };
        assert_eq!(send(&socket, &payload), "OK");
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
        assert_eq!(inbox.take().unwrap().identifier, "ENG-42");

        drop(inbox);
        assert!(!socket.exists());
    }

    #[test]
    fn linear_inbox_caps_concurrent_connections() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("capped.linear.sock");
        let inbox = Inbox::start_with_notifier(socket.clone(), Arc::new(|| {})).unwrap();

        let mut held = Vec::new();
        for _ in 0..MAX_CONCURRENT_CONNECTIONS {
            let mut stream = UnixStream::connect(&socket).unwrap();
            stream.write_all(b"{").unwrap();
            held.push(stream);
        }

        let mut rejected = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let mut probe = UnixStream::connect(&socket).unwrap();
            probe
                .set_read_timeout(Some(Duration::from_millis(250)))
                .unwrap();
            let _written = probe.write_all(b"{\"identifier\":\"ENG-1\",\"prompt\":\"Hi\"}");
            let _shut = probe.shutdown(std::net::Shutdown::Write);
            let mut reply = String::new();
            if probe.read_to_string(&mut reply).is_ok() && reply.contains("busy") {
                rejected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            rejected,
            "expected excess Linear handoff to be rejected as busy"
        );

        held.clear();
        let payload = LinearHandoff {
            identifier: "ENG-99".to_owned(),
            prompt: "Recovered".to_owned(),
            work_dir: None,
            url: None,
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut delivered = false;
        while Instant::now() < deadline {
            if try_send(&socket, &payload).is_ok_and(|reply| reply == "OK") {
                delivered = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(delivered, "expected inbox to accept requests after release");
        drop(inbox);
    }

    #[test]
    fn connect_fails_immediately_on_permission_denied_instead_of_launching_app() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("unwritable.sock");
        let _listener = UnixListener::bind(&socket).unwrap();
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o000)).unwrap();

        let err = connect(&socket).unwrap_err();
        let _restored = std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600));
        assert!(
            !err.contains("Open MergeTray"),
            "expected immediate permission error, got: {err}"
        );

        // Missing and stale sockets still fall through to the launch path.
        let missing = dir.path().join("missing.sock");
        let missing_err = connect(&missing).unwrap_err();
        assert!(
            missing_err.contains("Open MergeTray"),
            "expected launch fallback for missing socket, got: {missing_err}"
        );

        let stale = dir.path().join("stale.sock");
        let listener = UnixListener::bind(&stale).unwrap();
        drop(listener);
        let stale_err = connect(&stale).unwrap_err();
        assert!(
            stale_err.contains("Open MergeTray"),
            "expected launch fallback for stale socket, got: {stale_err}"
        );
    }
}
