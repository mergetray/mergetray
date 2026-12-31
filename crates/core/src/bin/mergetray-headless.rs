//! A headless MergeTray engine: interactive JSON-lines over stdio, always-on
//! `serve` mode for background services, and local CLI subcommands.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use mergetray_core::error::{ApiError, CoreError};
use mergetray_core::ids::SessionId;
use mergetray_core::remote::cli::{AdminServer, admin_socket_path};
use mergetray_core::remote_access::{DEFAULT_REMOTE_ACCESS_PORT, RemoteHostStatus};
use mergetray_core::runtime::Runtime;
use mergetray_core::sessions::ViewerGone;
use mergetray_core::signals::AgentSignals;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{ChangeNotifier, Core, CoreDeps, Request};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc as input_channel, oneshot, watch};

type Error = Box<dyn std::error::Error + Send + Sync>;

const USAGE: &str = "Usage: mergetray-headless --data-dir DIR
       mergetray-headless --data-dir DIR serve
       mergetray-headless --data-dir DIR hook <trigger id> --token <token> [key=value ...] [--body <json> | --body -]
       mergetray-headless --data-dir DIR remote <status|enable|disable|pair|devices|revoke> ...

Without a subcommand, runs in the foreground reading JSON requests one per stdin line;
EOF, SIGINT or SIGTERM stops the engine. With `serve`, runs without stdio JSON I/O
(for background services like launchd or systemd) until SIGINT or SIGTERM.
The `hook` command delivers to a trigger of the engine running in DIR.
The `remote` command manages remote access for DIR.
See https://mergetray.com/docs/integrations/run-the-headless-engine/.";

enum RunMode {
    Stdio,
    Serve,
}

/// Requests that attach live stdio event streams rather than returning a single
/// [`Core::handle`] reply.
#[derive(Deserialize)]
#[serde(
    tag = "method",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum TransportRequest {
    AttachSession { session_id: SessionId },
}

enum HeadlessRequest {
    Core(Request),
    Transport(TransportRequest),
}

fn parse_headless_request(value: Value) -> Result<(u64, HeadlessRequest), serde_json::Error> {
    let mut object = serde_json::from_value::<serde_json::Map<String, Value>>(value)?;
    let id = match object.remove("id") {
        Some(raw) => serde_json::from_value::<u64>(raw)?,
        None => return Err(serde::de::Error::missing_field("id")),
    };
    let is_attach_session = object.get("method").and_then(Value::as_str) == Some("attach_session");
    let body = Value::Object(object);
    let request = if is_attach_session {
        HeadlessRequest::Transport(serde_json::from_value(body)?)
    } else {
        HeadlessRequest::Core(serde_json::from_value(body)?)
    };
    Ok((id, request))
}

/// Session sinks must not block an agent on a slow client. A full queue or
/// closed stdout stops this host rather than silently losing output.
#[derive(Clone)]
struct Output {
    messages: mpsc::SyncSender<Value>,
    failed: watch::Sender<bool>,
}

impl Output {
    fn send(&self, value: Value) -> io::Result<()> {
        self.messages.try_send(value).map_err(|error| {
            let _sent = self.failed.send(true);
            io::Error::other(error.to_string())
        })
    }
}

fn main() {
    if let Err(error) = command() {
        let _written = writeln!(io::stderr(), "{error}");
        std::process::exit(1);
    }
    // Bypass stdout cleanup: a signalled writer can still hold its lock while
    // blocked on a client. All engine state has already been shut down.
    std::process::exit(0);
}

fn command() -> Result<(), Error> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_deref() == Some(std::ffi::OsStr::new("mcp")) {
        mergetray_core::external_actions::forward_mcp_from_env()?;
        return Ok(());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("--help"))
        || first.as_deref() == Some(std::ffi::OsStr::new("-h"))
    {
        writeln!(io::stdout(), "{USAGE}")?;
        return Ok(());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("--version"))
        || first.as_deref() == Some(std::ffi::OsStr::new("-V"))
    {
        writeln!(
            io::stdout(),
            "mergetray-headless {}",
            headless_app_version()
        )?;
        return Ok(());
    }
    let directory = args.next().filter(|path| !path.is_empty());
    if first.as_deref() != Some(std::ffi::OsStr::new("--data-dir")) {
        return Err(USAGE.into());
    }
    let directory = PathBuf::from(directory.ok_or(USAGE)?);
    let rest = args
        .map(std::ffi::OsString::into_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_not_utf8| "Arguments must be UTF-8 text.")?;
    let mode = match rest.first().map(String::as_str) {
        None => RunMode::Stdio,
        Some("serve") if rest.len() == 1 => RunMode::Serve,
        Some("hook") => return hook(&directory, &rest),
        Some("remote") => return remote(&directory, rest.get(1..).unwrap_or(&[])),
        Some(_) => return Err(USAGE.into()),
    };
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    mergetray_core::tools::limits::raise_open_file_limit();
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?
        .block_on(run(directory, mode))
}

/// Debug and release builds keep separate databases, as on desktop.
fn database(directory: &Path) -> PathBuf {
    directory.join(if cfg!(debug_assertions) {
        "mergetray-dev.sqlite"
    } else {
        "mergetray.sqlite"
    })
}

/// `hook …`, delivered over the control socket of the engine in `directory`.
fn hook(directory: &Path, args: &[String]) -> Result<(), Error> {
    // A missing directory has no engine; the socket error says so.
    let directory = directory
        .canonicalize()
        .unwrap_or_else(|_missing| directory.to_owned());
    let socket = database(&directory).with_extension("control.sock");
    let message = mergetray_core::links::run_command(args, &socket, &mut io::stdin())?;
    writeln!(io::stdout(), "{message}")?;
    Ok(())
}

/// `remote …`, managing remote access for `directory` (live via `admin.sock`
/// when running, or offline against the data directory when stopped).
fn remote(directory: &Path, args: &[String]) -> Result<(), Error> {
    if directory.components().as_path().is_symlink() {
        return Err(format!("{} is not a regular directory.", directory.display()).into());
    }
    let directory = directory
        .canonicalize()
        .unwrap_or_else(|_missing| directory.to_owned());
    let db = database(&directory);
    let message = mergetray_core::remote::cli::run_command(args, &directory, &db)?;
    writeln!(io::stdout(), "{message}")?;
    Ok(())
}

/// Application version advertised in remote handshakes. Defaults to the crate
/// version (`0.1.0` for local source builds) and can be set at build time via
/// `MERGETRAY_APP_VERSION` (for example `0.3.N`) to match a released desktop build.
fn headless_app_version() -> String {
    option_env!("MERGETRAY_APP_VERSION")
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_owned()
}

fn start_engine(
    directory: &Path,
    on_change: Option<ChangeNotifier>,
) -> Result<(PathBuf, Runtime, AdminServer), Error> {
    mergetray_core::fs_security::ensure_private_dir(directory)?;
    let directory = directory.canonicalize()?;
    let database = database(&directory);
    let mut deps = CoreDeps::system(ToolPaths::resolve(), directory.join("worktrees"));
    deps.app_version = headless_app_version();
    let executable = std::env::current_exe()?.to_string_lossy().into_owned();
    deps.signals = Some(AgentSignals {
        socket: database.with_extension("control.sock"),
        // Command trigger sources name this engine's directory, so the
        // command reaches it rather than a desktop app.
        hook: vec![
            executable.clone(),
            "--data-dir".to_owned(),
            directory.to_string_lossy().into_owned(),
        ],
        forwarder: executable,
    });
    deps.on_change = on_change;
    let runtime = Runtime::start_in_data_dir(&database, deps, 0)?;
    let admin = AdminServer::start(Arc::clone(runtime.core()), admin_socket_path(&database))?;
    log_startup(&database, runtime.core(), runtime.webhook_error());
    Ok((database, runtime, admin))
}

fn log_startup(database: &Path, core: &Core, webhook_error: Option<&io::Error>) {
    if let Some(error) = webhook_error {
        tracing::error!(%error, "could not open the HTTP trigger port");
    }
    let identity = core.device_identity().ok();
    let device_name = identity
        .as_ref()
        .map_or("unknown", |device| device.name.as_str());
    let port = core
        .remote_access_config()
        .map_or(DEFAULT_REMOTE_ACCESS_PORT, |config| config.port);
    match core.remote_host_status() {
        RemoteHostStatus::Listening { address } => {
            tracing::info!(
                database = %database.display(),
                device = device_name,
                %address,
                "headless engine ready; remote access listening on Tailscale"
            );
        }
        RemoteHostStatus::Error { message } => {
            tracing::error!(
                database = %database.display(),
                device = device_name,
                port,
                error = %message,
                "could not start the remote access listener; retrying until Tailscale is available"
            );
        }
        RemoteHostStatus::Disabled => {
            tracing::info!(
                database = %database.display(),
                device = device_name,
                "headless engine ready; remote access is disabled"
            );
        }
    }
}

async fn run(directory: PathBuf, mode: RunMode) -> Result<(), Error> {
    // Install signal handling before starting any engine processes.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    match mode {
        RunMode::Serve => {
            let (_database, mut runtime, admin) = start_engine(&directory, None)?;
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
            drop(admin);
            runtime.shutdown();
            drop(runtime);
            Ok(())
        }
        RunMode::Stdio => run_stdio(&directory, &mut interrupt, &mut terminate).await,
    }
}

async fn run_stdio(
    directory: &Path,
    interrupt: &mut tokio::signal::unix::Signal,
    terminate: &mut tokio::signal::unix::Signal,
) -> Result<(), Error> {
    let (messages, receiver) = mpsc::sync_channel(256);
    let (failed, mut failure) = watch::channel(false);
    let output = Output {
        messages,
        failed: failed.clone(),
    };
    let (finished, completion) = oneshot::channel();
    let _writer = thread::Builder::new()
        .name("headless-output".to_owned())
        .spawn(move || {
            let result = write_output(receiver);
            if result.is_err() {
                let _sent = failed.send(true);
            }
            let _sent = finished.send(result);
        })?;
    let notifications = output.clone();
    let on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = notifications.send(json!({"event":"changed"}));
    })));
    let (database, mut runtime, admin) = start_engine(directory, on_change)?;
    let (input, requests) = input_channel::channel(1);
    // This thread owns no engine state. A signal can stop the engine even
    // when the client leaves stdin open without completing its next line.
    let _reader = thread::Builder::new()
        .name("headless-input".to_owned())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                if input.blocking_send(line).is_err() {
                    break;
                }
            }
        })?;
    output.send(json!({
        "event": "ready",
        "database": database,
        "remoteHost": runtime.core().remote_host_status(),
    }))?;
    let mut active_request = None;
    let result = tokio::select! {
        result = serve(Arc::clone(runtime.core()), requests, output.clone(), &mut active_request) => result.map(|()| true),
        _ = interrupt.recv() => Ok(false),
        _ = terminate.recv() => Ok(false),
        _ = failure.changed() => Err(io::Error::other("Headless output closed or the client could not keep up.").into()),
    };
    drop(admin);
    runtime.shutdown();
    if let Some(request) = active_request {
        let _finished = request.await?;
        // The request may have been starting an agent when shutdown began.
        runtime.shutdown();
    }
    drop(runtime);
    drop(output);
    // Drain EOF replies without blocking shutdown signals if stdout stalls.
    // The writer owns no engine state and can be left behind on a signal.
    if result? {
        tokio::select! {
            result = completion => result.map_err(|_closed| io::Error::other("Headless output worker panicked."))??,
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
    }
    Ok(())
}

fn write_output(receiver: mpsc::Receiver<Value>) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    for message in receiver {
        serde_json::to_writer(&mut stdout, &message)?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}

async fn serve(
    core: Arc<Core>,
    mut input: input_channel::Receiver<io::Result<String>>,
    output: Output,
    active_request: &mut Option<tokio::task::JoinHandle<Result<Value, CoreError>>>,
) -> Result<(), Error> {
    while let Some(line) = input.recv().await {
        let value = serde_json::from_str::<Value>(&line?);
        let id = value
            .as_ref()
            .ok()
            .and_then(|value| value.get("id"))
            .cloned();
        let request = value.and_then(parse_headless_request);
        let response = match request {
            Ok((request_id, request)) => {
                let core = Arc::clone(&core);
                let events = output.clone();
                let task = active_request.insert(tokio::task::spawn_blocking(move || {
                    execute(&core, request, &events)
                }));
                let result = task.await?;
                let _finished = active_request.take();
                match result {
                    Ok(result) => json!({"id": request_id, "result": result}),
                    Err(error) => json!({"id": request_id, "error": ApiError::from(error)}),
                }
            }
            Err(error) => {
                json!({"id":id,"error":ApiError::from(CoreError::Invalid(error.to_string()))})
            }
        };
        output.send(response)?;
    }
    Ok(())
}

fn execute(core: &Core, request: HeadlessRequest, output: &Output) -> Result<Value, CoreError> {
    match request {
        HeadlessRequest::Core(request) => Ok(core.handle(request)?.to_result_value()?),
        HeadlessRequest::Transport(TransportRequest::AttachSession { session_id }) => {
            let output = output.clone();
            let token = core.attach_session(
                session_id,
                Arc::new(move |event| {
                    output
                        .send(json!({"event":"session","sessionId":session_id,"data":event}))
                        .map_err(|_closed| ViewerGone)
                }),
            )?;
            Ok(json!(token))
        }
    }
}
