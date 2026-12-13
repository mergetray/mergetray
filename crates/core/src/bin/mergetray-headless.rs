//! A foreground engine with a local JSON-lines interface over stdio.

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use mergetray_core::actions::{Action, Actor};
use mergetray_core::error::{ApiError, CoreError};
use mergetray_core::ids::{SessionId, StreamId};
use mergetray_core::runtime::Runtime;
use mergetray_core::sessions::ViewerGone;
use mergetray_core::signals::AgentSignals;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{ChangeNotifier, Core, CoreDeps};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc as input_channel, oneshot, watch};

type Error = Box<dyn std::error::Error + Send + Sync>;

const USAGE: &str = "Usage: mergetray-headless --data-dir DIR\n       mergetray-headless --data-dir DIR hook <trigger id> --token <token> [key=value ...] [--body <json> | --body -]\n\nRuns in the foreground. Send JSON requests, one per stdin line.\nEOF, SIGINT or SIGTERM stops the engine. The hook command delivers to a\ntrigger of the engine running in DIR. See https://mergetray.com/docs/integrations/run-the-headless-engine/.";

#[derive(Deserialize)]
struct Request {
    id: u64,
    #[serde(flatten)]
    method: Method,
}

#[derive(Deserialize)]
#[serde(
    tag = "method",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Method {
    ListStreams,
    ListTriggers,
    StreamDetail { stream_id: StreamId },
    StreamSessions { stream_id: StreamId, limit: u32 },
    SessionDetail { session_id: SessionId },
    ActionLog { limit: u32 },
    Dispatch { action: Box<Action> },
    AttachSession { session_id: SessionId },
    DetachSession { session_id: SessionId, token: u64 },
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
    if first.as_deref() == Some(std::ffi::OsStr::new("--help")) {
        writeln!(io::stdout(), "{USAGE}")?;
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
    match rest.first().map(String::as_str) {
        None => {}
        Some("hook") => return hook(&directory, &rest),
        Some(_) => return Err(USAGE.into()),
    }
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
        .block_on(run(directory))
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

async fn run(directory: PathBuf) -> Result<(), Error> {
    // Install signal handling before starting any engine processes.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    mergetray_core::fs_security::ensure_private_dir(&directory)?;
    let directory = directory.canonicalize()?;
    let database = database(&directory);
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
    let mut deps = CoreDeps::system(ToolPaths::resolve(), directory.join("worktrees"));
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
    let notifications = output.clone();
    deps.on_change = Some(ChangeNotifier(Arc::new(move || {
        let _sent = notifications.send(json!({"event":"changed"}));
    })));
    let mut runtime = Runtime::start_in_data_dir(&database, deps, 0)?;
    if let Some(error) = runtime.webhook_error() {
        tracing::error!(%error, "could not open the HTTP trigger port");
    }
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
    output.send(json!({"event":"ready","database":database}))?;
    let mut active_request = None;
    let result = tokio::select! {
        result = serve(Arc::clone(runtime.core()), requests, output.clone(), &mut active_request) => result.map(|()| true),
        _ = interrupt.recv() => Ok(false),
        _ = terminate.recv() => Ok(false),
        _ = failure.changed() => Err(io::Error::other("Headless output closed or the client could not keep up.").into()),
    };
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
        let request = value.and_then(serde_json::from_value::<Request>);
        let response = match request {
            Ok(request) => {
                let core = Arc::clone(&core);
                let events = output.clone();
                let task = active_request.insert(tokio::task::spawn_blocking(move || {
                    execute(&core, request.method, &events)
                }));
                let result = task.await?;
                let _finished = active_request.take();
                match result {
                    Ok(result) => json!({"id": request.id, "result": result}),
                    Err(error) => json!({"id": request.id, "error": ApiError::from(error)}),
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

fn execute(core: &Core, method: Method, output: &Output) -> Result<Value, CoreError> {
    Ok(match method {
        Method::ListStreams => serde_json::to_value(core.list_streams()?)?,
        Method::ListTriggers => serde_json::to_value(core.list_triggers()?)?,
        Method::StreamDetail { stream_id } => serde_json::to_value(core.stream_detail(stream_id)?)?,
        Method::StreamSessions { stream_id, limit } => {
            serde_json::to_value(core.stream_sessions(stream_id, limit)?)?
        }
        Method::SessionDetail { session_id } => {
            serde_json::to_value(core.session_detail(session_id)?)?
        }
        Method::ActionLog { limit } => serde_json::to_value(core.action_log(limit)?)?,
        Method::Dispatch { action } => serde_json::to_value(core.dispatch(Actor::Human, *action)?)?,
        Method::AttachSession { session_id } => {
            let output = output.clone();
            let token = core.attach_session(
                session_id,
                Arc::new(move |event| {
                    output
                        .send(json!({"event":"session","sessionId":session_id,"data":event}))
                        .map_err(|_closed| ViewerGone)
                }),
            )?;
            json!(token)
        }
        Method::DetachSession { session_id, token } => {
            core.detach_session(session_id, token)?;
            Value::Null
        }
    })
}
