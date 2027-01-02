//! Sketches: a repository's free design boards, drawn on in the Design canvas
//! before anything is a component.
//!
//! A sketch belongs to the repository. Its drafts live in MergeTray's data
//! folder (`sketches/<repository>/<sketch>/`), outside every worktree, so
//! retiring a stream can't lose them. The one stream that has a sketch open
//! gets a copy in its worktree (`.mergetray/drafts/<key>/`), which the app's
//! dev server renders through a route MergeTray writes. Both are kept out of
//! git through `.git/info/exclude`, so sketching never shows in a diff.
//! MergeTray's own writes go to both places; anyone else's (an agent's, an
//! editor's) are saved back between turns and before the worktree goes.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::db;
use crate::domain::{EnvironmentKind, EnvironmentState};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, RepositoryId, SketchId, StreamId};
use crate::service::Core;

/// A sketch, as Sketches lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Sketch {
    pub id: SketchId,
    pub repository_id: RepositoryId,
    /// Its folder's name, fixed when it was made.
    pub key: String,
    pub name: String,
    pub position: u32,
    pub made_in_stream_id: Option<StreamId>,
    /// The title of the stream it was made in.
    pub made_in: Option<String>,
    /// The stream whose worktree has it open, while that worktree is there.
    pub open_in_stream_id: Option<StreamId>,
    pub open_in: Option<String>,
    pub shared: bool,
}

/// What a layer in a draft is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DraftKind {
    Frame,
    Rect,
    Ellipse,
    Text,
    /// A component's instance, after Convert.
    Instance,
    /// An SVG line from one corner of its box to the other.
    Line,
    /// An SVG triangle filling its box.
    Polygon,
    /// An SVG five-pointed star filling its box.
    Star,
}

impl DraftKind {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Frame => "frame",
            Self::Rect => "rect",
            Self::Ellipse => "ellipse",
            Self::Text => "text",
            Self::Instance => "instance",
            Self::Line => "line",
            Self::Polygon => "polygon",
            Self::Star => "star",
        }
    }

    /// Drawn as SVG: what's inside draws the shape and isn't a layer.
    pub(crate) const fn is_shape(self) -> bool {
        matches!(self, Self::Line | Self::Polygon | Self::Star)
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "frame" => Self::Frame,
            "rect" => Self::Rect,
            "ellipse" => Self::Ellipse,
            "text" => Self::Text,
            "instance" => Self::Instance,
            "line" => Self::Line,
            "polygon" => Self::Polygon,
            "star" => Self::Star,
            _ => return None,
        })
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Frame => "Frame",
            Self::Rect => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Text => "Text",
            Self::Instance => "Instance",
            Self::Line => "Line",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
        }
    }
}

/// One element of a draft, for Layers and the inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DraftNode {
    pub id: String,
    pub name: String,
    pub kind: DraftKind,
    pub tag: String,
    /// Its class names, when they're plain text; `None` when they aren't.
    pub classes: Option<Vec<String>>,
    pub text: Option<String>,
    /// The component, for an instance.
    pub component: Option<String>,
    pub children: Vec<DraftNode>,
}

/// A draft: one top-level item on the board, at its place there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoardDraft {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub root: DraftNode,
}

/// An open sketch's board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SketchBoard {
    pub sketch: Sketch,
    /// Where the app's dev server shows it.
    pub route: String,
    /// Whether MergeTray could write the route: a Next.js App Router app.
    pub renderable: bool,
    /// Bottom of the stack first.
    pub drafts: Vec<BoardDraft>,
    /// Elements someone added without an id, until `StampDraftIds` gives them one.
    pub unstamped: u32,
    /// The board's own color behind the drafts: canvas chrome, not part of them.
    pub background: Option<String>,
}

/// One change the canvas makes to a sketch's drafts. Nodes are named by
/// their `data-mt-node`, or `$n` for the one the gesture's `n`th creating
/// op made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum DraftOp {
    /// A new top-level item on the board: its own draft.
    CreateDraft {
        kind: DraftKind,
        name: String,
        x: i32,
        y: i32,
        #[serde(default)]
        classes: Vec<String>,
        #[serde(default)]
        text: Option<String>,
    },
    /// A new element in a frame. In a free frame, at `x`, `y`.
    Insert {
        parent: String,
        #[serde(default)]
        index: Option<u32>,
        kind: DraftKind,
        name: String,
        #[serde(default)]
        classes: Vec<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
    },
    /// Adds classes, each replacing any of its own kind, and removes others.
    SetClasses {
        node: String,
        #[serde(default)]
        add: Vec<String>,
        #[serde(default)]
        remove: Vec<String>,
    },
    SetText {
        node: String,
        text: String,
    },
    /// Into a frame (at `x`, `y` in a free one; `index` among its layers,
    /// the first painting at the bottom), or with no parent onto the board at
    /// `x`, `y`, stacked at `index` among the board's layers when given.
    Move {
        node: String,
        #[serde(default)]
        parent: Option<String>,
        #[serde(default)]
        index: Option<u32>,
        x: i32,
        y: i32,
    },
    Delete {
        node: String,
    },
    Rename {
        node: String,
        name: String,
    },
    /// Copied layers, as their JSX (`draft_layers`), pasted with fresh ids:
    /// into a frame (at `x`, `y` in a free one, at `index` in an auto-layout
    /// one), or with no parent onto the board at `x`, `y`.
    Paste {
        #[serde(default)]
        parent: Option<String>,
        #[serde(default)]
        index: Option<u32>,
        x: i32,
        y: i32,
        source: String,
    },
    /// The color of the board behind the drafts, or none for the canvas's own.
    SetBackground {
        #[serde(default)]
        color: Option<String>,
    },
    /// Moves a draft on the board.
    Place {
        node: String,
        x: i32,
        y: i32,
    },
}

/// A text layer that becomes a prop when its frame becomes a component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DraftProp {
    pub node: String,
    pub name: String,
}

/// Where sketch folders go in a worktree, from its root.
pub(crate) const DRAFTS_DIR: &str = ".mergetray/drafts";
const BOARD_FILE: &str = "board.json";

struct Row {
    id: SketchId,
    repository_id: RepositoryId,
    key: String,
    name: String,
    position: u32,
    made_in_stream_id: Option<StreamId>,
    open_in_stream_id: Option<StreamId>,
    shared: bool,
}

const COLUMNS: &str =
    "id, repository_id, key, name, position, made_in_stream_id, open_in_stream_id, shared";

fn row(found: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: found.get(0)?,
        repository_id: found.get(1)?,
        key: found.get(2)?,
        name: found.get(3)?,
        position: found.get(4)?,
        made_in_stream_id: found.get(5)?,
        open_in_stream_id: found.get(6)?,
        shared: found.get(7)?,
    })
}

fn rows(conn: &Connection, repository_id: RepositoryId) -> Result<Vec<Row>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM sketches WHERE repository_id = ?1 ORDER BY position, created_at"
    ))?;
    let found = statement
        .query_map(params![repository_id], row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(found)
}

fn load(conn: &Connection, id: SketchId) -> Result<Row, CoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM sketches WHERE id = ?1"),
        params![id],
        row,
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Sketch", &id))
}

/// The stream's worktree, while it's active: where an open sketch's copy is.
fn active_checkout(conn: &Connection, stream_id: StreamId) -> Result<Option<PathBuf>, CoreError> {
    Ok(db::environment_for_stream(conn, stream_id)?
        .filter(|environment| {
            environment.state == EnvironmentState::Active
                && environment.kind != EnvironmentKind::Standalone
        })
        .map(|environment| PathBuf::from(environment.path)))
}

/// Whether an agent is working in the stream now, in any of its sessions.
fn agent_working(conn: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL AND state IN {})",
            db::SESSION_WORKING_STATES
        ),
        params![stream_id],
        |found| found.get(0),
    )?)
}

fn title(conn: &Connection, stream_id: Option<StreamId>) -> Result<Option<String>, CoreError> {
    let Some(stream_id) = stream_id else {
        return Ok(None);
    };
    Ok(db::load_stream(conn, stream_id)?.map(|stream| stream.title))
}

fn present(conn: &Connection, found: Row) -> Result<Sketch, CoreError> {
    // Open only while its copy is there: a worktree made again doesn't have it,
    // and opening the sketch restores it.
    let open_in_stream_id = match found.open_in_stream_id {
        Some(stream_id)
            if active_checkout(conn, stream_id)?
                .is_some_and(|root| root.join(DRAFTS_DIR).join(&found.key).is_dir()) =>
        {
            Some(stream_id)
        }
        Some(_) | None => None,
    };
    Ok(Sketch {
        made_in: title(conn, found.made_in_stream_id)?,
        open_in: title(conn, open_in_stream_id)?,
        id: found.id,
        repository_id: found.repository_id,
        key: found.key,
        name: found.name,
        position: found.position,
        made_in_stream_id: found.made_in_stream_id,
        open_in_stream_id,
        shared: found.shared,
    })
}

fn listed(conn: &Connection, repository_id: RepositoryId) -> Result<Vec<Sketch>, CoreError> {
    rows(conn, repository_id)?
        .into_iter()
        .map(|found| present(conn, found))
        .collect()
}

/// A folder name from a sketch's name.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for letter in name.chars().flat_map(char::to_lowercase) {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-').to_owned();
    if slug.is_empty() {
        "sketch".to_owned()
    } else {
        slug
    }
}

fn clean_name(name: &str) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("A sketch needs a name."));
    }
    Ok(name.chars().take(120).collect())
}

/// Every file in a folder, by its path from there. Symlinks are left out.
pub(crate) fn snapshot(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, CoreError> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() && !is_staged(&entry.file_name().to_string_lossy()) {
                let path = entry.path();
                let relative = path
                    .strip_prefix(dir)
                    .map_err(|_outside| CoreError::invalid("A sketch file is outside its folder."))?
                    .to_string_lossy()
                    .into_owned();
                let _previous = files.insert(relative, std::fs::read(&path)?);
            }
        }
    }
    Ok(files)
}

/// Refuses a symlink anywhere from `base` down to `path`: a repository can
/// hold one pointing out of the worktree, and a write would follow it.
pub(crate) fn no_links(base: &Path, path: &Path) -> Result<(), CoreError> {
    let below = path.strip_prefix(base).unwrap_or(path);
    let mut at = base.to_path_buf();
    for part in std::iter::once(None).chain(below.components().map(Some)) {
        if let Some(part) = part {
            at.push(part);
        }
        match std::fs::symlink_metadata(&at) {
            Ok(found) if found.file_type().is_symlink() => {
                return Err(CoreError::invalid(format!(
                    "{} is a symlink. Sketch files aren't written through one.",
                    at.display()
                )));
            }
            Ok(_) => {}
            // Nothing there, or a file where a folder will be: no link below it either.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// A file [`stage`] wrote and a failure left behind.
fn is_staged(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".mergetray")
}

/// Writes `contents` beside `target`, to be moved over it. The new file is
/// made fresh, so a symlink in its place is never followed.
fn stage(target: &Path, contents: &[u8]) -> Result<PathBuf, CoreError> {
    use std::io::Write as _;
    let name = target
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let staged = target.with_file_name(format!(
        ".{name}.{}.mergetray",
        uuid::Uuid::new_v4().simple()
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)
        .and_then(|mut file| file.write_all(contents).and_then(|()| file.sync_all()));
    if let Err(error) = written {
        let _removed = std::fs::remove_file(&staged);
        return Err(error.into());
    }
    Ok(staged)
}

/// Refuses to open a sketch where a converted instance's component isn't: the
/// stream that made it may not have committed it, and the route would break.
/// Checked before anything moves, on the sketch as it is now, naming what's missing.
fn components_travel(
    found: &Row,
    stream_id: StreamId,
    root: &Path,
    home: &Path,
    before_root: Option<&Path>,
) -> Result<(), CoreError> {
    let latest = match before_root {
        Some(before_root) if before_root.join(DRAFTS_DIR).join(&found.key).is_dir() => {
            let folder = before_root.join(DRAFTS_DIR).join(&found.key);
            no_links(before_root, &folder)?;
            snapshot(&folder)?
        }
        _ => snapshot(home)?,
    };
    let missing = unresolved_imports(&latest, root, &root.join(DRAFTS_DIR).join(&found.key));
    if missing.is_empty() {
        return Ok(());
    }
    let them = if missing.len() == 1 { "it" } else { "them" };
    Err(CoreError::Conflict {
        message: format!(
            "“{}” uses {}, which this stream's worktree doesn't have. Commit {them} in the stream that made {them}, or open the sketch there.",
            found.name,
            missing.join(", "),
        ),
        stream_id: Some(stream_id),
        repository_id: Some(found.repository_id),
    })
}

/// The relative modules a sketch's drafts import that wouldn't resolve with
/// the sketch in `here`, in `root`: each by its path from `root`, as written.
fn unresolved_imports(files: &BTreeMap<String, Vec<u8>>, root: &Path, here: &Path) -> Vec<String> {
    const ENDINGS: [&str; 9] = [
        "",
        ".tsx",
        ".ts",
        ".jsx",
        ".js",
        "/index.tsx",
        "/index.ts",
        "/index.jsx",
        "/index.js",
    ];
    let mut missing = Vec::new();
    for (path, contents) in files {
        if !Path::new(path)
            .extension()
            .is_some_and(|ending| ending.eq_ignore_ascii_case("tsx"))
        {
            continue;
        }
        let text = String::from_utf8_lossy(contents);
        let from = here.join(path);
        let Some(dir) = from.parent() else {
            continue;
        };
        for module in relative_modules(&text) {
            // Where it points, worked out by hand: it may not exist.
            let mut at = PathBuf::new();
            for part in dir.join(module).components() {
                match part {
                    std::path::Component::ParentDir => {
                        let _up = at.pop();
                    }
                    std::path::Component::CurDir => {}
                    other @ (std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
                    | std::path::Component::Normal(_)) => at.push(other),
                }
            }
            let found = if let Ok(inside) = at.strip_prefix(here) {
                let inside = inside.to_string_lossy();
                ENDINGS
                    .iter()
                    .any(|ending| files.contains_key(&format!("{inside}{ending}")))
            } else {
                ENDINGS.iter().any(|ending| {
                    let mut candidate = at.clone().into_os_string();
                    candidate.push(ending);
                    Path::new(&candidate).is_file()
                })
            };
            if !found {
                let shown = at.strip_prefix(root).map_or_else(
                    |_outside| module.to_owned(),
                    |inside| inside.to_string_lossy().into_owned(),
                );
                if !missing.contains(&shown) {
                    missing.push(shown);
                }
            }
        }
    }
    missing
}

/// The `./` and `../` modules a source imports (`from "…"`).
fn relative_modules(text: &str) -> Vec<&str> {
    let mut modules = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("from") {
        let after = rest.get(at + 4..).unwrap_or_default();
        let before_ok = at == 0
            || rest
                .get(..at)
                .and_then(|head| head.chars().last())
                .is_some_and(|letter| letter.is_whitespace() || letter == '}');
        rest = after;
        let trimmed = after.trim_start();
        let Some(quote) = trimmed
            .chars()
            .next()
            .filter(|letter| matches!(letter, '"' | '\''))
        else {
            continue;
        };
        let Some(module) = trimmed.get(1..).and_then(|body| body.split(quote).next()) else {
            continue;
        };
        if before_ok && (module.starts_with("./") || module.starts_with("../")) {
            modules.push(module);
        }
    }
    modules
}

/// The first of `base`, `base-2`, `base-3`… that isn't taken.
fn free_key(base: &str, taken: &[String]) -> Option<String> {
    (1_u32..=u32::MAX)
        .map(|n| {
            if n == 1 {
                base.to_owned()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|key| !taken.contains(key))
}

/// Makes `dir` hold exactly `files`, writing only what differs. Every new
/// file is written aside first (in `dir` itself, which is always there), so
/// a failed write changes nothing. A file can become a folder of the same
/// name and back: what's gone is taken out before what's new goes in.
pub(crate) fn restore(dir: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), CoreError> {
    no_links(dir, dir)?;
    std::fs::create_dir_all(dir)?;
    let now = snapshot(dir)?;
    let mut staged = Vec::new();
    let mut ready = || -> Result<(), CoreError> {
        for (path, contents) in files {
            if now.get(path) == Some(contents) {
                continue;
            }
            let target = dir.join(path);
            no_links(dir, &target)?;
            staged.push((stage(&dir.join("file"), contents)?, target));
        }
        Ok(())
    };
    if let Err(error) = ready() {
        for (aside, _) in &staged {
            let _removed = std::fs::remove_file(aside);
        }
        return Err(error);
    }
    for path in now.keys() {
        if files.contains_key(path) {
            continue;
        }
        let gone = dir.join(path);
        std::fs::remove_file(&gone)?;
        // Its folders too, once nothing is left in them.
        let mut folder = gone.parent();
        while let Some(at) = folder.filter(|at| *at != dir && at.starts_with(dir)) {
            if std::fs::remove_dir(at).is_err() {
                break;
            }
            folder = at.parent();
        }
    }
    for (aside, target) in &staged {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(aside, target)?;
    }
    Ok(())
}

/// The version a `package.json` asks for a dependency at, from either list.
fn wanted<'a>(package: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    ["dependencies", "devDependencies"]
        .iter()
        .find_map(|list| package.get(list)?.get(name)?.as_str())
}

/// Whether a version range starts at major 4, like `^4.1.0` or `4`.
fn major_four(range: &str) -> bool {
    let digits: String = range
        .trim_start_matches(|letter: char| !letter.is_ascii_digit())
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits == "4"
}

/// The app's App Router folder, from the worktree's root, for a Next.js app
/// on Tailwind v4: the route's CSS uses v4's `@source`.
pub(crate) fn app_dir(root: &Path) -> Option<&'static str> {
    let package: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("package.json")).ok()?).ok()?;
    let _next = wanted(&package, "next")?;
    let tailwind = wanted(&package, "tailwindcss").is_some_and(major_four)
        || wanted(&package, "@tailwindcss/postcss").is_some();
    if !tailwind {
        return None;
    }
    ["src/app", "app"]
        .into_iter()
        .find(|dir| root.join(dir).is_dir())
}

/// The route's folder, from the worktree's root.
fn route_dir(app: &str) -> String {
    format!("{app}/mergetray/drafts/[[...entry]]")
}

fn up_to_root(dir: &str) -> String {
    "../".repeat(dir.split('/').count())
}

/// Writes a file under the worktree's `root`, through no symlink.
fn write_if_changed(root: &Path, path: &Path, contents: &str) -> Result<(), CoreError> {
    no_links(root, path)?;
    if std::fs::read_to_string(path).ok().as_deref() == Some(contents) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let staged = stage(path, contents.as_bytes())?;
    std::fs::rename(&staged, path)?;
    Ok(())
}

/// The board page: each draft at its place, or one alone for Convert.
fn route_page(drafts: &str) -> String {
    format!(
        r#"// Written by MergeTray for the Design canvas's sketches. Not committed (see .git/info/exclude).
import {{ Suspense }} from "react";
import {{ notFound }} from "next/navigation";
import {{ sketches }} from "{drafts}";
import "./drafts.css";

// Room around the drafts, so a selection's handles fit.
const MARGIN = 400;

type Params = Promise<{{ entry?: string[] }}>;

export default function SketchBoard({{ params }}: {{ params: Params }}) {{
  if (process.env.NODE_ENV !== "development") notFound();
  // Read in a child inside Suspense, so it works with cacheComponents.
  return (
    <Suspense fallback={{null}}>
      <Drafts params={{params}} />
    </Suspense>
  );
}}

async function Drafts({{ params }}: {{ params: Params }}) {{
  const {{ entry = [] }} = await params;
  const sketch = entry[0] ? sketches[entry[0]] : undefined;
  if (!sketch) notFound();
  if (entry[1]) {{
    const Draft = sketch.drafts[entry[1]];
    if (!Draft) notFound();
    return (
      <div data-mt-alone={{entry[1]}} data-mergetray-layers="" style={{{{ display: "inline-block" }}}}>
        <Draft />
      </div>
    );
  }}
  // As the canvas reads the board: a draft board.json doesn't place yet is at 0, 0.
  const known = sketch.board.drafts.filter((draft) => sketch.drafts[draft.id]);
  const placed = [
    ...known,
    ...Object.keys(sketch.drafts)
      .filter((id) => !known.some((draft) => draft.id === id))
      .map((id) => ({{ id, x: 0, y: 0 }})),
  ];
  const left = Math.min(0, ...placed.map((draft) => draft.x)) - MARGIN;
  const top = Math.min(0, ...placed.map((draft) => draft.y)) - MARGIN;
  return (
    <div
      data-mt-board={{entry[0]}}
      data-mt-origin={{`${{left}},${{top}}`}}
      data-mergetray-layers=""
      style={{{{ position: "fixed", left: 0, top: 0, width: 1, height: 1, overflow: "visible" }}}}
    >
      {{placed.map(({{ id, x, y }}) => {{
        const Draft = sketch.drafts[id];
        return Draft ? (
          <div key={{id}} data-mt-draft={{id}} style={{{{ position: "absolute", left: x - left, top: y - top }}}}>
            <Draft />
          </div>
        ) : null;
      }})}}
    </div>
  );
}}
"#
    )
}

/// Tailwind v4 skips git-ignored files, the drafts included, unless they're
/// named as a source. Only the utilities: the app's own CSS has the rest.
fn route_css(drafts: &str) -> String {
    format!(
        "/* Written by MergeTray for the Design canvas's sketches. Not committed (see .git/info/exclude). */\n@import \"tailwindcss/utilities.css\" layer(utilities) source(none);\n@source \"{drafts}\";\n"
    )
}

#[derive(Deserialize)]
struct BoardIds {
    #[serde(default)]
    drafts: Vec<BoardId>,
}

#[derive(Deserialize)]
struct BoardId {
    id: String,
}

/// Lists each open sketch's board and drafts explicitly: Turbopack can't glob.
fn write_index(root: &Path) -> Result<(), CoreError> {
    let dir = root.join(DRAFTS_DIR);
    no_links(root, &dir)?;
    std::fs::create_dir_all(&dir)?;
    let mut keys = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if !hidden && entry.file_type()?.is_dir() && entry.path().join(BOARD_FILE).is_file() {
            keys.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    keys.sort();
    let mut imports = String::new();
    let mut entries = String::new();
    for (sketch_index, key) in keys.iter().enumerate() {
        let board: BoardIds =
            serde_json::from_str(&std::fs::read_to_string(dir.join(key).join(BOARD_FILE))?)
                .unwrap_or(BoardIds { drafts: Vec::new() });
        let _written = writeln!(
            imports,
            "import board{sketch_index} from \"./{key}/{BOARD_FILE}\";"
        );
        // Every draft file, as the core reads the board (`Folder::load`): one
        // board.json doesn't place yet still renders, where the route puts it.
        let mut ids = Vec::new();
        for entry in std::fs::read_dir(dir.join(key))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(id) = name.strip_suffix(".draft.tsx")
                && entry.file_type()?.is_file()
                && !id.is_empty()
                && id
                    .chars()
                    .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
            {
                ids.push(id.to_owned());
            }
        }
        ids.sort_by_key(|id| {
            (
                board
                    .drafts
                    .iter()
                    .position(|placed| &placed.id == id)
                    .unwrap_or(usize::MAX),
                id.clone(),
            )
        });
        let mut drafts = Vec::new();
        for (draft_index, id) in ids.iter().enumerate() {
            let _written = writeln!(
                imports,
                "import draft{sketch_index}_{draft_index} from \"./{key}/{id}.draft\";"
            );
            drafts.push(format!("\"{id}\": draft{sketch_index}_{draft_index}"));
        }
        let _written = writeln!(
            entries,
            "  \"{key}\": {{ board: board{sketch_index}, drafts: {{ {} }} }},",
            drafts.join(", ")
        );
    }
    let index = format!(
        "// Written by MergeTray for the Design canvas's sketches. Not committed (see .git/info/exclude).\nimport type {{ ComponentType }} from \"react\";\n{imports}\nexport type Board = {{ drafts: {{ id: string; x: number; y: number }}[] }};\n\nexport const sketches: Record<string, {{ board: Board; drafts: Record<string, ComponentType> }}> = {{\n{entries}}};\n"
    );
    write_if_changed(root, &dir.join("index.ts"), &index)
}

impl Core {
    /// The repository's sketches, for a stream of it.
    pub fn sketches(&self, stream_id: StreamId) -> Result<Vec<Sketch>, CoreError> {
        let conn = self.lock()?;
        let repository_id = repository_of(&conn, stream_id)?;
        listed(&conn, repository_id)
    }

    pub(crate) fn sketches_root(&self) -> PathBuf {
        self.deps.chats_root.with_file_name("sketches")
    }

    pub(crate) fn sketch_home(&self, repository_id: RepositoryId, id: SketchId) -> PathBuf {
        self.sketches_root()
            .join(repository_id.to_string())
            .join(id.to_string())
    }

    /// The sketch's copy in the stream's worktree, which must have it open.
    pub(crate) fn open_sketch_folder(
        &self,
        stream_id: StreamId,
        sketch_id: SketchId,
    ) -> Result<(Sketch, PathBuf, PathBuf), CoreError> {
        let conn = self.lock()?;
        let found = load(&conn, sketch_id)?;
        if found.repository_id != repository_of(&conn, stream_id)? {
            return Err(CoreError::invalid("This sketch is another repository's."));
        }
        let root = active_checkout(&conn, stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no worktree to sketch in."))?;
        if found.open_in_stream_id != Some(stream_id) {
            return Err(CoreError::invalid(
                "This sketch is open in another stream. Open it here first.",
            ));
        }
        let folder = root.join(DRAFTS_DIR).join(&found.key);
        no_links(&root, &folder)?;
        let sketch = present(&conn, found)?;
        Ok((sketch, root, folder))
    }

    /// Copies a sketch's working copy back to its home.
    pub(crate) fn save_sketch_home(&self, sketch: &Sketch, folder: &Path) -> Result<(), CoreError> {
        let files = snapshot(folder)?;
        restore(&self.sketch_home(sketch.repository_id, sketch.id), &files)
    }

    /// Writes what renders the stream's open sketches: the route and its CSS
    /// (for a Next.js App Router app), the index, and the exclude entries.
    pub(crate) fn write_sketch_scaffold(&self, root: &Path) -> Result<bool, CoreError> {
        let app = app_dir(root);
        let mut excluded = vec![format!("/{DRAFTS_DIR}/")];
        if let Some(app) = app {
            let dir = route_dir(app);
            let drafts = format!("{}{DRAFTS_DIR}", up_to_root(&dir));
            write_if_changed(
                root,
                &root.join(&dir).join("page.tsx"),
                &route_page(&drafts),
            )?;
            write_if_changed(
                root,
                &root.join(&dir).join("drafts.css"),
                &route_css(&drafts),
            )?;
            excluded.push(format!("/{app}/mergetray/drafts/"));
        }
        self.exclude(root, &excluded)?;
        write_index(root)?;
        Ok(app.is_some())
    }

    /// Adds lines to the repository's `info/exclude`, shared by its worktrees.
    fn exclude(&self, root: &Path, lines: &[String]) -> Result<(), CoreError> {
        let common = PathBuf::from(self.git()?.common_dir(root)?.trim());
        let file = common.join("info/exclude");
        let now = std::fs::read_to_string(&file).unwrap_or_default();
        let missing: Vec<&String> = lines
            .iter()
            .filter(|line| !now.lines().any(|kept| kept.trim() == line.as_str()))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let mut next = now.clone();
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        if !now.contains("# MergeTray sketches") {
            next.push_str("# MergeTray sketches (not committed)\n");
        }
        for line in missing {
            next.push_str(line);
            next.push('\n');
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, next)?;
        Ok(())
    }

    pub(crate) fn create_sketch(
        &self,
        id: ActionId,
        stream_id: StreamId,
        name: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let name = clean_name(name)?;
        let _turn = self.sketch_turn()?;
        let (repository_id, root) = {
            let conn = self.lock()?;
            let repository_id = repository_of(&conn, stream_id)?;
            let root = active_checkout(&conn, stream_id)?
                .ok_or_else(|| CoreError::invalid("This stream has no worktree to sketch in."))?;
            (repository_id, root)
        };
        let taken: Vec<String> = rows(&*self.lock()?, repository_id)?
            .into_iter()
            .map(|found| found.key)
            .collect();
        let key = free_key(&slug(&name), &taken)
            .ok_or_else(|| CoreError::invalid("Every folder name for this sketch is taken."))?;
        let sketch_id = SketchId::generate();
        let home = self.sketch_home(repository_id, sketch_id);
        let board = crate::drafts::empty_board();
        let files = BTreeMap::from([(BOARD_FILE.to_owned(), board.into_bytes())]);
        let here = root.join(DRAFTS_DIR).join(&key);
        no_links(&root, &here)?;
        restore(&home, &files)?;
        restore(&here, &files)?;
        let _renderable = self.write_sketch_scaffold(&root)?;
        let now = self.now();
        self.commit(id, |tx| {
            let position: u32 = tx.query_row(
                "SELECT coalesce(max(position) + 1, 0) FROM sketches WHERE repository_id = ?1",
                params![repository_id],
                |found| found.get(0),
            )?;
            let _rows = tx.execute(
                "INSERT INTO sketches (id, repository_id, key, name, position, made_in_stream_id, open_in_stream_id, shared, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, 0, ?7, ?7)",
                params![sketch_id, repository_id, key, name, position, stream_id, now],
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository_id),
                    EventPayload::SketchCreated {
                        sketch_id,
                        name: name.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::SketchesChanged {
                stream_id,
                sketches: listed(tx, repository_id)?,
                sketch_id: Some(sketch_id),
            })
        })
    }

    pub(crate) fn rename_sketch(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
        name: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let name = clean_name(name)?;
        let now = self.now();
        self.commit(id, |tx| {
            let repository_id = own_sketch(tx, stream_id, sketch_id)?;
            let _rows = tx.execute(
                "UPDATE sketches SET name = ?2, updated_at = ?3 WHERE id = ?1",
                params![sketch_id, name, now],
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository_id),
                    EventPayload::SketchRenamed {
                        sketch_id,
                        name: name.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::SketchesChanged {
                stream_id,
                sketches: listed(tx, repository_id)?,
                sketch_id: Some(sketch_id),
            })
        })
    }

    pub(crate) fn reorder_sketches(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_ids: &[SketchId],
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let repository_id = repository_of(tx, stream_id)?;
            let mut order: Vec<SketchId> = Vec::new();
            for sketch_id in sketch_ids {
                if own_sketch(tx, stream_id, *sketch_id)? == repository_id
                    && !order.contains(sketch_id)
                {
                    order.push(*sketch_id);
                }
            }
            // Any left out keep their order, after these.
            for found in rows(tx, repository_id)? {
                if !order.contains(&found.id) {
                    order.push(found.id);
                }
            }
            for (position, sketch_id) in (0_u32..).zip(&order) {
                let _rows = tx.execute(
                    "UPDATE sketches SET position = ?2 WHERE id = ?1",
                    params![sketch_id, position],
                )?;
            }
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository_id),
                    EventPayload::SketchesReordered {
                        sketch_ids: order.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::SketchesChanged {
                stream_id,
                sketches: listed(tx, repository_id)?,
                sketch_id: None,
            })
        })
    }

    pub(crate) fn delete_sketch(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
    ) -> Result<ActionOutcome, CoreError> {
        let _turn = self.sketch_turn()?;
        let (found, open_root) = {
            let conn = self.lock()?;
            let _repository = own_sketch(&conn, stream_id, sketch_id)?;
            let found = load(&conn, sketch_id)?;
            let open_root = match found.open_in_stream_id {
                Some(open) => active_checkout(&conn, open)?,
                None => None,
            };
            (found, open_root)
        };
        if let Some(root) = open_root {
            let folder = root.join(DRAFTS_DIR).join(&found.key);
            // A link on the way there would take the delete out of the worktree.
            no_links(&root, &folder)?;
            if folder.exists() {
                std::fs::remove_dir_all(&folder)?;
            }
            write_index(&root)?;
        }
        let home = self.sketch_home(found.repository_id, sketch_id);
        if home.exists() {
            std::fs::remove_dir_all(&home)?;
        }
        self.forget_sketch_steps(sketch_id)?;
        self.commit(id, |tx| {
            let _rows = tx.execute("DELETE FROM sketches WHERE id = ?1", params![sketch_id])?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(found.repository_id),
                    EventPayload::SketchDeleted {
                        sketch_id,
                        name: found.name.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::SketchesChanged {
                stream_id,
                sketches: listed(tx, found.repository_id)?,
                sketch_id: None,
            })
        })
    }

    /// Opens a sketch in the stream: saved back from the stream that had it
    /// and taken out of its worktree, then copied into this one.
    pub(crate) fn open_sketch(
        &self,
        id: ActionId,
        stream_id: StreamId,
        sketch_id: SketchId,
    ) -> Result<ActionOutcome, CoreError> {
        let _turn = self.sketch_turn()?;
        let (found, root, before) = {
            let conn = self.lock()?;
            let _repository = own_sketch(&conn, stream_id, sketch_id)?;
            let found = load(&conn, sketch_id)?;
            let root = active_checkout(&conn, stream_id)?
                .ok_or_else(|| CoreError::invalid("This stream has no worktree to sketch in."))?;
            let before = match found.open_in_stream_id {
                Some(open) if open != stream_id => {
                    active_checkout(&conn, open)?.map(|root| (open, root))
                }
                Some(_) | None => None,
            };
            // An agent working there could write to it after it's saved and
            // before it's gone, so it waits for the agent.
            if let Some((open, _)) = &before
                && agent_working(&conn, *open)?
            {
                return Err(CoreError::Conflict {
                    message: format!(
                        "“{}” is open in a stream where an agent is working. Open it here once that agent's turn ends.",
                        found.name
                    ),
                    stream_id: Some(stream_id),
                    repository_id: Some(found.repository_id),
                });
            }
            (found, root, before)
        };
        let home = self.sketch_home(found.repository_id, sketch_id);
        let here = root.join(DRAFTS_DIR).join(&found.key);
        // Open here with its copy still in place, it stays as it is. Any other
        // way, its copy is restored from home into this worktree, which may
        // lack a component that Convert wrote elsewhere, or into a worktree
        // that's since been made again.
        let already = found.open_in_stream_id == Some(stream_id) && here.is_dir();
        if !already {
            components_travel(
                &found,
                stream_id,
                &root,
                &home,
                before.as_ref().map(|(_, at)| at.as_path()),
            )?;
        }
        if let Some((_, before_root)) = &before {
            let folder = before_root.join(DRAFTS_DIR).join(&found.key);
            no_links(before_root, &folder)?;
            if folder.is_dir() {
                // Moved aside first, so what's saved is all it will ever hold.
                let aside = folder.with_file_name(format!(
                    ".{}.{}.leaving",
                    found.key,
                    uuid::Uuid::new_v4().simple()
                ));
                std::fs::rename(&folder, &aside)?;
                let saved = snapshot(&aside).and_then(|files| restore(&home, &files));
                if let Err(error) = saved {
                    let _back = std::fs::rename(&aside, &folder);
                    return Err(CoreError::Conflict {
                        message: format!(
                            "Couldn't save “{}” back from the stream it's open in: {error}",
                            found.name
                        ),
                        stream_id: Some(stream_id),
                        repository_id: Some(found.repository_id),
                    });
                }
                std::fs::remove_dir_all(&aside)?;
            }
            write_index(before_root)?;
        }
        no_links(&root, &here)?;
        if !already {
            let files = snapshot(&home)?;
            restore(&here, &files)?;
        }
        let _renderable = self.write_sketch_scaffold(&root)?;
        if before.is_some() {
            self.forget_sketch_steps(sketch_id)?;
        }
        let now = self.now();
        self.commit(id, |tx| {
            let _rows = tx.execute(
                "UPDATE sketches SET open_in_stream_id = ?2, updated_at = ?3 WHERE id = ?1",
                params![sketch_id, stream_id, now],
            )?;
            if !already {
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        Some(found.repository_id),
                        EventPayload::SketchOpened {
                            sketch_id,
                            from_stream_id: before.as_ref().map(|(open, _)| *open),
                        },
                    ),
                )?;
            }
            Ok(ActionOutcome::SketchesChanged {
                stream_id,
                sketches: listed(tx, found.repository_id)?,
                sketch_id: Some(sketch_id),
            })
        })
    }

    /// Saves back the open sketches someone else changed in a worktree,
    /// for streams with no session working right now. How many it saved.
    pub fn save_sketches_back(&self) -> Result<u32, CoreError> {
        // Taken before who has each sketch is read, so an open in another
        // stream can't land between that read and the save.
        let _turn = self.sketch_turn()?;
        let open = {
            let conn = self.lock()?;
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM sketches WHERE open_in_stream_id IS NOT NULL"
            ))?;
            let found = statement
                .query_map([], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut open = Vec::new();
            for sketch in found {
                let Some(stream_id) = sketch.open_in_stream_id else {
                    continue;
                };
                if agent_working(&conn, stream_id)? {
                    continue;
                }
                if let Some(root) = active_checkout(&conn, stream_id)? {
                    open.push((sketch, root));
                }
            }
            open
        };
        let mut saved = 0_u32;
        // One sketch that can't be read or saved doesn't hold up the others,
        // and the runner hears about each one that failed.
        let mut failed = Vec::new();
        for (sketch, root) in open {
            let folder = root.join(DRAFTS_DIR).join(&sketch.key);
            if !folder.is_dir() {
                continue;
            }
            if let Err(error) = no_links(&root, &folder) {
                failed.push(format!("“{}”: {error}", sketch.name));
                continue;
            }
            // An editor or agent may have added or taken out drafts: the route's list follows,
            // whether or not anything is new to save.
            if let Err(error) = write_index(&root) {
                failed.push(format!("“{}”'s list of drafts: {error}", sketch.name));
            }
            let home = self.sketch_home(sketch.repository_id, sketch.id);
            let outcome = snapshot(&folder).and_then(|files| {
                if home.is_dir() && snapshot(&home)? == files {
                    return Ok(false);
                }
                restore(&home, &files).map(|()| true)
            });
            match outcome {
                Ok(true) => saved = saved.saturating_add(1),
                Ok(false) => {}
                Err(error) => failed.push(format!("“{}”: {error}", sketch.name)),
            }
        }
        if !failed.is_empty() {
            let message = format!(
                "Couldn't save {} back (saved {saved}): {}",
                if failed.len() == 1 {
                    "a sketch".to_owned()
                } else {
                    format!("{} sketches", failed.len())
                },
                failed.join("; ")
            );
            tracing::warn!(%message, "sketch save-back");
            return Err(CoreError::invalid(message));
        }
        Ok(saved)
    }

    /// Before a worktree goes: saves back the sketches open in it. A failure
    /// stops it, unless `force`, when those unsaved changes are lost.
    pub(crate) fn save_sketches_before_removal(
        &self,
        path: &Path,
        force: bool,
    ) -> Result<(), CoreError> {
        let _turn = self.sketch_turn()?;
        let gone = path
            .canonicalize()
            .unwrap_or_else(|_missing| path.to_path_buf());
        let open = {
            let conn = self.lock()?;
            let mut statement = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM sketches WHERE open_in_stream_id IS NOT NULL"
            ))?;
            let found = statement
                .query_map([], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut open = Vec::new();
            for sketch in found {
                let Some(stream_id) = sketch.open_in_stream_id else {
                    continue;
                };
                let Some(root) = active_checkout(&conn, stream_id)? else {
                    continue;
                };
                if root.canonicalize().unwrap_or_else(|_missing| root.clone()) == gone {
                    open.push((sketch, root, stream_id));
                }
            }
            open
        };
        for (sketch, root, stream_id) in open {
            let folder = root.join(DRAFTS_DIR).join(&sketch.key);
            if !folder.is_dir() {
                continue;
            }
            let saved = no_links(&root, &folder)
                .and_then(|()| snapshot(&folder))
                .and_then(|files| {
                    restore(&self.sketch_home(sketch.repository_id, sketch.id), &files)
                });
            match saved {
                Ok(()) => {}
                Err(error) if force => {
                    tracing::warn!(sketch = %sketch.id, %error, "lost a sketch's unsaved changes when its worktree went");
                }
                Err(error) => {
                    return Err(CoreError::Conflict {
                        message: format!(
                            "Couldn't save the sketch “{}” back from this worktree: {error}. Retire it anyway to lose the sketch's unsaved changes.",
                            sketch.name
                        ),
                        stream_id: Some(stream_id),
                        repository_id: Some(sketch.repository_id),
                    });
                }
            }
        }
        Ok(())
    }

    /// One sketch write at a time.
    pub(crate) fn sketch_turn(&self) -> Result<std::sync::MutexGuard<'_, ()>, CoreError> {
        self.sketch_writes
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)
    }
}

fn repository_of(conn: &Connection, stream_id: StreamId) -> Result<RepositoryId, CoreError> {
    db::require_stream(conn, stream_id)?
        .repository_id
        .ok_or_else(|| CoreError::invalid("Sketches need a repository."))
}

/// The sketch's repository, which must be the stream's.
fn own_sketch(
    conn: &Connection,
    stream_id: StreamId,
    sketch_id: SketchId,
) -> Result<RepositoryId, CoreError> {
    let repository_id = repository_of(conn, stream_id)?;
    if load(conn, sketch_id)?.repository_id != repository_id {
        return Err(CoreError::invalid("This sketch is another repository's."));
    }
    Ok(repository_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_make_folder_keys() {
        assert_eq!(slug("Pricing ideas"), "pricing-ideas");
        assert_eq!(slug("  Ünïcode!! 2 "), "n-code-2");
        assert_eq!(slug("!!!"), "sketch");
        assert!(major_four("^4.1.0") && major_four("4") && major_four(">=4.0.0"));
        assert!(!major_four("^3.4.0") && !major_four("latest"));
        assert_eq!(
            up_to_root("src/app/mergetray/drafts/[[...entry]]"),
            "../../../../../"
        );
    }

    #[test]
    fn a_new_key_is_never_one_already_taken() {
        let taken: Vec<String> = std::iter::once("ideas".to_owned())
            .chain((2..=10_000).map(|n| format!("ideas-{n}")))
            .collect();
        assert_eq!(free_key("ideas", &taken).as_deref(), Some("ideas-10001"));
        assert_eq!(free_key("other", &taken).as_deref(), Some("other"));
    }

    #[test]
    fn restore_replaces_a_file_with_a_folder_and_back() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| (name.to_owned(), text.as_bytes().to_vec());
        restore(
            dir.path(),
            &BTreeMap::from([file("notes", "a"), file("keep", "k")]),
        )
        .unwrap();
        // `notes` the file becomes `notes/item` in a folder of that name.
        let folder = BTreeMap::from([file("notes/item", "b"), file("keep", "k")]);
        restore(dir.path(), &folder).unwrap();
        assert_eq!(snapshot(dir.path()).unwrap(), folder);
        // And back: the folder, empty once its file goes, is taken out for the file.
        let back = BTreeMap::from([file("notes", "c"), file("keep", "k")]);
        restore(dir.path(), &back).unwrap();
        assert_eq!(snapshot(dir.path()).unwrap(), back);
        // A folder left with nothing in it goes too.
        let deep = BTreeMap::from([file("a/b/c", "d")]);
        restore(dir.path(), &deep).unwrap();
        restore(dir.path(), &BTreeMap::from([file("keep", "k")])).unwrap();
        assert!(!dir.path().join("a").exists());
    }
}
