//! The canvas Design shows a page on, to pan and zoom around it.
//!
//! It's a page of its own with the previewed page in a frame. The interface
//! can't hold that frame (its policy forbids frames), so this serves the
//! canvas to the preview view from this Mac, over plain HTTP like the dev
//! servers it shows.
//!
//! Many sites refuse to be shown in a frame, their dev servers included. For
//! a page on this Mac that refuses, the canvas loads it through a local port
//! that passes everything along and changes only that rule, to allow the
//! canvas and nothing else. Other pages load directly.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

use mergetray_core::Core;
use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::design_tokens::ApprovedToken;
use mergetray_core::error::{ApiError, ApiErrorKind};
use mergetray_core::ids::SketchId;
use mergetray_core::ids::{SessionId, StreamId};
use mergetray_core::links::{OpenTarget, StreamTab};
use mergetray_core::page_styles::{StyleChange, StyleEdit, StyleRule, WrittenStyles};
use mergetray_core::sketches::{DraftOp, DraftProp};
use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager, Url};

use crate::commands::{ACTION_DISPATCHED, STREAM_FILES_CHANGED};

const PAGE: &str = include_str!("../canvas/canvas.html");
const EDITS: &str = include_str!("../canvas/edits.js");
const PAGES: &str = include_str!("../canvas/pages.js");
const PANELS: &str = include_str!("../canvas/panels.js");
const SYSTEM: &str = include_str!("../canvas/system.js");
const TOKENS: &str = include_str!("../canvas/tokens.js");
const PROPERTIES: &str = include_str!("../canvas/properties.js");
const BOARD: &str = include_str!("../canvas/board.js");
const SKETCHES: &str = include_str!("../canvas/sketches.js");
const TOOLBAR: &str = include_str!("../canvas/toolbar.js");
const EYEDROPPER: &str = include_str!("../canvas/eyedropper.js");
const PROPERTIES_STYLE: &str = include_str!("../canvas/properties.css");
const HELPER: &str = include_str!("../canvas/helper.js");
/// Where the helper has the canvas's port.
const CANVAS_PORT: &str = "{{canvas port}}";
/// Where the helper has the key that it signs its messages with and hands to
/// the canvas, which sends it with every request here. The page's own scripts
/// can post to the canvas from the same frame, and anything on this Mac can
/// reach this port, but neither can read the helper, so neither can send what
/// only a person working in the canvas should, such as styles to write. The
/// canvas page itself doesn't carry the key, since anyone here can read it.
const CANVAS_KEY: &str = "{{canvas key}}";

/// The key, new each time the app opens.
static KEY: LazyLock<String> = LazyLock::new(|| uuid::Uuid::new_v4().simple().to_string());

const TIMEOUT: Duration = Duration::from_secs(2);
/// A dev server may build a page the first time it's asked for.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);
/// Cookies and policies on this Mac can be long.
const MAX_HEAD: u64 = 256 * 1024;
/// One CSS rule and its changes.
const MAX_STYLES: u64 = 1024 * 1024;
/// A repository's design system, as its dev server describes it.
const MAX_LIBRARY: u64 = 4 * 1024 * 1024;

/// Says which pointer the canvas is showing (a CSS cursor name). The interface
/// lies under the canvas and gets the same mouse moves, so it has to show the
/// same one or the pointer flickers between the two.
const CURSOR_EVENT: &str = "preview-cursor";

/// The canvas's port, once something has asked for it.
static PORT: Mutex<Option<u16>> = Mutex::new(None);

/// The port the canvas is on, serving it from the first time it's needed
/// until the app quits.
#[tauri::command]
pub(crate) async fn preview_canvas_port(app: AppHandle) -> Result<u16, ApiError> {
    let mut port = PORT
        .lock()
        .map_err(|_poisoned| ApiError::internal("The canvas stopped unexpectedly."))?;
    if let Some(port) = *port {
        return Ok(port);
    }
    let styles = app.clone();
    let detecting = app.clone();
    let sketching = app.clone();
    let snapshotting = app.clone();
    let started = serve(
        move |cursor| {
            if let Err(error) = app.emit(CURSOR_EVENT, cursor) {
                tracing::debug!(%error, "could not pass on the canvas's cursor");
            }
        },
        move |asked| write_styles(&styles, asked),
        move |asked| detect_design_system(&detecting, asked),
        move |asked| sketch(&sketching, asked),
        move || snapshot(&snapshotting),
    )
    .map_err(|error| ApiError::internal(format!("The canvas couldn't start: {error}")))?;
    *port = Some(started);
    Ok(started)
}

/// The canvas view as it is on screen, as a PNG in base64 at the screen's own pixels, for
/// the eyedropper's loupe (eyedropper.js) to sample. `screencapture` reads the view's
/// rectangle: native snapshot APIs need `unsafe`, which this workspace forbids. macOS may ask
/// for Screen Recording the first time; a refusal comes back as the reason.
fn snapshot(app: &AppHandle) -> Result<String, ApiError> {
    use base64::Engine as _;
    let failed =
        |error: tauri::Error| ApiError::internal(format!("The canvas couldn't be read: {error}"));
    let view = app
        .get_webview(crate::preview_view::LABEL)
        .ok_or_else(|| ApiError::internal("The canvas isn't open."))?;
    let window = view.window();
    let scale = window.scale_factor().map_err(failed)?;
    let inside = window
        .inner_position()
        .map_err(failed)?
        .to_logical::<f64>(scale);
    let at = view.position().map_err(failed)?.to_logical::<f64>(scale);
    let size = view.size().map_err(failed)?.to_logical::<f64>(scale);
    let file =
        std::env::temp_dir().join(format!("mergetray-eyedropper-{}.png", std::process::id()));
    let region = format!(
        "-R{:.0},{:.0},{:.0},{:.0}",
        inside.x + at.x,
        inside.y + at.y,
        size.width,
        size.height
    );
    let output = mergetray_core::tools::process::Invocation::new(
        std::path::Path::new("/usr/sbin/screencapture"),
        "/usr/bin:/bin:/usr/sbin:/sbin",
    )
    .args(["-x", "-t", "png", &region])
    .arg(file.to_string_lossy())
    .timeout(Duration::from_secs(10))
    .output()
    .map_err(|error| ApiError::internal(format!("The screen couldn't be read: {error}")))?;
    let read = std::fs::read(&file);
    let _removed = std::fs::remove_file(&file);
    if !output.success {
        let said = output.stderr.trim().to_owned();
        return Err(ApiError::internal(if said.is_empty() {
            "The screen couldn't be read. MergeTray may need Screen Recording in System Settings → Privacy & Security.".to_owned()
        } else {
            format!("The screen couldn't be read: {said}")
        }));
    }
    let bytes =
        read.map_err(|error| ApiError::internal(format!("The screen couldn't be read: {error}")))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The script for every page of the preview view. It acts only in a frame of
/// this canvas: another site could frame a page too, to read or change it.
pub(crate) fn helper() -> Result<String, ApiError> {
    let port = PORT
        .lock()
        .map_err(|_poisoned| ApiError::internal("The canvas stopped unexpectedly."))?
        .ok_or_else(|| ApiError::internal("The canvas hasn't started."))?;
    Ok(helper_for(port))
}

fn helper_for(port: u16) -> String {
    HELPER
        .replace(CANVAS_PORT, &port.to_string())
        .replace(CANVAS_KEY, &KEY)
}

/// Style changes a person made in the canvas's inspector, for one CSS rule.
/// Without a rule, it asks for the ones made so far.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Styles {
    stream_id: StreamId,
    rule: Option<StyleRule>,
    #[serde(default)]
    changes: Vec<StyleChange>,
    written: Option<WrittenStyles>,
    /// The canvas's name for this write.
    turn: Option<String>,
    /// The write this one follows, when the canvas is closing and can't wait
    /// to hear what `written` is after it.
    after: Option<String>,
}

/// The latest writes. The canvas gives each a name.
struct Turns {
    latest: Mutex<VecDeque<(String, Progress)>>,
    ending: Condvar,
}

#[derive(Clone)]
enum Progress {
    Writing,
    /// How it left its rule, or nothing if it failed.
    Done(Option<WrittenStyles>),
}

static TURNS: Turns = Turns::new();

impl Turns {
    /// How many that are done to remember.
    const KEPT: usize = 64;

    const fn new() -> Self {
        Self {
            latest: Mutex::new(VecDeque::new()),
            ending: Condvar::new(),
        }
    }

    fn begin(&self, name: String) -> Turn<'_> {
        if let Ok(mut latest) = self.latest.lock() {
            if latest.len() >= Self::KEPT {
                let done = latest
                    .iter()
                    .position(|(_, progress)| matches!(progress, Progress::Done(_)));
                let _oldest = done.and_then(|at| latest.remove(at));
            }
            latest.push_back((name.clone(), Progress::Writing));
        }
        self.ending.notify_all();
        Turn {
            turns: self,
            name,
            styles: None,
        }
    }

    fn progress(latest: &VecDeque<(String, Progress)>, turn: &str) -> Option<Progress> {
        latest
            .iter()
            .rfind(|(name, _)| name == turn)
            .map(|(_, progress)| progress.clone())
    }

    /// What `turn` wrote, once it's done, however long that takes, or nothing
    /// if it failed. It was sent first but can get here later, so it has until
    /// `arrival` to begin.
    fn wait_for(&self, turn: &str, arrival: Duration) -> Option<WrittenStyles> {
        let (latest, _timeout) = self
            .ending
            .wait_timeout_while(self.latest.lock().ok()?, arrival, |latest| {
                Self::progress(latest, turn).is_none()
            })
            .ok()?;
        let latest = self
            .ending
            .wait_while(latest, |latest| {
                matches!(Self::progress(latest, turn), Some(Progress::Writing))
            })
            .ok()?;
        match Self::progress(&latest, turn)? {
            Progress::Done(styles) => styles,
            Progress::Writing => None,
        }
    }
}

/// A write on its way. However it stops, the one that follows it can go on.
struct Turn<'a> {
    turns: &'a Turns,
    name: String,
    styles: Option<WrittenStyles>,
}

impl Turn<'_> {
    fn end(mut self, styles: WrittenStyles) {
        self.styles = Some(styles);
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if let Ok(mut latest) = self.turns.latest.lock()
            && let Some((_, progress)) = latest.iter_mut().rfind(|(name, _)| *name == self.name)
        {
            *progress = Progress::Done(self.styles.take());
        }
        self.turns.ending.notify_all();
    }
}

/// Writes them to the stream's worktree. The canvas is part of the interface,
/// so the person is the actor, as for anything else done there.
fn write_styles(app: &AppHandle, asked: &[u8]) -> Result<String, ApiError> {
    let asked: Styles = serde_json::from_slice(asked).map_err(|error| ApiError {
        kind: ApiErrorKind::Invalid,
        ..ApiError::internal(format!(
            "The canvas sent styles that can't be read: {error}"
        ))
    })?;
    let stream_id = asked.stream_id;
    let Some(rule) = asked.rule else {
        let edits = app.state::<Arc<Core>>().page_style_edits(stream_id)?;
        return serde_json::to_string(&edits)
            .map_err(|error| ApiError::internal(error.to_string()));
    };
    let edit = in_turn(&TURNS, asked.turn, asked.after, asked.written, |written| {
        let edit = edit_styles(
            &app.state::<Arc<Core>>(),
            Action::EditPageStyles {
                stream_id,
                rule,
                changes: asked.changes,
                written,
            },
        );
        if let Err(error) = app.emit(ACTION_DISPATCHED, ()) {
            tracing::warn!(%error, "could not report a dispatched action");
        }
        edit
    })?;
    if let Err(error) = app.emit(STREAM_FILES_CHANGED, stream_id) {
        tracing::warn!(%error, "could not report updated stream files");
    }
    serde_json::to_string(&edit).map_err(|error| ApiError::internal(error.to_string()))
}

/// The canvas's design-system section, for the stream it shows: what the
/// checkout has (no agent), the agent its button starts, which describes the
/// components it has or writes a starter set, how that agent is getting on,
/// and its session, to open in the window.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DesignAsk {
    stream_id: StreamId,
    /// Required: some asks only read, others start an agent, so a body
    /// without one is refused rather than taken as an agent start.
    ask: DesignWork,
    /// The session to open, for `open`.
    #[serde(default)]
    session_id: Option<SessionId>,
    /// The file to open in Code, for `open`, from the repository's root.
    #[serde(default)]
    file: Option<String>,
    /// The page's route, for `source`.
    #[serde(default)]
    route: Option<String>,
    /// Workspace packages to include, for `describe`.
    #[serde(default)]
    packages: Vec<String>,
    /// The tokens the person approved, for `add_tokens`.
    #[serde(default)]
    tokens: Vec<ApprovedToken>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DesignWork {
    Sniff,
    Describe,
    Create,
    Progress,
    Source,
    Open,
    /// The checkout's design tokens and their analysis.
    Tokens,
    /// Start the agent that adds the approved tokens.
    AddTokens,
}

fn detect_design_system(app: &AppHandle, asked: &[u8]) -> Result<String, ApiError> {
    let asked: DesignAsk = serde_json::from_slice(asked).map_err(|error| ApiError {
        kind: ApiErrorKind::Invalid,
        ..ApiError::internal(format!(
            "The canvas sent a request that can't be read: {error}"
        ))
    })?;
    let core = app.state::<Arc<Core>>();
    let action = match asked.ask {
        DesignWork::Sniff => {
            let found = core.design_sniff(asked.stream_id)?;
            return serde_json::to_string(&found)
                .map_err(|error| ApiError::internal(error.to_string()));
        }
        DesignWork::Tokens => {
            let found = core.design_tokens(asked.stream_id)?;
            return serde_json::to_string(&found)
                .map_err(|error| ApiError::internal(error.to_string()));
        }
        DesignWork::AddTokens => Action::AddDesignTokens {
            stream_id: asked.stream_id,
            provider: None,
            tokens: asked.tokens,
        },
        DesignWork::Progress => {
            let progress = core.design_progress(asked.stream_id)?;
            return serde_json::to_string(&progress)
                .map_err(|error| ApiError::internal(error.to_string()));
        }
        DesignWork::Source => {
            let route = asked
                .route
                .ok_or_else(|| ApiError::internal("No route to look up."))?;
            let source = core.page_source(asked.stream_id, &route)?;
            return serde_json::to_string(&source)
                .map_err(|error| ApiError::internal(error.to_string()));
        }
        DesignWork::Open => {
            // A file opens in Code; otherwise the session in Sessions.
            let target = match (asked.file, asked.session_id) {
                (Some(file), _) => OpenTarget::Stream {
                    stream_id: asked.stream_id,
                    tab: Some(StreamTab::Code),
                    session_id: None,
                    file: Some(file),
                },
                (None, Some(session_id)) => OpenTarget::Stream {
                    stream_id: asked.stream_id,
                    tab: None,
                    session_id: Some(session_id),
                    file: None,
                },
                (None, None) => return Err(ApiError::internal("Nothing to open.")),
            };
            let _opened = core.open_target(&target)?;
            return Ok(String::new());
        }
        DesignWork::Describe => Action::DetectDesignSystem {
            stream_id: asked.stream_id,
            provider: None,
            packages: asked.packages,
        },
        DesignWork::Create => Action::CreateDesignSystem {
            stream_id: asked.stream_id,
            provider: None,
        },
    };
    let outcome = core.dispatch(Actor::Human, action);
    if let Err(error) = app.emit(ACTION_DISPATCHED, ()) {
        tracing::warn!(%error, "could not report a dispatched action");
    }
    let ActionOutcome::SessionStarted { session, .. } = outcome? else {
        return Err(ApiError::internal("No agent session started."));
    };
    Ok(serde_json::json!({ "sessionId": session.id }).to_string())
}

/// What the canvas asks of a stream's sketches: to list them, read one's
/// board, or change them. Every change is the person's.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SketchAsk {
    stream_id: StreamId,
    ask: SketchWork,
    #[serde(default)]
    sketch_id: Option<SketchId>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sketch_ids: Vec<SketchId>,
    #[serde(default)]
    ops: Vec<DraftOp>,
    #[serde(default)]
    redo: bool,
    #[serde(default)]
    node: Option<String>,
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    props: Vec<DraftProp>,
    /// The layers to copy, for `copy`.
    #[serde(default)]
    nodes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SketchWork {
    List,
    Board,
    Copy,
    Stamp,
    Create,
    Rename,
    Reorder,
    Delete,
    Open,
    Edit,
    Undo,
    Convert,
}

fn sketch(app: &AppHandle, asked: &[u8]) -> Result<String, ApiError> {
    let asked: SketchAsk = serde_json::from_slice(asked).map_err(|error| ApiError {
        kind: ApiErrorKind::Invalid,
        ..ApiError::internal(format!(
            "The canvas sent a sketch request that can't be read: {error}"
        ))
    })?;
    let core = app.state::<Arc<Core>>();
    let stream_id = asked.stream_id;
    let sketch_id = || {
        asked
            .sketch_id
            .ok_or_else(|| ApiError::internal("No sketch given."))
    };
    let json = |value: serde_json::Result<String>| {
        value.map_err(|error| ApiError::internal(error.to_string()))
    };
    let action = match asked.ask {
        SketchWork::List => return json(serde_json::to_string(&core.sketches(stream_id)?)),
        SketchWork::Board => {
            return json(serde_json::to_string(
                &core.sketch_board(stream_id, sketch_id()?)?,
            ));
        }
        SketchWork::Copy => {
            return json(serde_json::to_string(&core.draft_layers(
                stream_id,
                sketch_id()?,
                &asked.nodes,
            )?));
        }
        SketchWork::Create => Action::CreateSketch {
            stream_id,
            name: asked.name.clone().unwrap_or_default(),
        },
        SketchWork::Rename => Action::RenameSketch {
            stream_id,
            sketch_id: sketch_id()?,
            name: asked.name.clone().unwrap_or_default(),
        },
        SketchWork::Reorder => Action::ReorderSketches {
            stream_id,
            sketch_ids: asked.sketch_ids.clone(),
        },
        SketchWork::Delete => Action::DeleteSketch {
            stream_id,
            sketch_id: sketch_id()?,
        },
        SketchWork::Open => Action::OpenSketch {
            stream_id,
            sketch_id: sketch_id()?,
        },
        SketchWork::Edit => Action::EditDraft {
            stream_id,
            sketch_id: sketch_id()?,
            ops: asked.ops.clone(),
        },
        SketchWork::Stamp => Action::StampDraftIds {
            stream_id,
            sketch_id: sketch_id()?,
        },
        SketchWork::Undo => Action::UndoDraft {
            stream_id,
            sketch_id: sketch_id()?,
            redo: asked.redo,
        },
        SketchWork::Convert => Action::ConvertDraft {
            stream_id,
            sketch_id: sketch_id()?,
            node: asked.node.clone().unwrap_or_default(),
            name: asked.name.clone().unwrap_or_default(),
            folder: asked.folder.clone().unwrap_or_default(),
            props: asked.props.clone(),
        },
    };
    let outcome = core.dispatch(Actor::Human, action);
    if let Err(error) = app.emit(ACTION_DISPATCHED, ()) {
        tracing::warn!(%error, "could not report a dispatched action");
    }
    let outcome = outcome?;
    if let Err(error) = app.emit(STREAM_FILES_CHANGED, stream_id) {
        tracing::warn!(%error, "could not report updated stream files");
    }
    json(serde_json::to_string(&outcome))
}

fn edit_styles(core: &Core, action: Action) -> Result<StyleEdit, ApiError> {
    let ActionOutcome::PageStylesEdited { edit, .. } = core.dispatch(Actor::Human, action)? else {
        return Err(ApiError::internal("The styles weren't written."));
    };
    Ok(edit)
}

/// Makes the write called `turn`, on top of the one it follows, if any, or
/// else of `written`.
fn in_turn(
    turns: &Turns,
    turn: Option<String>,
    after: Option<String>,
    written: Option<WrittenStyles>,
    write: impl FnOnce(Option<WrittenStyles>) -> Result<StyleEdit, ApiError>,
) -> Result<StyleEdit, ApiError> {
    let turn = turn.map(|turn| turns.begin(turn));
    let written = after
        .and_then(|after| turns.wait_for(&after, TIMEOUT))
        .or(written);
    let edit = write(written)?;
    if let Some(turn) = turn {
        turn.end(edit.styles.clone());
    }
    Ok(edit)
}

/// Listens on a free local port, answering each connection on its own thread:
/// browsers open spare connections and leave them idle, so one must not hold
/// up the next.
fn listen(
    answer: impl Fn(TcpStream, u16) -> std::io::Result<()> + Clone + Send + 'static,
) -> std::io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let _thread = std::thread::Builder::new()
        .name("preview-canvas".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let answer = answer.clone();
                let answering = std::thread::Builder::new()
                    .name("preview-canvas-page".to_owned())
                    .spawn(move || {
                        if let Err(error) = answer(stream, port) {
                            tracing::debug!(%error, "canvas request ended early");
                        }
                    });
                if let Err(error) = answering {
                    tracing::warn!(%error, "could not answer a canvas request");
                }
            }
        })?;
    Ok(port)
}

fn serve(
    on_cursor: impl Fn(&str) + Clone + Send + 'static,
    on_styles: impl Fn(&[u8]) -> Result<String, ApiError> + Clone + Send + 'static,
    on_detect: impl Fn(&[u8]) -> Result<String, ApiError> + Clone + Send + 'static,
    on_sketch: impl Fn(&[u8]) -> Result<String, ApiError> + Clone + Send + 'static,
    on_snapshot: impl Fn() -> Result<String, ApiError> + Clone + Send + 'static,
) -> std::io::Result<u16> {
    let passing = Arc::new(Mutex::new(HashMap::new()));
    listen(move |stream, port| {
        answer(
            stream,
            port,
            &passing,
            &Handlers {
                cursor: &on_cursor,
                styles: &on_styles,
                detect: &on_detect,
                sketch: &on_sketch,
                snapshot: &on_snapshot,
            },
        )
    })
}

/// A handler's answer: what it made, or why it couldn't.
fn reply(done: Result<String, ApiError>) -> (&'static str, String) {
    match done {
        Ok(made) => ("200 OK", made),
        Err(error) => ("422 Unprocessable Content", error.message),
    }
}

/// What the canvas server does for each kind of ask.
struct Handlers<'a, C, S, D, K, P> {
    cursor: &'a C,
    styles: &'a S,
    detect: &'a D,
    sketch: &'a K,
    snapshot: &'a P,
}

/// The ports passing a page along, by the page's host name and port.
type Passing = Mutex<HashMap<(String, u16), u16>>;

/// The `Content-Type` of what the canvas server answers at `path`.
fn content_type(path: &str) -> &'static str {
    match path {
        "/edits.js" | "/pages.js" | "/panels.js" | "/system.js" | "/tokens.js"
        | "/properties.js" | "/board.js" | "/sketches.js" | "/toolbar.js" | "/eyedropper.js" => {
            "text/javascript"
        }
        "/properties.css" => "text/css",
        _ if path.starts_with("/library?") => "application/json",
        _ => "text/html",
    }
}

fn answer<C, S, D, K, P>(
    mut stream: TcpStream,
    canvas: u16,
    passing: &Passing,
    handlers: &Handlers<'_, C, S, D, K, P>,
) -> std::io::Result<()>
where
    C: Fn(&str),
    S: Fn(&[u8]) -> Result<String, ApiError>,
    D: Fn(&[u8]) -> Result<String, ApiError>,
    K: Fn(&[u8]) -> Result<String, ApiError>,
    P: Fn() -> Result<String, ApiError>,
{
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut reader = BufReader::new(Read::by_ref(&mut stream));
    let head = read_head(&mut reader)?;
    let request = head
        .first()
        .map_or_default(|line| String::from_utf8_lossy(line).into_owned());
    let path = request
        .strip_prefix("GET ")
        .and_then(|rest| rest.split(' ').next())
        .unwrap_or_default();
    // Another site can't send these headers here without asking first, and
    // nothing here says yes. Only the canvas knows the key.
    let keyed = head
        .iter()
        .find_map(|line| header(line, "x-canvas-key"))
        .is_some_and(|key| key == *KEY);
    let asked = head
        .iter()
        .find_map(|line| header(line, "x-canvas"))
        .filter(|_| keyed);
    let mut sent = Vec::new();
    let styles = request.starts_with("POST /styles ") && asked.is_some();
    let detect = request.starts_with("POST /design-system ") && asked.is_some();
    let sketching = request.starts_with("POST /sketches ") && asked.is_some();
    // The eyedropper's snapshot of the canvas as it is on screen: the canvas's alone to ask for.
    let snapshotting = request.starts_with("POST /snapshot ") && asked.is_some();
    if styles || detect || sketching {
        let length = head
            .iter()
            .find_map(|line| header(line, "content-length"))
            .and_then(|length| length.parse::<u64>().ok())
            .unwrap_or_default();
        let _read = reader.take(length.min(MAX_STYLES)).read_to_end(&mut sent)?;
    }
    let (status, body) = if styles {
        reply((handlers.styles)(&sent))
    } else if detect {
        reply((handlers.detect)(&sent))
    } else if sketching {
        reply((handlers.sketch)(&sent))
    } else if snapshotting {
        reply((handlers.snapshot)())
    } else if path == "/" {
        ("200 OK", PAGE.to_owned())
    } else if path == "/edits.js" {
        ("200 OK", EDITS.to_owned())
    } else if path == "/pages.js" {
        ("200 OK", PAGES.to_owned())
    } else if path == "/panels.js" {
        ("200 OK", PANELS.to_owned())
    } else if path == "/system.js" {
        ("200 OK", SYSTEM.to_owned())
    } else if path == "/tokens.js" {
        ("200 OK", TOKENS.to_owned())
    } else if path == "/properties.js" {
        ("200 OK", PROPERTIES.to_owned())
    } else if path == "/board.js" {
        ("200 OK", BOARD.to_owned())
    } else if path == "/sketches.js" {
        ("200 OK", SKETCHES.to_owned())
    } else if path == "/toolbar.js" {
        ("200 OK", TOOLBAR.to_owned())
    } else if path == "/eyedropper.js" {
        ("200 OK", EYEDROPPER.to_owned())
    } else if path == "/properties.css" {
        ("200 OK", PROPERTIES_STYLE.to_owned())
    } else if path.starts_with("/open?") && asked.is_some() {
        match way_in(path, asked.as_deref() == Some("refused"), canvas, passing) {
            Ok(port) => ("200 OK", port.map_or_default(|port| port.to_string())),
            // Nothing is listening. A server that's starting will be, so the
            // canvas asks again for a while.
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                ("503 Service Unavailable", error.to_string())
            }
            Err(error) => ("502 Bad Gateway", error.to_string()),
        }
    } else if path.starts_with("/library?") && asked.is_some() {
        match library_of(path) {
            Ok(Some(library)) => ("200 OK", library),
            Ok(None) => ("404 Not Found", String::new()),
            Err(error) => ("502 Bad Gateway", error.to_string()),
        }
    } else if let Some(cursor) = path.strip_prefix("/cursor?").filter(|name| is_cursor(name))
        && asked.is_some()
    {
        (handlers.cursor)(cursor);
        ("200 OK", String::new())
    } else {
        ("404 Not Found", String::new())
    };
    let kind = content_type(path);
    let length = body.len();
    stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {length}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: frame-ancestors 'none'\r\nConnection: close\r\n\r\n{body}"
        )
        .as_bytes(),
    )
}

/// Whether this could be a CSS cursor's name, such as `zoom-in`.
fn is_cursor(name: &str) -> bool {
    (1..=20).contains(&name.len())
        && name
            .bytes()
            .all(|letter| letter.is_ascii_lowercase() || letter == b'-')
}

/// The port to load a page through, or `None` to load it directly: it allows
/// being framed, or it isn't a plain HTTP page on this Mac. `refused` means
/// the canvas already tried and the page wouldn't load.
/// The plain HTTP page on this Mac that `path` asks about in its `page`
/// parameter, with its host and port.
fn local_page(path: &str) -> Option<(Url, String, u16)> {
    let page = Url::parse("http://localhost")
        .and_then(|base| base.join(path))
        .ok()
        .and_then(|asked| {
            let (_, page) = asked.query_pairs().find(|(name, _)| name == "page")?;
            Url::parse(&page).ok()
        })
        .filter(|page| page.scheme() == "http")?;
    let host = page.host_str()?.to_owned();
    let port = page.port_or_known_default()?;
    if host != "localhost" && host != "127.0.0.1" && !host.ends_with(".localhost") {
        return None;
    }
    Some((page, host, port))
}

/// Where a repository's dev server describes its design system: its
/// components, their examples and their props (see `.mergetray/` in the repo).
const LIBRARY_PATH: &str = "/mergetray/library.json";

/// The design system the page's dev server describes, or `None` when it has
/// none (the repo has no `.mergetray/`) or the page isn't on this Mac.
fn library_of(path: &str) -> std::io::Result<Option<String>> {
    let Some((_, host, port)) = local_page(path) else {
        return Ok(None);
    };
    let mut server = connect(&host, port)?;
    server.set_read_timeout(Some(PAGE_TIMEOUT))?;
    server.set_write_timeout(Some(TIMEOUT))?;
    // HTTP/1.0, so the answer comes whole rather than in chunks.
    server.write_all(
        format!(
            "GET {LIBRARY_PATH} HTTP/1.0\r\nHost: {host}:{port}\r\nAccept: application/json\r\n\r\n"
        )
        .as_bytes(),
    )?;
    let mut reader = BufReader::new(server);
    let head = read_head(&mut reader)?;
    let found = head
        .first()
        .is_some_and(|status| String::from_utf8_lossy(status).split(' ').nth(1) == Some("200"));
    if !found {
        return Ok(None);
    }
    let mut body = Vec::new();
    let _read = reader.take(MAX_LIBRARY).read_to_end(&mut body)?;
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

fn way_in(
    path: &str,
    refused: bool,
    canvas: u16,
    passing: &Passing,
) -> std::io::Result<Option<u16>> {
    let Some((page, host, port)) = local_page(path) else {
        return Ok(None);
    };
    let host = host.as_str();
    if !refused && !refuses_framing(&page, host, port)? {
        return Ok(None);
    }
    let mut passing = passing
        .lock()
        .map_err(|_poisoned| std::io::Error::other("The canvas stopped unexpectedly."))?;
    let key = (host.to_owned(), port);
    if let Some(through) = passing.get(&key) {
        return Ok(Some(*through));
    }
    let name = host.to_owned();
    let through = listen(move |stream, through| pass(&stream, &name, port, through, canvas))?;
    let _previous = passing.insert(key, through);
    Ok(Some(through))
}

/// Connects to a server on this Mac. `app.localhost` is this Mac to a browser
/// but has no address of its own here.
fn connect(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let host = if host == "127.0.0.1" {
        host
    } else {
        "localhost"
    };
    TcpStream::connect((host, port))
}

fn refuses_framing(page: &Url, host: &str, port: u16) -> std::io::Result<bool> {
    let mut server = connect(host, port)?;
    server.set_read_timeout(Some(PAGE_TIMEOUT))?;
    server.set_write_timeout(Some(TIMEOUT))?;
    let path = match page.query() {
        Some(query) => format!("{}?{query}", page.path()),
        None => page.path().to_owned(),
    };
    server.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nAccept: text/html\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )?;
    let head = read_head(&mut BufReader::new(server))?;
    Ok(head.iter().any(|line| {
        header(line, "x-frame-options").is_some()
            || header(line, "content-security-policy")
                .is_some_and(|policy| policy.to_ascii_lowercase().contains("frame-ancestors"))
    }))
}

/// Passes one request to the page's server and its answer back.
fn pass(
    client: &TcpStream,
    host: &str,
    port: u16,
    through: u16,
    canvas: u16,
) -> std::io::Result<()> {
    client.set_read_timeout(Some(PAGE_TIMEOUT))?;
    let mut from_client = BufReader::new(client.try_clone()?);
    let request = read_head(&mut from_client)?;
    if request.is_empty() {
        return Ok(()); // a spare connection, never used
    }
    client.set_read_timeout(None)?;
    let server = connect(host, port)?;
    let upgrade = request.iter().any(|line| header(line, "upgrade").is_some());
    let mut head = Vec::new();
    for line in &request {
        let closing = header(line, "connection").is_some() && !upgrade;
        if line == b"\r\n" && !upgrade {
            // One request per connection, so every answer's head is seen.
            head.extend_from_slice(b"Connection: close\r\n");
        }
        if !closing {
            head.extend_from_slice(line);
        }
    }
    let mut to_server = server.try_clone()?;
    to_server.write_all(&head)?;
    let _sending = std::thread::Builder::new()
        .name("preview-canvas-send".to_owned())
        .spawn(move || {
            let _sent = std::io::copy(&mut from_client, &mut to_server);
            // The browser left; end a stream the server is still sending.
            let _closed = to_server.shutdown(Shutdown::Both);
        })?;
    let answered = pass_answer(&server, client, host, port, through, canvas);
    let _closed = client.shutdown(Shutdown::Both);
    answered
}

fn pass_answer(
    server: &TcpStream,
    mut client: &TcpStream,
    host: &str,
    port: u16,
    through: u16,
    canvas: u16,
) -> std::io::Result<()> {
    let mut from_server = BufReader::new(server);
    loop {
        let head = read_head(&mut from_server)?;
        client.write_all(&head_for_canvas(&head, host, port, through, canvas))?;
        // Early hints and the like come before the real answer.
        let early = head.first().is_some_and(|line| {
            line.starts_with(b"HTTP/1.1 1") && !line.starts_with(b"HTTP/1.1 101")
        });
        if !early {
            break;
        }
    }
    let _passed = std::io::copy(&mut from_server, &mut client)?;
    Ok(())
}

/// The head of an answer, allowing the canvas, and only it, to frame the page.
fn head_for_canvas(head: &[Vec<u8>], host: &str, port: u16, through: u16, canvas: u16) -> Vec<u8> {
    let mut passed = Vec::new();
    for line in head {
        if line == b"\r\n" {
            passed.extend_from_slice(
                format!("Content-Security-Policy: frame-ancestors http://{host}:{canvas}\r\n")
                    .as_bytes(),
            );
        }
        if header(line, "x-frame-options").is_some() {
            continue;
        }
        if let Some(policies) = header(line, "content-security-policy") {
            let kept = without_frame_ancestors(&policies);
            if !kept.is_empty() {
                passed.extend_from_slice(format!("Content-Security-Policy: {kept}\r\n").as_bytes());
            }
            continue;
        }
        let own = format!("http://{host}:{port}");
        if let Some(rest) = header(line, "location")
            .as_deref()
            .and_then(|location| location.strip_prefix(&own))
            .filter(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
        {
            passed.extend_from_slice(
                format!("Location: http://{host}:{through}{rest}\r\n").as_bytes(),
            );
            continue;
        }
        passed.extend_from_slice(line);
    }
    passed
}

fn without_frame_ancestors(policies: &str) -> String {
    policies
        .split(',')
        .map(|policy| {
            policy
                .split(';')
                .map(str::trim)
                .filter(|rule| {
                    !rule.is_empty()
                        && !rule
                            .split_whitespace()
                            .next()
                            .is_some_and(|name| name.eq_ignore_ascii_case("frame-ancestors"))
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .filter(|policy| !policy.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The value of a header line, when it's the one called `name`.
fn header(line: &[u8], name: &str) -> Option<String> {
    let line = String::from_utf8_lossy(line);
    let (found, value) = line.split_once(':')?;
    found
        .eq_ignore_ascii_case(name)
        .then(|| value.trim().to_owned())
}

/// Reads up to and including the blank line that ends a request's or answer's
/// head, one entry per line. Empty when the connection closes unused.
fn read_head(from: &mut impl BufRead) -> std::io::Result<Vec<Vec<u8>>> {
    let mut from = from.take(MAX_HEAD);
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        if from.read_until(b'\n', &mut line)? == 0 {
            if lines.is_empty() {
                return Ok(lines);
            }
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let last = line == b"\r\n";
        lines.push(line);
        if last {
            return Ok(lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use mergetray_core::CoreDeps;
    use mergetray_core::error::ApiError;
    use mergetray_core::page_styles::{StyleChange, StyleRule, WrittenStyles};
    use mergetray_core::tools::env::{PathSource, ToolPaths};

    use super::{
        Action, ActionOutcome, Actor, CANVAS_KEY, CANVAS_PORT, Core, DesignAsk, DesignWork, KEY,
        SketchAsk, SketchWork, StreamId, TIMEOUT, Turns, edit_styles, head_for_canvas, helper_for,
        in_turn, serve,
    };

    fn no_styles(_: &[u8]) -> Result<String, ApiError> {
        Err(ApiError::internal("nothing to write"))
    }

    fn no_snapshot() -> Result<String, ApiError> {
        Err(ApiError::internal("No snapshot here."))
    }

    fn no_detect(_: &[u8]) -> Result<String, ApiError> {
        Err(ApiError::internal("nothing to detect"))
    }

    fn get(port: u16, path: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
            .unwrap();
        let mut answer = String::new();
        let _read = stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn the_helper_knows_which_canvas_to_trust() {
        let script = helper_for(4821);
        assert!(script.contains("const CANVAS_PORT = \"4821\";"));
        assert!(!script.contains(CANVAS_PORT));
    }

    #[test]
    fn only_the_helper_and_the_canvas_share_the_key() {
        // A page's own scripts can post to the canvas too; only the helper,
        // run before them, knows the key the canvas checks.
        let script = helper_for(4821);
        assert!(!script.contains(CANVAS_KEY));
        let key = script
            .split_once("const KEY = \"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(key, _)| key.to_owned())
            .unwrap();
        assert!(key.len() >= 32, "{key}");
        // Anyone on this Mac can read the canvas page, so it doesn't carry
        // the key: the helper hands it to the canvas in the preview view.
        let port = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        let page = get(port, "/");
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
        assert!(!page.contains(&key), "{page}");
    }

    #[test]
    fn serves_the_canvas_and_nothing_else() {
        let port = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        // An idle connection, as browsers open, doesn't hold up the page.
        let _idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let page = get(port, "/");
        assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
        assert!(page.contains("name=\"mergetray-canvas\""));
        assert!(page.ends_with("</html>\n"));
        for (path, kind) in [
            ("/properties.js", "text/javascript"),
            ("/edits.js", "text/javascript"),
            ("/pages.js", "text/javascript"),
            ("/panels.js", "text/javascript"),
            ("/system.js", "text/javascript"),
            ("/tokens.js", "text/javascript"),
            ("/properties.css", "text/css"),
        ] {
            assert!(page.contains(path), "{path}");
            let file = get(port, path);
            assert!(file.starts_with("HTTP/1.1 200 OK\r\n"), "{file}");
            assert!(file.contains(&format!("Content-Type: {kind};")), "{file}");
        }
        assert!(get(port, "/etc/hosts").starts_with("HTTP/1.1 404 "));
    }

    /// A dev server that answers every request with `head` and then the
    /// request it got.
    fn dev_server(head: &'static str) -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let _thread = std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                while !request.ends_with("\r\n\r\n") {
                    if reader.read_line(&mut request).unwrap() == 0 {
                        break;
                    }
                }
                let _sent = stream.write_all(format!("{head}\r\n{request}").as_bytes());
            }
        });
        port
    }

    fn open(canvas: u16, page: u16, header: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
        let request = format!(
            "GET /open?page=http%3A%2F%2Flocalhost%3A{page}%2Fteam HTTP/1.1\r\nHost: localhost\r\n{header}\r\n"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _read = stream.read_to_string(&mut answer).unwrap();
        answer
    }

    /// What the canvas sends: that it's asking, and the key.
    fn asked(said: &str) -> String {
        format!("X-Canvas: {said}\r\nX-Canvas-Key: {}\r\n", *KEY)
    }

    #[test]
    fn the_canvas_reads_the_repos_design_system_from_its_dev_server() {
        let canvas = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        let library = |page: u16, header: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let request = format!(
                "GET /library?page=http%3A%2F%2Flocalhost%3A{page}%2Fteam HTTP/1.1\r\nHost: localhost\r\n{header}\r\n"
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap();
            answer
        };
        // The dev server echoes the request: the canvas asks for the library
        // at the page's own site, whatever page is open.
        let set_up = dev_server("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n");
        let answer = library(set_up, &asked("1"));
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(
            answer.contains("Content-Type: application/json"),
            "{answer}"
        );
        assert!(
            answer.contains("GET /mergetray/library.json HTTP/1.0\r\n"),
            "{answer}"
        );
        // A repo without `.mergetray/` has none.
        let not_set_up = dev_server("HTTP/1.0 404 Not Found\r\n");
        assert!(library(not_set_up, &asked("1")).starts_with("HTTP/1.1 404 "));
        // Only the canvas may ask.
        assert!(library(set_up, "").starts_with("HTTP/1.1 404 "));
        assert!(library(set_up, "X-Canvas: 1\r\n").starts_with("HTTP/1.1 404 "));
    }

    #[test]
    fn a_page_that_allows_framing_is_opened_directly() {
        let page = dev_server("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n");
        let answer = open(
            serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap(),
            page,
            &asked("1"),
        );
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
        assert!(answer.ends_with("\r\n\r\n"), "{answer}");
    }

    #[test]
    fn a_page_that_refuses_framing_is_passed_through_for_the_canvas_only() {
        let page = dev_server(
            "HTTP/1.1 200 OK\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors 'none'; object-src 'none'\r\n",
        );
        let canvas = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        let answer = open(canvas, page, &asked("1"));
        let through: u16 = answer.rsplit("\r\n").next().unwrap().parse().unwrap();
        let shown = get(through, "/team?x=1");
        assert!(!shown.contains("X-Frame-Options"), "{shown}");
        assert!(!shown.contains("'none'; object-src"), "{shown}");
        assert!(shown.contains("object-src 'none'"), "{shown}");
        assert!(
            shown.contains(&format!("frame-ancestors http://localhost:{canvas}\r\n")),
            "{shown}"
        );
        assert!(shown.contains("GET /team?x=1 HTTP/1.1\r\n"), "{shown}");
        // Asking again doesn't open another.
        assert_eq!(open(canvas, page, &asked("1")), answer);
    }

    #[test]
    fn a_page_the_canvas_found_refused_is_passed_through_without_asking_it() {
        // A redirect may not carry the rule that the page it leads to does.
        let page = dev_server("HTTP/1.1 302 Found\r\nLocation: /in\r\n");
        let canvas = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        assert!(open(canvas, page, &asked("1")).ends_with("\r\n\r\n"));
        let answer = open(canvas, page, &asked("refused"));
        let through: u16 = answer.rsplit("\r\n").next().unwrap().parse().unwrap();
        assert!(get(through, "/").contains("Location: /in\r\n"));
    }

    #[test]
    fn other_sites_cannot_ask_and_a_server_not_listening_yet_can_be_asked_again() {
        let page = dev_server("HTTP/1.1 200 OK\r\nX-Frame-Options: DENY\r\n");
        let canvas = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        assert!(open(canvas, page, "").starts_with("HTTP/1.1 404 "));
        // Nor can anything else on this Mac without the key.
        assert!(open(canvas, page, "X-Canvas: 1\r\n").starts_with("HTTP/1.1 404 "));
        assert!(
            open(canvas, page, "X-Canvas: 1\r\nX-Canvas-Key: guess\r\n")
                .starts_with("HTTP/1.1 404 ")
        );
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stopped = free.local_addr().unwrap().port();
        drop(free);
        assert!(open(canvas, stopped, &asked("1")).starts_with("HTTP/1.1 503 "));
        // One that hangs up partway through its answer is broken, not starting.
        let broken = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = broken.local_addr().unwrap().port();
        let _thread = std::thread::spawn(move || {
            for mut stream in broken.incoming().flatten() {
                let _sent = stream.write_all(b"HTTP/1.1 200");
            }
        });
        let answer = open(canvas, port, &asked("1"));
        assert!(answer.starts_with("HTTP/1.1 502 "), "{answer}");
    }

    #[test]
    fn a_redirect_to_the_page_itself_stays_on_the_canvas() {
        let head = |location: &str| {
            let lines = vec![
                b"HTTP/1.1 302 Found\r\n".to_vec(),
                format!("Location: {location}\r\n").into_bytes(),
                b"\r\n".to_vec(),
            ];
            String::from_utf8(head_for_canvas(&lines, "localhost", 3000, 5000, 4821)).unwrap()
        };
        assert!(
            head("http://localhost:3000/in?a=1")
                .contains("Location: http://localhost:5000/in?a=1\r\n")
        );
        assert!(head("/in").contains("Location: /in\r\n"));
        assert!(head("http://localhost:30001/").contains("Location: http://localhost:30001/\r\n"));
    }

    #[test]
    fn only_the_canvas_can_ask_to_detect_the_design_system() {
        let canvas = serve(
            |_| (),
            no_styles,
            |asked| match asked {
                br#"{"streamId":"s","ask":"describe"}"# => {
                    Ok(r#"{"sessionId":"started"}"#.to_owned())
                }
                _ => Err(ApiError::internal("The stream has no repository.")),
            },
            no_detect,
            no_snapshot,
        )
        .unwrap();
        let send = |header: &str, body: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let length = body.len();
            let request = format!(
                "POST /design-system HTTP/1.1\r\nHost: localhost\r\nContent-Length: {length}\r\n{header}\r\n{body}"
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap_or_default();
            answer
        };
        let body = r#"{"streamId":"s","ask":"describe"}"#;
        assert!(send("", body).starts_with("HTTP/1.1 404 "));
        assert!(send("X-Canvas: 1\r\n", body).starts_with("HTTP/1.1 404 "));
        let started = send(&asked("1"), body);
        assert!(started.starts_with("HTTP/1.1 200 OK\r\n"), "{started}");
        assert!(started.ends_with(r#"{"sessionId":"started"}"#), "{started}");
        // A refusal says why, as the core put it.
        let refused = send(&asked("1"), "{}");
        assert!(refused.starts_with("HTTP/1.1 422 "), "{refused}");
        assert!(
            refused.ends_with("The stream has no repository."),
            "{refused}"
        );
    }

    #[test]
    fn only_the_canvas_can_change_sketches() {
        let canvas = serve(
            |_| (),
            no_styles,
            no_detect,
            |asked| match asked {
                br#"{"ask":"list"}"# => Ok("[]".to_owned()),
                _ => Err(ApiError::internal("This sketch is another repository's.")),
            },
            no_snapshot,
        )
        .unwrap();
        let send = |header: &str, body: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let length = body.len();
            let request = format!(
                "POST /sketches HTTP/1.1\r\nHost: localhost\r\nContent-Length: {length}\r\n{header}\r\n{body}"
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap_or_default();
            answer
        };
        let body = r#"{"ask":"list"}"#;
        assert!(send("X-Canvas: 1\r\n", body).starts_with("HTTP/1.1 404 "));
        let listed = send(&asked("1"), body);
        assert!(listed.ends_with("[]"), "{listed}");
        let refused = send(&asked("1"), "{}");
        assert!(refused.starts_with("HTTP/1.1 422 "), "{refused}");
        let ask: SketchAsk = serde_json::from_str(
            r#"{"streamId":"01a2c110-906e-7627-9d3d-8c87627d2e81","ask":"edit","sketchId":"01a2c110-906e-7627-9d3d-8c87627d2e81","ops":[{"type":"place","node":"n1","x":1,"y":2}]}"#,
        )
        .unwrap();
        assert!(matches!(ask.ask, SketchWork::Edit));
        let copy: SketchAsk = serde_json::from_str(
            r#"{"streamId":"01a2c110-906e-7627-9d3d-8c87627d2e81","ask":"copy","sketchId":"01a2c110-906e-7627-9d3d-8c87627d2e81","nodes":["n1"]}"#,
        )
        .unwrap();
        assert!(matches!(copy.ask, SketchWork::Copy));
        assert_eq!(copy.nodes, ["n1"]);
        assert_eq!(ask.ops.len(), 1);
    }

    #[test]
    fn only_the_canvas_can_take_a_snapshot_for_the_eyedropper() {
        let canvas = serve(
            |_| (),
            no_styles,
            no_detect,
            no_detect,
            || Ok("iVBORw0KGgo=".to_owned()),
        )
        .unwrap();
        let send = |header: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let request = format!(
                "POST /snapshot HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n{header}\r\n"
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap_or_default();
            answer
        };
        // Another site, or anything without the key, gets nothing of the screen.
        assert!(send("X-Canvas: 1\r\n").starts_with("HTTP/1.1 404 "));
        assert!(send("").starts_with("HTTP/1.1 404 "));
        let taken = send(&asked("1"));
        assert!(taken.starts_with("HTTP/1.1 200 "), "{taken}");
        assert!(taken.ends_with("iVBORw0KGgo="), "{taken}");
        let failing = serve(|_| (), no_styles, no_detect, no_detect, no_snapshot).unwrap();
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, failing)).unwrap();
        let request = format!(
            "POST /snapshot HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n{}\r\n",
            asked("1")
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        let _read = stream.read_to_string(&mut answer).unwrap_or_default();
        // Why it couldn't, in so many words.
        assert!(
            answer.starts_with("HTTP/1.1 422 ") && answer.ends_with("No snapshot here."),
            "{answer}"
        );
    }

    #[test]
    fn a_design_system_ask_must_say_what_it_is() {
        // A real stream, so only `ask` decides: without it, nothing is taken
        // as an agent start.
        let stream = StreamId::generate();
        let without = format!(r#"{{"streamId":"{stream}"}}"#);
        let error = serde_json::from_slice::<DesignAsk>(without.as_bytes())
            .err()
            .map_or_default(|error| error.to_string());
        assert!(error.contains("missing field `ask`"), "{error}");
        let with = format!(r#"{{"streamId":"{stream}","ask":"progress"}}"#);
        let asked: DesignAsk = serde_json::from_slice(with.as_bytes()).unwrap();
        assert!(matches!(asked.ask, DesignWork::Progress));
    }

    #[test]
    fn the_canvas_asks_for_tokens_and_sends_the_approved_ones() {
        let stream = StreamId::generate();
        let read = format!(r#"{{"streamId":"{stream}","ask":"tokens"}}"#);
        let asked: DesignAsk = serde_json::from_slice(read.as_bytes()).unwrap();
        assert!(matches!(asked.ask, DesignWork::Tokens));
        let add = format!(
            r##"{{"streamId":"{stream}","ask":"add_tokens","tokens":[{{"name":"primary","category":"colour","kind":null,"light":"#2563eb","dark":"oklch(0.454 0.2 262)"}}]}}"##
        );
        let asked: DesignAsk = serde_json::from_slice(add.as_bytes()).unwrap();
        assert!(matches!(asked.ask, DesignWork::AddTokens));
        assert_eq!(asked.tokens.len(), 1);
        assert_eq!(asked.tokens[0].name, "primary");
    }

    #[test]
    fn only_the_canvas_can_send_styles() {
        let canvas = serve(
            |_| (),
            |styles| match styles {
                b"fine" => Ok("written".to_owned()),
                _ => Err(ApiError::internal("not written")),
            },
            no_detect,
            no_detect,
            no_snapshot,
        )
        .unwrap();
        let send = |header: &str, body: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let length = body.len();
            let request = format!(
                "POST /styles HTTP/1.1\r\nHost: localhost\r\nContent-Length: {length}\r\n{header}\r\n{body}"
            );
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap_or_default();
            answer
        };
        assert!(!send("", "fine").contains("written"));
        // The header alone isn't enough: anything on this Mac can send it.
        assert!(!send("X-Canvas: 1\r\n", "fine").contains("written"));
        let wrong = "X-Canvas: 1\r\nX-Canvas-Key: guess\r\n";
        assert!(!send(wrong, "fine").contains("written"));
        let written = send(&asked("1"), "fine");
        assert!(
            written.starts_with("HTTP/1.1 200 ") && written.ends_with("written"),
            "{written}"
        );
        let refused = send(&asked("1"), "other");
        assert!(
            refused.starts_with("HTTP/1.1 422 ") && refused.ends_with("not written"),
            "{refused}"
        );
    }

    #[test]
    fn a_write_can_follow_one_still_on_its_way() {
        let styles = |current: &str| WrittenStyles {
            original: "color: red;".to_owned(),
            current: current.to_owned(),
            head: None,
        };
        let turns = Turns::new();
        let short = Duration::from_millis(20);
        // One that never got here isn't waited for.
        assert_eq!(turns.wait_for("0", short), None);
        // One that did is, however long it takes.
        let slow = turns.begin("1".to_owned());
        std::thread::scope(|scope| {
            let next = scope.spawn(|| turns.wait_for("1", short));
            std::thread::sleep(short * 10);
            assert!(!next.is_finished());
            turns.begin("other".to_owned()).end(styles("color: green;"));
            slow.end(styles("color: blue;"));
            assert_eq!(next.join().unwrap(), Some(styles("color: blue;")));
        });
        // One that failed, or stopped halfway, changed nothing to follow.
        drop(turns.begin("2".to_owned()));
        assert_eq!(turns.wait_for("2", Duration::from_secs(3600)), None);
        // Old ones are let go, but not one still being written.
        let slow = turns.begin("3".to_owned());
        for turn in 4..200 {
            drop(turns.begin(turn.to_string()));
        }
        assert_eq!(turns.wait_for("1", short), None);
        slow.end(styles("color: red;"));
        assert_eq!(turns.wait_for("3", short), Some(styles("color: red;")));
    }

    /// Runs git away from the contributor's own settings.
    fn git(dir: &Path, args: &[&str]) {
        #[expect(
            clippy::disallowed_methods,
            reason = "Build git fixtures independently of the application wrapper"
        )]
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// A stream whose worktree has `css` in `style.css`: the core, the stream,
    /// and the file.
    fn site(root: &Path, css: &str) -> (Core, StreamId, PathBuf) {
        let (origin, clone) = (root.join("origin.git"), root.join("clone"));
        let url = "https://github.com/acme/site";
        let paths = (origin.to_str().unwrap(), clone.to_str().unwrap());
        git(root, &["init", "-q", "-b", "main", paths.1]);
        std::fs::write(clone.join("style.css"), css).unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "initial"]);
        git(root, &["clone", "-q", "--bare", paths.1, paths.0]);
        git(&clone, &["remote", "add", "origin", url]);
        let instead = format!("url.{}.insteadOf", paths.0);
        git(&clone, &["config", &instead, url]);
        git(&clone, &["fetch", "-q", "origin"]);

        let path = std::env::var("PATH").unwrap();
        let mut tools = ToolPaths::from_path_env(&path, PathSource::Fallback, None);
        tools.isolate_git_config();
        // Never the real ones.
        tools.gh = None;
        tools.codex = None;
        tools.claude = None;
        tools.pi = None;
        tools.agy = None;
        tools.tailscale = None;
        let mut deps = CoreDeps::system(tools, root.join("worktrees"));
        deps.codex_home = None;
        let core = Core::open_in_memory(deps).unwrap();
        let act = |action| core.dispatch(Actor::Human, action).unwrap();
        let ActionOutcome::RepositoryRegistered { repository } = act(Action::RegisterRepository {
            path: paths.1.to_owned(),
        }) else {
            panic!("expected a repository");
        };
        let ActionOutcome::StreamCreated { stream } = act(Action::CreateStream {
            title: "Site".to_owned(),
            intent: String::new(),
            repository_id: Some(repository.id),
            parent_id: None,
            source: None,
            kind: None,
            local_checkout: false,
        }) else {
            panic!("expected a stream");
        };
        let ActionOutcome::EnvironmentReady { environment, .. } = act(Action::EnsureEnvironment {
            stream_id: stream.id,
        }) else {
            panic!("expected a worktree");
        };
        let file = PathBuf::from(environment.path).join("style.css");
        (core, stream.id, file)
    }

    #[test]
    fn a_reset_sent_while_reloading_undoes_a_slow_save() {
        const CSS: &str = ".card {\n  color: red;\n}\n";
        let dir = tempfile::tempdir().unwrap();
        let (core, stream_id, file) = site(&dir.path().canonicalize().unwrap(), CSS);
        let write = |changes: Vec<StyleChange>, written| {
            let rule = StyleRule {
                sheet: "/style.css".to_owned(),
                path: vec![".card".to_owned()],
                index: 0,
                zero: Vec::new(),
            };
            let action = Action::EditPageStyles {
                stream_id,
                rule,
                changes,
                written,
            };
            edit_styles(&core, action)
        };
        let turns = Turns::new();
        let (begun, beginning) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let save = scope.spawn(|| {
                in_turn(&turns, Some("1".to_owned()), None, None, |written| {
                    begun.send(()).unwrap();
                    std::thread::sleep(TIMEOUT + Duration::from_millis(300));
                    let tan = StyleChange {
                        property: "color".to_owned(),
                        value: Some("tan".to_owned()),
                    };
                    let edit = write(vec![tan], written);
                    assert!(std::fs::read_to_string(&file).unwrap().contains("tan"));
                    edit
                })
            });
            beginning.recv().unwrap();
            // What the canvas sends as it goes: nothing left changed, and no
            // word yet of what the save wrote (see `properties.test.js`).
            let reset = in_turn(&turns, None, Some("1".to_owned()), None, |written| {
                write(Vec::new(), written)
            });
            let _reset = reset.unwrap();
            let _saved = save.join().unwrap().unwrap();
        });
        assert_eq!(std::fs::read_to_string(&file).unwrap(), CSS);
    }

    #[test]
    fn the_canvas_says_which_cursor_it_shows() {
        let (said, heard) = std::sync::mpsc::channel();
        let canvas = serve(
            move |cursor| said.send(cursor.to_owned()).unwrap(),
            no_styles,
            no_detect,
            no_detect,
            no_snapshot,
        )
        .unwrap();
        let say = |cursor: &str, header: &str| {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, canvas)).unwrap();
            let request =
                format!("GET /cursor?{cursor} HTTP/1.1\r\nHost: localhost\r\n{header}\r\n");
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            let _read = stream.read_to_string(&mut answer).unwrap();
            answer
        };
        assert!(say("grab", "").starts_with("HTTP/1.1 404 "));
        assert!(say("grab", "X-Canvas: 1\r\n").starts_with("HTTP/1.1 404 "));
        assert!(say("url(x)", &asked("1")).starts_with("HTTP/1.1 404 "));
        assert!(say("zoom-in", &asked("1")).starts_with("HTTP/1.1 200 "));
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), ["zoom-in"]);
    }
}
