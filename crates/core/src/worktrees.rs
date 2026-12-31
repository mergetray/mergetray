//! Worktree cleanup: what's on disk and in git, set against what streams use.
//!
//! Worktrees outlive their need: a stream is marked done with its worktree
//! still there, or a folder outlives its records (a database reset, a failed
//! creation, the dev and release apps using separate folders). This finds
//! them and removes only what loses nothing: never uncommitted work, never a
//! worktree outside MergeTray's own folder, and only through actions.

use std::collections::{HashMap, HashSet};
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::{Action, ActionOutcome, Actor};
use crate::db;
use crate::domain::{Attention, Environment, Repository};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, EnvironmentId, RepositoryId, SessionId, StreamId};
use crate::pulls::PullRequestState;
use crate::service::Core;
use crate::tools::git::{Git, GitWorktree};

crate::domain::text_enum!(
    /// Where a worktree stands.
    WorktreeKind {
        /// An open stream works in it.
        InUse => "in_use",
        /// Its stream is done, or its pull requests merged or closed: retire it.
        Finished => "finished",
        /// In MergeTray's folder, but no stream uses it: remove it if clean.
        Orphaned => "orphaned",
        /// Git still has a record, but the folder is gone: prune the record.
        Missing => "missing",
        /// Outside MergeTray's folder (yours, or another MergeTray build's): listed only.
        Outside => "outside",
        /// A folder in MergeTray's folder that isn't a worktree git knows: listed only.
        UnknownFolder => "unknown_folder",
    }
);

/// The stream a worktree belongs to.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorktreeStream {
    pub id: StreamId,
    pub title: String,
    pub attention: Attention,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorktreeEntry {
    pub path: String,
    pub kind: WorktreeKind,
    pub repository_id: Option<RepositoryId>,
    /// `owner/name` of the repository, for display.
    pub repository: Option<String>,
    pub branch: Option<String>,
    pub stream: Option<WorktreeStream>,
    /// Uncommitted changes (untracked files included), when the folder exists.
    pub changed_paths: Option<u32>,
    /// Why it can't be retired or removed right now, in plain words.
    pub blocker: Option<String>,
    /// Whether forcing cleanup can override `blocker` (closing running terminals
    /// and discarding uncommitted changes). Always false when `blocker` is None
    /// or when a hard safety check blocks removal.
    pub force_cleanable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorktreesView {
    /// MergeTray's own worktree folder.
    pub root: String,
    pub entries: Vec<WorktreeEntry>,
    /// Repositories whose clone couldn't be read, with the error.
    pub problems: Vec<String>,
}

/// Where discarded worktrees wait to be deleted, inside the worktrees folder so
/// moving one there is a rename on the same disk.
const TRASH_DIR: &str = ".trash";

#[cfg(target_os = "macos")]
const UF_IMMUTABLE: u32 = 0x0000_0002;
#[cfg(target_os = "macos")]
const UF_APPEND: u32 = 0x0000_0004;
#[cfg(target_os = "macos")]
const UNLOCK_BATCH_MAX_PATHS: usize = 256;
#[cfg(target_os = "macos")]
const UNLOCK_BATCH_MAX_BYTES: usize = 64 * 1024;

struct BlockedPath {
    path: PathBuf,
    is_dir: bool,
    mode: u32,
    #[cfg(target_os = "macos")]
    is_symlink: bool,
    #[cfg(target_os = "macos")]
    has_restrictive_flags: bool,
}

impl BlockedPath {
    fn from_metadata(path: PathBuf, metadata: &std::fs::Metadata) -> Self {
        let file_type = metadata.file_type();
        Self {
            path,
            is_dir: file_type.is_dir(),
            mode: metadata.permissions().mode(),
            #[cfg(target_os = "macos")]
            is_symlink: file_type.is_symlink(),
            #[cfg(target_os = "macos")]
            has_restrictive_flags: std::os::macos::fs::MetadataExt::st_flags(metadata)
                & (UF_IMMUTABLE | UF_APPEND)
                != 0,
        }
    }
}

fn ignore_not_found(result: io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn record_error(slot: &mut Option<io::Error>, error: io::Error) {
    if slot.is_none() {
        *slot = Some(error);
    }
}

#[cfg(any(target_os = "macos", test))]
fn chunk_paths<'a>(
    mut remaining: &'a [&'a str],
    max_count: usize,
    max_bytes: usize,
) -> Vec<&'a [&'a str]> {
    let max_count = max_count.max(1);
    let mut chunks = Vec::new();
    while !remaining.is_empty() {
        let mut count = 0_usize;
        let mut bytes = 0_usize;
        for path in remaining {
            let added = path.len();
            if count > 0 && (count >= max_count || bytes.saturating_add(added) > max_bytes) {
                break;
            }
            count = count.saturating_add(1);
            bytes = bytes.saturating_add(added);
        }
        if let Some((chunk, rest)) = remaining.split_at_checked(count) {
            chunks.push(chunk);
            remaining = rest;
        } else {
            break;
        }
    }
    chunks
}

#[cfg(target_os = "macos")]
fn run_macos_unlock(program: &str, prefix_args: &[&str], paths: &[&str]) {
    for batch in chunk_paths(paths, UNLOCK_BATCH_MAX_PATHS, UNLOCK_BATCH_MAX_BYTES) {
        let result = crate::tools::process::Invocation::new(Path::new(program), "/usr/bin:/bin")
            .args(prefix_args.iter().copied())
            .args(batch.iter().copied())
            .output();
        match result {
            Ok(output) if output.success => {}
            Ok(output) => {
                tracing::debug!(
                    program,
                    code = ?output.code,
                    stderr = output.stderr.trim(),
                    "unlock helper reported an error while emptying worktree trash"
                );
            }
            Err(error) => {
                tracing::debug!(
                    program,
                    %error,
                    "couldn't run unlock helper while emptying worktree trash"
                );
            }
        }
    }
}

/// Clears protections that prevent deleting entries inside `.trash` without
/// ever following symlinks:
/// - On macOS, clears `uchg`/`uappnd` flags (`chflags -h`) and strips ACLs
///   (using `chmod -N` for non-symlinks so even `000` / `deny list` folders can
///   be unlocked, and `chmod -h -N` for symlinks so their targets are untouched).
/// - On all Unix platforms, ensures directories grant owner `rwx`.
fn unlock_paths(items: &[BlockedPath]) {
    #[cfg(target_os = "macos")]
    {
        let flagged: Vec<&str> = items
            .iter()
            .filter(|item| item.has_restrictive_flags)
            .filter_map(|item| item.path.to_str())
            .collect();
        if !flagged.is_empty() {
            run_macos_unlock("/usr/bin/chflags", &["-h", "nouchg,nouappnd"], &flagged);
        }

        let non_symlinks: Vec<&str> = items
            .iter()
            .filter(|item| !item.is_symlink)
            .filter_map(|item| item.path.to_str())
            .collect();
        if !non_symlinks.is_empty() {
            run_macos_unlock("/bin/chmod", &["-N"], &non_symlinks);
        }

        let symlinks: Vec<&str> = items
            .iter()
            .filter(|item| item.is_symlink)
            .filter_map(|item| item.path.to_str())
            .collect();
        if !symlinks.is_empty() {
            run_macos_unlock("/bin/chmod", &["-h", "-N"], &symlinks);
        }
    }

    for item in items {
        if item.is_dir && item.mode & 0o700 != 0o700 {
            let new_mode = (item.mode & 0o777) | 0o700;
            let _permissions =
                std::fs::set_permissions(&item.path, Permissions::from_mode(new_mode));
        }
    }
}

fn remove_dir_force(root: &Path, root_metadata: &std::fs::Metadata) -> io::Result<()> {
    unlock_paths(&[BlockedPath::from_metadata(
        root.to_path_buf(),
        root_metadata,
    )]);
    match std::fs::remove_dir_all(root) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
        Err(error) => return Err(error),
    }

    let mut first_error: Option<io::Error> = None;
    let mut current_dirs = vec![root.to_path_buf()];
    let mut dirs_to_rmdir = Vec::new();

    while !current_dirs.is_empty() {
        let mut blocked_files = Vec::new();
        let mut blocked_dirs = Vec::new();

        for dir in current_dirs {
            dirs_to_rmdir.push(dir.clone());
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    record_error(&mut first_error, error);
                    continue;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        record_error(&mut first_error, error);
                        continue;
                    }
                };
                let entry_path = entry.path();
                let metadata = match std::fs::symlink_metadata(&entry_path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        record_error(&mut first_error, error);
                        continue;
                    }
                };
                if metadata.file_type().is_dir() {
                    match std::fs::remove_dir_all(&entry_path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                            blocked_dirs.push(BlockedPath::from_metadata(entry_path, &metadata));
                        }
                        Err(error) => record_error(&mut first_error, error),
                    }
                } else {
                    match std::fs::remove_file(&entry_path) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                            blocked_files.push(BlockedPath::from_metadata(entry_path, &metadata));
                        }
                        Err(error) => record_error(&mut first_error, error),
                    }
                }
            }
        }

        if !blocked_files.is_empty() {
            unlock_paths(&blocked_files);
            for item in blocked_files {
                if let Err(error) = ignore_not_found(std::fs::remove_file(&item.path)) {
                    record_error(&mut first_error, error);
                }
            }
        }

        let mut next_dirs = Vec::new();
        if !blocked_dirs.is_empty() {
            unlock_paths(&blocked_dirs);
            for item in blocked_dirs {
                match std::fs::remove_dir_all(&item.path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        next_dirs.push(item.path);
                    }
                    Err(error) => record_error(&mut first_error, error),
                }
            }
        }

        current_dirs = next_dirs;
    }

    for dir in dirs_to_rmdir.into_iter().rev() {
        if let Err(error) = ignore_not_found(std::fs::remove_dir(&dir)) {
            record_error(&mut first_error, error);
        }
    }

    first_error.map_or(Ok(()), Err)
}

/// Deletes a single entry inside `.trash`, even when files or directories carry
/// restrictive permissions, macOS ACLs (such as `deny delete` on `node_modules`),
/// or user immutable/append flags. Never follows symlinks.
fn remove_trash_entry(path: &Path) -> io::Result<()> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };

    if !metadata.file_type().is_dir() {
        return match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                unlock_paths(&[BlockedPath::from_metadata(path.to_path_buf(), &metadata)]);
                ignore_not_found(std::fs::remove_file(path))
            }
            Err(error) => Err(error),
        };
    }

    // Fast path: most worktrees have no restrictive permissions or ACLs.
    match std::fs::remove_dir_all(path) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {}
        Err(error) => return Err(error),
    }

    remove_dir_force(path, &metadata)
}

/// Deletes discarded worktrees' files, off the caller's thread.
fn empty_trash_later(folders: Vec<PathBuf>) {
    if folders.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("worktree-trash".to_owned())
        .spawn(move || {
            for folder in folders {
                if let Err(error) = remove_trash_entry(&folder) {
                    tracing::warn!(%error, folder = %folder.display(), "couldn't delete a discarded worktree");
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "couldn't start deleting discarded worktrees");
    }
}

/// Deletes whatever a previous run left in the trash (for example if it quit
/// mid-deletion), in the background.
pub(crate) fn empty_trash_on_start(worktrees_root: &Path) {
    let leftovers = std::fs::read_dir(worktrees_root.join(TRASH_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    empty_trash_later(leftovers);
}

/// A removed repository's worktrees, set aside but not yet deleted, so the
/// removal can still be undone if its transaction doesn't commit.
#[must_use = "finish or restore staged worktrees"]
pub(crate) struct StagedRepositoryWorktrees {
    clone: PathBuf,
    clone_readable: bool,
    /// Original path and where it waits in the trash.
    moved: Vec<(PathBuf, PathBuf)>,
    /// Folders that couldn't be moved, to delete where they are.
    in_place: Vec<PathBuf>,
}

impl StagedRepositoryWorktrees {
    /// How many worktree folders the removal deletes.
    pub(crate) fn count(&self) -> u32 {
        u32::try_from(self.moved.len().saturating_add(self.in_place.len())).unwrap_or(u32::MAX)
    }

    /// Puts moved worktrees back where they were, after the removal failed.
    /// Git's records of them were never pruned, so they work as before.
    pub(crate) fn restore(self) {
        for (original, trash) in self.moved {
            if let Err(error) = std::fs::rename(&trash, &original) {
                tracing::error!(
                    %error,
                    original = %original.display(),
                    trash = %trash.display(),
                    "couldn't put a worktree back after repository removal failed; move it back by hand before MergeTray restarts"
                );
            }
        }
    }
}

/// A path for comparing: resolved when it exists (so `/var` and `/private/var` match).
pub(crate) fn resolved(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_missing| path.to_path_buf())
}

fn changes_blocker(changed: u32) -> String {
    format!(
        "{changed} uncommitted change{}",
        if changed == 1 { "" } else { "s" }
    )
}

struct RetireBlocker {
    reason: String,
    forceable: bool,
}

impl RetireBlocker {
    fn hard(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            forceable: false,
        }
    }

    fn forceable(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            forceable: true,
        }
    }
}

fn worktree_changes(git: &Git, path: &Path) -> (Option<u32>, Option<String>) {
    match path.exists().then(|| git.changed_paths(path)) {
        Some(Ok(count)) => (Some(count), None),
        Some(Err(error)) => (None, Some(error.to_string())),
        None => (None, None),
    }
}

/// Folders in MergeTray's folder (`<root>/<owner>-<repo>/<name>`) git doesn't know.
fn unknown_folders(root: &Path, seen: &HashSet<PathBuf>) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    // Dot-folders (the trash) aren't worktrees.
    let visible = |entry: &std::fs::DirEntry| !entry.file_name().to_string_lossy().starts_with('.');
    for group in std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(visible)
    {
        for folder in std::fs::read_dir(group.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = resolved(&folder.path());
            if path.is_dir() && !seen.contains(&path) {
                entries.push(WorktreeEntry {
                    path: path.display().to_string(),
                    kind: WorktreeKind::UnknownFolder,
                    repository_id: None,
                    repository: None,
                    branch: None,
                    stream: None,
                    changed_paths: None,
                    blocker: None,
                    force_cleanable: false,
                });
            }
        }
    }
    entries
}

/// A stream is finished when it's done, or when it has pull requests and none is open.
fn finished(attention: Attention, pull_request_states: &[PullRequestState]) -> bool {
    attention == Attention::Done
        || (!pull_request_states.is_empty()
            && pull_request_states
                .iter()
                .all(|state| *state != PullRequestState::Open))
}

/// Bound Git subprocesses and disk scans while inspecting independent worktrees.
fn inspect_worktrees(
    mut listed: Vec<GitWorktree>,
    inspect: impl Fn(&GitWorktree) -> WorktreeEntry + Sync,
) -> Result<Vec<WorktreeEntry>, CoreError> {
    listed.retain(|tree| !tree.main);
    std::thread::scope(|scope| {
        let workers: Vec<_> = listed
            .chunks(listed.len().div_ceil(4).max(1))
            .map(|chunk| scope.spawn(|| chunk.iter().map(&inspect).collect::<Vec<_>>()))
            .collect();
        let mut inspected = Vec::new();
        for worker in workers {
            inspected.extend(
                worker
                    .join()
                    .map_err(|_panic| CoreError::invalid("Worktree inspection thread failed."))?,
            );
        }
        Ok(inspected)
    })
}

/// Database facts needed to classify and check blockers across every worktree
/// without acquiring SQLite locks or deserializing historical PR snapshots.
struct WorktreeDbSnapshot {
    repositories: Vec<Repository>,
    repositories_by_id: HashMap<RepositoryId, usize>,
    environments_by_path: HashMap<PathBuf, Environment>,
    streams: HashMap<StreamId, WorktreeStream>,
    pull_states: HashMap<StreamId, Vec<PullRequestState>>,
    preview_streams: HashSet<StreamId>,
    active_session_environments: HashSet<EnvironmentId>,
}

impl WorktreeDbSnapshot {
    fn load(conn: &rusqlite::Connection) -> Result<Self, CoreError> {
        let repositories = db::all_repositories(conn)?;
        let repositories_by_id = repositories
            .iter()
            .enumerate()
            .map(|(index, repository)| (repository.id, index))
            .collect();

        let mut environments_by_path = HashMap::new();
        for environment in db::active_environments(conn)? {
            let key = resolved(Path::new(&environment.path));
            let _entry = environments_by_path.entry(key).or_insert(environment);
        }

        let mut streams = HashMap::new();
        let mut stream_stmt = conn.prepare_cached(
            "SELECT s.id, s.title, s.attention
             FROM streams s
             JOIN environments e ON e.stream_id = s.id
             WHERE e.state = 'active'",
        )?;
        for row in stream_stmt.query_map([], |row| {
            Ok(WorktreeStream {
                id: row.get(0)?,
                title: row.get(1)?,
                attention: row.get(2)?,
            })
        })? {
            let stream = row?;
            let _previous = streams.insert(stream.id, stream);
        }

        let mut pull_states: HashMap<StreamId, Vec<PullRequestState>> = HashMap::new();
        let mut pull_stmt = conn.prepare_cached(
            "SELECT p.stream_id, p.state
             FROM pull_requests p
             JOIN environments e ON e.stream_id = p.stream_id
             WHERE e.state = 'active'",
        )?;
        for row in pull_stmt.query_map([], |row| {
            Ok((
                row.get::<_, StreamId>(0)?,
                row.get::<_, PullRequestState>(1)?,
            ))
        })? {
            let (stream_id, state) = row?;
            pull_states.entry(stream_id).or_default().push(state);
        }

        let mut preview_streams = HashSet::new();
        let mut preview_stmt =
            conn.prepare_cached("SELECT DISTINCT stream_id FROM stream_previews")?;
        for row in preview_stmt.query_map([], |row| row.get::<_, StreamId>(0))? {
            let _inserted = preview_streams.insert(row?);
        }

        let mut active_session_environments = HashSet::new();
        let mut session_stmt = conn.prepare_cached(&format!(
            "SELECT DISTINCT environment_id FROM sessions
             WHERE state IN {}",
            db::SESSION_WORKING_STATES
        ))?;
        for row in session_stmt.query_map([], |row| row.get::<_, EnvironmentId>(0))? {
            let _inserted = active_session_environments.insert(row?);
        }

        Ok(Self {
            repositories,
            repositories_by_id,
            environments_by_path,
            streams,
            pull_states,
            preview_streams,
            active_session_environments,
        })
    }

    fn repository(&self, repository_id: RepositoryId) -> Option<&Repository> {
        self.repositories_by_id
            .get(&repository_id)
            .and_then(|&index| self.repositories.get(index))
    }
}

/// Outcome of checking Git's safety protections for removing a worktree.
enum RemovalCheck {
    Blocked(String),
    Safe { current_branch: Option<String> },
}

/// How removal inspection obtains a worktree's checked-out branch.
#[derive(Clone, Copy)]
enum BranchLookup<'a> {
    /// Reuse the branch already reported by the caller's fresh `git worktree list`.
    Listed(Option<&'a str>),
    /// Query `git symbolic-ref HEAD` directly (used by mutations).
    QueryGit,
}

impl Core {
    /// Every worktree MergeTray can see, with Git's cleanup protections and errors.
    pub fn worktrees(&self) -> Result<WorktreesView, CoreError> {
        let root = resolved(&self.deps.worktrees_root);
        let mut snapshot = WorktreeDbSnapshot::load(&*self.lock()?)?;
        snapshot
            .preview_streams
            .extend(self.claimed_preview_streams()?);
        let running_terminal_streams = self.terminals.running_stream_ids()?;
        let git = self.git()?;
        let mut entries = Vec::new();
        let mut problems = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();

        for repository in &snapshot.repositories {
            let clone = Path::new(&repository.clone_path);
            let listed = match git.worktrees(clone) {
                Ok(listed) => listed,
                Err(error) => {
                    problems.push(format!("{repository}: {error}"));
                    continue;
                }
            };
            let has_linked = listed.iter().any(|tree| !tree.main);
            let clone_common_dir = has_linked.then(|| git.common_dir(clone).ok()).flatten();
            let inspect = |worktree: &GitWorktree| {
                let path = resolved(&worktree.path);
                let environment = snapshot.environments_by_path.get(&path);
                let stream = environment.and_then(|env| snapshot.streams.get(&env.stream_id));
                let exists = path.exists();
                let (changed, inspection_error) = worktree_changes(&git, &path);
                let kind = if worktree.prunable || !exists {
                    WorktreeKind::Missing
                } else if let Some(stream) = stream {
                    let states = snapshot
                        .pull_states
                        .get(&stream.id)
                        .map_or(&[][..], Vec::as_slice);
                    if finished(stream.attention, states) {
                        WorktreeKind::Finished
                    } else {
                        WorktreeKind::InUse
                    }
                } else if path.starts_with(&root) {
                    WorktreeKind::Orphaned
                } else {
                    WorktreeKind::Outside
                };
                let (blocker, force_cleanable) = match inspection_error {
                    Some(error) => (Some(error), false),
                    None => self.entry_blocker_from_snapshot(
                        &git,
                        &snapshot,
                        &running_terminal_streams,
                        repository.id,
                        clone,
                        clone_common_dir.as_deref(),
                        kind,
                        environment,
                        &path,
                        worktree,
                        changed,
                    ),
                };
                WorktreeEntry {
                    path: path.display().to_string(),
                    kind,
                    repository_id: Some(repository.id),
                    repository: Some(repository.to_string()),
                    branch: worktree.branch.clone(),
                    stream: stream.cloned(),
                    changed_paths: changed,
                    blocker,
                    force_cleanable,
                }
            };
            let inspected = inspect_worktrees(listed, inspect)?;
            seen.extend(inspected.iter().map(|entry| PathBuf::from(&entry.path)));
            entries.extend(inspected);
        }

        entries.extend(unknown_folders(&root, &seen));
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(WorktreesView {
            root: root.display().to_string(),
            entries,
            problems,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Passes the preloaded snapshot and repository context to avoid per-worktree DB locks and redundant git calls."
    )]
    fn entry_blocker_from_snapshot(
        &self,
        git: &Git,
        snapshot: &WorktreeDbSnapshot,
        running_terminal_streams: &HashSet<StreamId>,
        listed_repository_id: RepositoryId,
        clone: &Path,
        clone_common_dir: Option<&str>,
        kind: WorktreeKind,
        environment: Option<&Environment>,
        path: &Path,
        worktree: &GitWorktree,
        changed: Option<u32>,
    ) -> (Option<String>, bool) {
        match (kind, environment) {
            (
                WorktreeKind::InUse | WorktreeKind::Finished | WorktreeKind::Missing,
                Some(environment),
            ) => match self.retire_blocker_from_snapshot(
                git,
                snapshot,
                running_terminal_streams,
                listed_repository_id,
                clone_common_dir,
                environment,
                worktree,
                changed,
            ) {
                Ok(Some(blocker)) => (
                    Some(blocker.reason),
                    kind == WorktreeKind::Finished && blocker.forceable,
                ),
                Ok(None) => (None, false),
                Err(error) => (Some(error.to_string()), false),
            },
            (WorktreeKind::Orphaned | WorktreeKind::Missing, _) => {
                match Self::inspect_removal_with_git(
                    git,
                    clone,
                    clone_common_dir,
                    path,
                    worktree.locked.as_deref(),
                    BranchLookup::Listed(worktree.branch.as_deref()),
                ) {
                    Ok(RemovalCheck::Blocked(reason)) => (Some(reason), false),
                    Ok(RemovalCheck::Safe { .. }) => {
                        if let Some(changes) = changed.filter(|n| *n > 0) {
                            (
                                Some(changes_blocker(changes)),
                                kind == WorktreeKind::Orphaned,
                            )
                        } else {
                            (None, false)
                        }
                    }
                    Err(error) => (Some(error.to_string()), false),
                }
            }
            _ => (None, false),
        }
    }

    /// Removes a worktree without making the caller wait for its files (a
    /// `node_modules` alone can take seconds to delete): the folder moves into
    /// the trash, git forgets it, and the files are deleted in the background.
    /// Callers check first that nothing uncommitted would be lost; the branch
    /// stays. Falls back to `git worktree remove` if the move isn't possible.
    pub(crate) fn discard_worktree(
        &self,
        clone: &Path,
        path: &Path,
        force: bool,
    ) -> Result<(), CoreError> {
        if let Some(reason) = self.worktree_removal_blocker(clone, path)? {
            return Err(CoreError::invalid(format!(
                "Cannot remove this worktree: {reason}."
            )));
        }
        // Sketches open in it go back to their home first.
        self.save_sketches_before_removal(path, force)?;
        let git = self.git()?;
        let trash = self.deps.worktrees_root.join(TRASH_DIR);
        let name = path
            .file_name()
            .map_or_else(|| "worktree".into(), |name| name.to_string_lossy());
        let target = trash.join(format!("{name}-{}", uuid::Uuid::new_v4().simple()));
        let moved = crate::fs_security::ensure_private_dir(&trash)
            .and_then(|()| std::fs::rename(path, &target));
        match moved {
            Ok(()) => {
                git.prune_worktrees(clone)?;
                empty_trash_later(vec![target]);
            }
            Err(error) => {
                tracing::info!(%error, "couldn't move a worktree to the trash; removing it in place");
                git.remove_worktree(clone, path, force)?;
                git.prune_worktrees(clone)?;
            }
        }
        Ok(())
    }

    /// The trash rename must honor the protections `git worktree remove` applies.
    pub(crate) fn worktree_removal_blocker(
        &self,
        clone: &Path,
        path: &Path,
    ) -> Result<Option<String>, CoreError> {
        match self.inspect_fresh_removal(clone, path)? {
            RemovalCheck::Blocked(reason) => Ok(Some(reason)),
            RemovalCheck::Safe { .. } => Ok(None),
        }
    }

    fn inspect_fresh_removal(&self, clone: &Path, path: &Path) -> Result<RemovalCheck, CoreError> {
        let git = self.git()?;
        let target = resolved(path);
        let worktree = git
            .worktrees(clone)?
            .into_iter()
            .find(|worktree| resolved(&worktree.path) == target);
        Self::inspect_removal_with_git(
            &git,
            clone,
            None,
            path,
            worktree.as_ref().and_then(|tree| tree.locked.as_deref()),
            BranchLookup::QueryGit,
        )
    }

    /// Checks Git's removal safety protections using consolidated `rev-parse`
    /// and `ls-files` passes.
    fn inspect_removal_with_git(
        git: &Git,
        clone: &Path,
        clone_common_dir: Option<&str>,
        path: &Path,
        locked: Option<&str>,
        branch_lookup: BranchLookup<'_>,
    ) -> Result<RemovalCheck, CoreError> {
        let target = resolved(path);
        if let Some(reason) = locked {
            return Ok(RemovalCheck::Blocked(if reason.is_empty() {
                "worktree is locked".to_owned()
            } else {
                format!("worktree is locked: {reason}")
            }));
        }
        if path.exists() {
            let paths = git.worktree_inspection_paths(path)?;
            let fresh_common_dir;
            let expected_common_dir = if let Some(common_dir) = clone_common_dir {
                common_dir
            } else {
                fresh_common_dir = git.common_dir(clone)?;
                fresh_common_dir.as_str()
            };
            if resolved(&paths.toplevel) != target || paths.common_dir != expected_common_dir {
                return Ok(RemovalCheck::Blocked(
                    "the directory no longer belongs to this repository".to_owned(),
                ));
            }
            let current_branch = match branch_lookup {
                BranchLookup::Listed(branch) => branch.map(str::to_owned),
                BranchLookup::QueryGit => git.current_branch(path)?,
            };
            if current_branch.is_none() {
                return Ok(RemovalCheck::Blocked(
                    "worktree is on detached HEAD; create a branch to preserve its history before removing it"
                        .to_owned(),
                ));
            }
            if Git::git_dir_has_operation_in_progress(&paths.git_dir) {
                return Ok(RemovalCheck::Blocked(
                    "a Git operation is in progress; finish or abort it before removing the worktree"
                        .to_owned(),
                ));
            }
            let index_flags = git.worktree_index_flags(path)?;
            if index_flags.has_hidden_entries {
                return Ok(RemovalCheck::Blocked(
                    "worktree has assume-unchanged or skip-worktree index flags; clear them and check for edits before removing it"
                        .to_owned(),
                ));
            }
            if paths.modules_dir.exists() || index_flags.has_submodules {
                return Ok(RemovalCheck::Blocked(
                    "worktree contains submodules; remove it manually after preserving their work"
                        .to_owned(),
                ));
            }
            return Ok(RemovalCheck::Safe { current_branch });
        }
        Ok(RemovalCheck::Safe {
            current_branch: None,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Evaluates retirement blockers from the preloaded worktrees snapshot without DB or terminal locks."
    )]
    fn retire_blocker_from_snapshot(
        &self,
        git: &Git,
        snapshot: &WorktreeDbSnapshot,
        running_terminal_streams: &HashSet<StreamId>,
        listed_repository_id: RepositoryId,
        clone_common_dir: Option<&str>,
        environment: &Environment,
        worktree: &GitWorktree,
        changed: Option<u32>,
    ) -> Result<Option<RetireBlocker>, CoreError> {
        if snapshot.preview_streams.contains(&environment.stream_id) {
            return Ok(Some(RetireBlocker::hard(
                "stop the stream's preview and clean up its resources first",
            )));
        }
        if environment.state == crate::domain::EnvironmentState::Active
            && snapshot
                .active_session_environments
                .contains(&environment.id)
        {
            return Ok(Some(RetireBlocker::hard("a session is working in it")));
        }
        let removes_folder = environment.kind == crate::domain::EnvironmentKind::Worktree;
        let path = Path::new(&environment.path);
        let mut current_branch = None;
        if removes_folder {
            let repo_id = environment
                .repository_id
                .ok_or_else(|| CoreError::invalid("A worktree requires a repository."))?;
            let repository = match snapshot.repository(repo_id) {
                Some(repository) => repository.clone(),
                None => self.repository(repo_id)?,
            };
            let clone = Path::new(&repository.clone_path);
            let common_dir = (repo_id == listed_repository_id)
                .then_some(clone_common_dir)
                .flatten();
            match Self::inspect_removal_with_git(
                git,
                clone,
                common_dir,
                path,
                worktree.locked.as_deref(),
                BranchLookup::Listed(worktree.branch.as_deref()),
            )? {
                RemovalCheck::Blocked(reason) => return Ok(Some(RetireBlocker::hard(reason))),
                RemovalCheck::Safe {
                    current_branch: branch,
                } => current_branch = branch,
            }
        }
        let mut uncommitted = 0_u32;
        if removes_folder && path.exists() {
            if current_branch.as_deref() != Some(environment.branch.as_str()) {
                return Ok(Some(RetireBlocker::hard(format!(
                    "worktree is on {} instead of {}; check out the stream's branch before retiring it",
                    current_branch.unwrap_or_else(|| "detached HEAD".to_owned()),
                    environment.branch
                ))));
            }
            uncommitted = match changed {
                Some(count) => count,
                None => git.changed_paths(path)?,
            };
        }
        let has_terminal = running_terminal_streams.contains(&environment.stream_id);
        Ok(Self::forceable_retire_blocker(has_terminal, uncommitted))
    }

    /// Why a stream's worktree can't be retired right now, if anything.
    /// Hard safety blockers are checked before forceable ones (open terminals,
    /// uncommitted changes) so `forceable` is only true when forcing can succeed.
    fn retire_blocker(
        &self,
        environment: &Environment,
    ) -> Result<Option<RetireBlocker>, CoreError> {
        if self.preview_in_use(environment.stream_id)? {
            return Ok(Some(RetireBlocker::hard(
                "stop the stream's preview and clean up its resources first",
            )));
        }
        if self
            .active_session_for_environment(environment, None)?
            .is_some()
        {
            return Ok(Some(RetireBlocker::hard("a session is working in it")));
        }
        // Stopping using a local checkout removes nothing, so changes there stay put.
        let removes_folder = environment.kind == crate::domain::EnvironmentKind::Worktree;
        let path = Path::new(&environment.path);
        let mut current_branch = None;
        if removes_folder {
            let repository = self.repository(
                environment
                    .repository_id
                    .ok_or_else(|| CoreError::invalid("A worktree requires a repository."))?,
            )?;
            let clone = Path::new(&repository.clone_path);
            match self.inspect_fresh_removal(clone, path)? {
                RemovalCheck::Blocked(reason) => return Ok(Some(RetireBlocker::hard(reason))),
                RemovalCheck::Safe {
                    current_branch: branch,
                } => current_branch = branch,
            }
        }
        let mut uncommitted = 0_u32;
        if removes_folder && path.exists() {
            if current_branch.as_deref() != Some(environment.branch.as_str()) {
                return Ok(Some(RetireBlocker::hard(format!(
                    "worktree is on {} instead of {}; check out the stream's branch before retiring it",
                    current_branch.unwrap_or_else(|| "detached HEAD".to_owned()),
                    environment.branch
                ))));
            }
            uncommitted = self.git()?.changed_paths(path)?;
        }
        let has_terminal = !self
            .terminals
            .running_for_stream(environment.stream_id)?
            .is_empty();
        Ok(Self::forceable_retire_blocker(has_terminal, uncommitted))
    }

    fn forceable_retire_blocker(has_terminal: bool, uncommitted: u32) -> Option<RetireBlocker> {
        match (has_terminal, uncommitted > 0) {
            (true, true) => Some(RetireBlocker::forceable(format!(
                "a terminal or agent is running in it, and {}",
                changes_blocker(uncommitted)
            ))),
            (true, false) => Some(RetireBlocker::forceable(
                "a terminal or agent is running in it",
            )),
            (false, true) => Some(RetireBlocker::forceable(changes_blocker(uncommitted))),
            (false, false) => None,
        }
    }

    /// After a stream is marked done: retire its worktree if that loses
    /// nothing (no running terminal or agent, no working session, no
    /// uncommitted changes; the branch always stays). Otherwise it stays, and
    /// the Worktrees page says why.
    pub(crate) fn retire_when_done(
        &self,
        actor: Actor,
        actor_device_id: Option<crate::ids::DeviceId>,
        stream_id: StreamId,
    ) -> Option<String> {
        let environment = match self
            .lock()
            .and_then(|conn| db::environment_for_stream(&conn, stream_id))
        {
            Ok(environment) => environment.filter(|environment| {
                environment.state == crate::domain::EnvironmentState::Active
                    && environment.kind != crate::domain::EnvironmentKind::Standalone
            }),
            Err(error) => return Some(format!("Could not inspect the worktree: {error}")),
        };
        let environment = environment?;
        match self.retire_blocker(&environment) {
            Ok(None) => self
                .dispatch_with_device(
                    actor,
                    actor_device_id,
                    Action::RetireEnvironment {
                        stream_id,
                        force: false,
                    },
                )
                .err()
                .map(|error| format!("Worktree retirement failed: {error}")),
            Ok(Some(blocker)) => Some(format!("Worktree retained: {}.", blocker.reason)),
            Err(error) => Some(format!("Could not check worktree retirement: {error}")),
        }
    }

    /// Remember to retry retirement once when a session was still winding
    /// down in the worktree as its stream closed (the agent that resolved
    /// it, or one closing stopped), or retry immediately if it finished
    /// between the initial retirement attempt and this call.
    pub(crate) fn defer_retirement(&self, stream_id: StreamId, session_id: SessionId) {
        let working = self
            .lock()
            .and_then(|conn| crate::sessions::store::require_session(&conn, session_id))
            .is_ok_and(|session| session.state.is_active());
        if working {
            if let Ok(mut deferred) = self.deferred_retirements.lock() {
                let _previous = deferred.insert(stream_id, session_id);
            }
        } else if let Some(detail) = self.retire_when_done(Actor::Automation, None, stream_id) {
            tracing::info!(%stream_id, %detail, "resolved stream worktree retained");
        }
    }

    /// Retry each deferred retirement once its resolving session has ended.
    pub(crate) fn retire_deferred_worktrees(&self) -> Result<(), CoreError> {
        let pending: Vec<(StreamId, SessionId)> = self
            .deferred_retirements
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .iter()
            .map(|(stream_id, session_id)| (*stream_id, *session_id))
            .collect();
        for (stream_id, session_id) in pending {
            let still_working = {
                let conn = self.lock()?;
                match crate::sessions::store::require_session(&conn, session_id) {
                    Ok(session) => session.state.is_active(),
                    Err(_missing) => false,
                }
            };
            if still_working {
                continue;
            }
            // Another session closing stopped may still be winding down.
            if let Some(next) = self.stopping_session(stream_id)? {
                if let Ok(mut deferred) = self.deferred_retirements.lock() {
                    let _previous = deferred.insert(stream_id, next.id);
                }
                continue;
            }
            if let Ok(mut deferred) = self.deferred_retirements.lock() {
                let _retry = deferred.remove(&stream_id);
            }
            let done = db::require_stream(&*self.lock()?, stream_id)
                .is_ok_and(|stream| stream.attention == Attention::Done);
            if done && let Some(detail) = self.retire_when_done(Actor::Automation, None, stream_id)
            {
                tracing::info!(%stream_id, %detail, "resolved stream worktree retained");
            }
        }
        Ok(())
    }

    pub(crate) fn repository(&self, repository_id: RepositoryId) -> Result<Repository, CoreError> {
        db::require_repository(&*self.lock()?, repository_id)
    }

    /// Sets aside every worktree of a repository that is being removed, from
    /// MergeTray's own folder: archived streams' kept worktrees and orphans,
    /// uncommitted changes and all. Worktrees outside the folder are never
    /// touched, and branches stay in the clone. Works without the clone too,
    /// from the streams' records.
    ///
    /// Nothing is deleted yet: folders are moved to the trash, and those that
    /// can't be moved are only noted. Call [`Self::finish_repository_worktrees`]
    /// once the removal commits, or [`StagedRepositoryWorktrees::restore`] if it
    /// doesn't. Fails only before anything has moved.
    pub(crate) fn stage_repository_worktrees(
        &self,
        repository: &Repository,
    ) -> Result<StagedRepositoryWorktrees, CoreError> {
        let root = resolved(&self.deps.worktrees_root);
        let trash = root.join(TRASH_DIR);
        let clone = PathBuf::from(&repository.clone_path);
        let git = self.git()?;
        let in_root =
            |path: &Path| path != root && path.starts_with(&root) && !path.starts_with(&trash);

        let mut paths: Vec<PathBuf> = Vec::new();
        let clone_readable = match git.worktrees(&clone) {
            Ok(listed) => {
                paths.extend(
                    listed
                        .into_iter()
                        .filter(|worktree| !worktree.main)
                        .map(|worktree| resolved(&worktree.path)),
                );
                true
            }
            Err(error) => {
                tracing::info!(%error, repository = %repository, "couldn't list the clone's worktrees; using stream records");
                false
            }
        };
        {
            let conn = self.lock()?;
            let mut statement = conn.prepare(
                "SELECT path FROM environments WHERE repository_id = ?1 AND kind = 'worktree'",
            )?;
            let recorded = statement
                .query_map(rusqlite::params![repository.id], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            paths.extend(recorded.iter().map(|path| resolved(Path::new(path))));
        }
        let mut seen = HashSet::new();
        paths.retain(|path| in_root(path) && path.exists() && seen.insert(path.clone()));

        let mut staged = StagedRepositoryWorktrees {
            clone,
            clone_readable,
            moved: Vec::new(),
            in_place: Vec::new(),
        };
        for path in paths {
            let name = path
                .file_name()
                .map_or_else(|| "worktree".into(), |name| name.to_string_lossy());
            let target = trash.join(format!("{name}-{}", uuid::Uuid::new_v4().simple()));
            let renamed = crate::fs_security::ensure_private_dir(&trash)
                .and_then(|()| std::fs::rename(&path, &target));
            match renamed {
                Ok(()) => staged.moved.push((path, target)),
                Err(error) => {
                    tracing::info!(%error, path = %path.display(), "couldn't move a worktree to the trash; it will be removed in place");
                    staged.in_place.push(path);
                }
            }
        }
        Ok(staged)
    }

    /// Deletes worktrees set aside by [`Self::stage_repository_worktrees`],
    /// once the repository's removal has committed. Keeps going past failures,
    /// logging each, since the removal can no longer be undone.
    pub(crate) fn finish_repository_worktrees(&self, staged: StagedRepositoryWorktrees) {
        let StagedRepositoryWorktrees {
            clone,
            clone_readable,
            moved,
            in_place,
        } = staged;
        let git = if clone_readable {
            match self.git() {
                Ok(git) => Some(git),
                Err(error) => {
                    tracing::warn!(%error, "couldn't run git to clean up a removed repository's worktrees");
                    None
                }
            }
        } else {
            None
        };
        for path in &in_place {
            let removed_by_git = git.as_ref().is_some_and(|git| {
                git.remove_worktree(&clone, path, true)
                    .inspect_err(|error| {
                        tracing::info!(%error, path = %path.display(), "git wouldn't remove a worktree; deleting its folder");
                    })
                    .is_ok()
            });
            if !removed_by_git && let Err(error) = remove_trash_entry(path) {
                tracing::warn!(%error, path = %path.display(), "couldn't delete a removed repository's worktree");
            }
        }
        if let Some(git) = &git
            && !(moved.is_empty() && in_place.is_empty())
            && let Err(error) = git.prune_worktrees(&clone)
        {
            tracing::warn!(%error, "couldn't prune a removed repository's worktree records");
        }
        empty_trash_later(moved.into_iter().map(|(_original, trash)| trash).collect());
    }

    /// Removes a worktree no stream uses, from MergeTray's folder, when it has
    /// no uncommitted changes (or discarding them when `force` is set). Its branch stays.
    pub(crate) fn remove_worktree(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        path: &str,
        force: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let repository = self.repository(repository_id)?;
        let git = self.git()?;
        let clone = PathBuf::from(&repository.clone_path);
        let target = resolved(Path::new(path));
        let root = resolved(&self.deps.worktrees_root);
        if !target.starts_with(&root) || target == root {
            return Err(CoreError::invalid(
                "MergeTray only removes worktrees in its own worktrees folder.",
            ));
        }
        let known = git
            .worktrees(&clone)?
            .into_iter()
            .any(|worktree| !worktree.main && resolved(&worktree.path) == target);
        if !known {
            return Err(CoreError::invalid(format!(
                "{} isn't a worktree of {}.",
                target.display(),
                repository
            )));
        }
        let in_use = db::active_environments(&*self.lock()?)?
            .iter()
            .any(|environment| resolved(Path::new(&environment.path)) == target);
        if in_use {
            return Err(CoreError::invalid(
                "A stream uses this worktree. Retire it from the stream instead.",
            ));
        }
        if !force {
            let changed = git.changed_paths(&target)?;
            if changed > 0 {
                return Err(CoreError::Conflict {
                    message: format!(
                        "This worktree has {}. Commit or discard them first.",
                        changes_blocker(changed)
                    ),
                    stream_id: None,
                    repository_id: Some(repository_id),
                });
            }
        }
        self.discard_worktree(&clone, &target, force)?;
        let path = target.display().to_string();
        self.commit(id, |tx| {
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::WorktreeRemoved { path: path.clone() },
                ),
            )?;
            Ok(ActionOutcome::WorktreeRemoved { repository, path })
        })
    }

    /// Forgets git's records of a repository's worktrees whose folders are gone.
    pub(crate) fn prune_worktrees(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
    ) -> Result<ActionOutcome, CoreError> {
        let repository = self.repository(repository_id)?;
        let git = self.git()?;
        let clone = PathBuf::from(&repository.clone_path);
        let missing = |git: &Git| -> Result<u32, CoreError> {
            let count = git
                .worktrees(&clone)?
                .iter()
                .filter(|worktree| !worktree.main && (worktree.prunable || !worktree.path.exists()))
                .count();
            Ok(u32::try_from(count).unwrap_or(u32::MAX))
        };
        let before = missing(&git)?;
        git.prune_worktrees(&clone)?;
        let pruned = before.saturating_sub(missing(&git)?);
        self.commit(id, |tx| {
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    Some(repository_id),
                    EventPayload::WorktreesPruned { pruned },
                ),
            )?;
            Ok(ActionOutcome::WorktreesPruned { repository, pruned })
        })
    }

    /// Cleans every worktree the Worktrees view currently reports as safe
    /// (and, when `force` is true, finished/orphaned ones blocked only by
    /// running terminals or uncommitted changes).
    pub(crate) fn clean_up_worktrees(
        &self,
        id: ActionId,
        actor: Actor,
        force: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let entries = self.worktrees()?.entries;
        let mut cleaned = 0_u32;
        let mut repositories_to_prune = Vec::new();

        for entry in entries {
            let entry_force = match entry.blocker {
                None => false,
                Some(_) if force && entry.force_cleanable => true,
                Some(_) => continue,
            };
            let action = match (entry.kind, entry.stream, entry.repository_id) {
                (WorktreeKind::Finished | WorktreeKind::Missing, Some(stream), _) => {
                    Some(Action::RetireEnvironment {
                        stream_id: stream.id,
                        force: entry_force,
                    })
                }
                (WorktreeKind::Orphaned, _, Some(repository_id)) => Some(Action::RemoveWorktree {
                    repository_id,
                    path: entry.path,
                    force: entry_force,
                }),
                (WorktreeKind::Missing, None, Some(repository_id)) => {
                    if !repositories_to_prune.contains(&repository_id) {
                        repositories_to_prune.push(repository_id);
                    }
                    cleaned = cleaned.saturating_add(1);
                    None
                }
                _ => None,
            };
            if let Some(action) = action {
                let _outcome = self.dispatch(actor, action)?;
                cleaned = cleaned.saturating_add(1);
            }
        }
        for repository_id in repositories_to_prune {
            let _outcome = self.dispatch(actor, Action::PruneWorktrees { repository_id })?;
        }

        self.commit(id, |_tx| Ok(ActionOutcome::WorktreesCleanedUp { cleaned }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    fn current_user_name() -> String {
        nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .unwrap()
            .unwrap()
            .name
    }

    #[cfg(target_os = "macos")]
    fn run_tool(program: &str, args: &[&str]) {
        let _output = crate::tools::process::Invocation::new(Path::new(program), "/usr/bin:/bin")
            .args(args.iter().copied())
            .run()
            .unwrap();
    }

    #[cfg(target_os = "macos")]
    fn has_acl(path: &Path) -> bool {
        let output = crate::tools::process::Invocation::new(Path::new("/bin/ls"), "/usr/bin:/bin")
            .args(["-lde", path.to_str().unwrap()])
            .run()
            .unwrap();
        output.stdout.contains("deny delete")
    }

    #[cfg(target_os = "macos")]
    fn create_protected_trash_fixture(
        root: &Path,
        outside_file: &Path,
        user: &str,
    ) -> (PathBuf, Vec<PathBuf>, PathBuf, PathBuf) {
        let entry = root.join("discarded-wt");
        let node_modules = entry.join("node_modules");
        let pkg = node_modules.join("pkg");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("index.js"), "module.exports = {}").unwrap();

        let inherited = node_modules.join("inherited");
        std::fs::create_dir(&inherited).unwrap();
        run_tool(
            "/bin/chmod",
            &[
                "+a",
                &format!("{user} deny delete,file_inherit,directory_inherit"),
                inherited.to_str().unwrap(),
            ],
        );
        let inherited_sub = inherited.join("deep");
        std::fs::create_dir(&inherited_sub).unwrap();
        let inherited_file = inherited_sub.join("leaf.txt");
        std::fs::write(&inherited_file, "inherited").unwrap();

        let fortress = entry.join("fortress");
        std::fs::create_dir(&fortress).unwrap();
        std::fs::write(fortress.join("inside.txt"), "inside").unwrap();
        run_tool(
            "/bin/chmod",
            &[
                "+a",
                &format!("{user} deny list,search,delete,delete_child"),
                fortress.to_str().unwrap(),
            ],
        );
        std::fs::set_permissions(&fortress, Permissions::from_mode(0o000)).unwrap();
        run_tool("/usr/bin/chflags", &["uchg", fortress.to_str().unwrap()]);

        let ext_link = node_modules.join("ext-link");
        std::os::unix::fs::symlink(outside_file, &ext_link).unwrap();
        run_tool(
            "/bin/chmod",
            &[
                "-h",
                "+a",
                &format!("{user} deny delete"),
                ext_link.to_str().unwrap(),
            ],
        );
        run_tool(
            "/usr/bin/chflags",
            &["-h", "uchg", ext_link.to_str().unwrap()],
        );

        run_tool(
            "/bin/chmod",
            &[
                "+a",
                &format!("{user} deny delete"),
                node_modules.to_str().unwrap(),
            ],
        );

        (
            entry,
            vec![node_modules, inherited, inherited_sub, inherited_file],
            fortress,
            ext_link,
        )
    }

    #[test]
    fn chunk_paths_respects_count_and_byte_limits() {
        let items = ["aaaa", "bbbb", "cccc", "dddd", "eeee"];
        let by_count = chunk_paths(&items, 2, 1024);
        assert_eq!(by_count, vec![&items[0..2], &items[2..4], &items[4..5]]);

        let by_bytes = chunk_paths(&items, 10, 9);
        assert_eq!(by_bytes, vec![&items[0..2], &items[2..4], &items[4..5]]);

        // A single entry exceeding max_bytes still makes forward progress.
        let oversized = ["0123456789", "ab"];
        let single = chunk_paths(&oversized, 10, 5);
        assert_eq!(single, vec![&oversized[0..1], &oversized[1..2]]);

        assert!(chunk_paths(&[], 10, 10).is_empty());
    }

    #[test]
    fn remove_trash_entry_handles_missing_and_non_dir_entries() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        remove_trash_entry(&missing).unwrap();

        let file = dir.path().join("stray.txt");
        std::fs::write(&file, "hello").unwrap();
        remove_trash_entry(&file).unwrap();
        assert!(!file.exists());

        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let outside_file = outside.join("keep.txt");
        std::fs::write(&outside_file, "keep").unwrap();
        let link = dir.path().join("link-to-outside");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        remove_trash_entry(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert!(outside_file.exists());
    }

    #[test]
    fn remove_trash_entry_removes_read_only_nested_directories_without_touching_symlink_targets() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let outside_file = outside.join("keep.txt");
        std::fs::write(&outside_file, "keep").unwrap();
        std::fs::set_permissions(&outside_file, Permissions::from_mode(0o400)).unwrap();

        let entry = dir.path().join("discarded-wt");
        let nested = entry.join("node_modules/pkg/sub");
        std::fs::create_dir_all(&nested).unwrap();
        let nested_file = nested.join("index.js");
        std::fs::write(&nested_file, "export {}").unwrap();
        std::fs::set_permissions(&nested_file, Permissions::from_mode(0o444)).unwrap();
        std::os::unix::fs::symlink(&outside_file, entry.join("node_modules/ext-file")).unwrap();
        std::os::unix::fs::symlink(&outside, entry.join("node_modules/ext-dir")).unwrap();

        let unreadable = entry.join("unreadable");
        std::fs::create_dir(&unreadable).unwrap();
        std::fs::write(unreadable.join("secret.txt"), "x").unwrap();

        std::fs::set_permissions(&nested, Permissions::from_mode(0o555)).unwrap();
        std::fs::set_permissions(
            entry.join("node_modules/pkg"),
            Permissions::from_mode(0o555),
        )
        .unwrap();
        std::fs::set_permissions(entry.join("node_modules"), Permissions::from_mode(0o555))
            .unwrap();
        std::fs::set_permissions(&unreadable, Permissions::from_mode(0o000)).unwrap();

        let result = remove_trash_entry(&entry);

        // Restore permissions on failure so tempdir cleanup succeeds cleanly.
        if entry.exists() {
            let _restored = std::fs::set_permissions(&unreadable, Permissions::from_mode(0o700));
            let _restored =
                std::fs::set_permissions(entry.join("node_modules"), Permissions::from_mode(0o700));
            let _restored = std::fs::set_permissions(
                entry.join("node_modules/pkg"),
                Permissions::from_mode(0o700),
            );
            let _restored = std::fs::set_permissions(&nested, Permissions::from_mode(0o700));
        }
        result.unwrap();

        assert!(!entry.exists());
        assert!(outside_file.exists());
        assert_eq!(
            std::fs::symlink_metadata(&outside_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o400
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn remove_trash_entry_clears_acls_and_immutable_flags_without_following_symlinks() {
        let user = current_user_name();
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        let outside_file = outside.join("protected.txt");
        std::fs::write(&outside_file, "do not touch").unwrap();
        run_tool(
            "/bin/chmod",
            &[
                "+a",
                &format!("{user} deny delete"),
                outside_file.to_str().unwrap(),
            ],
        );
        run_tool(
            "/usr/bin/chflags",
            &["uchg", outside_file.to_str().unwrap()],
        );

        let (entry, acl_paths, fortress, ext_link) =
            create_protected_trash_fixture(dir.path(), &outside_file, &user);

        let result = remove_trash_entry(&entry);

        // Always unlock outside_file before asserting so tempdir drops cleanly.
        let outside_still_exists = outside_file.exists();
        let outside_still_has_acl = has_acl(&outside_file);
        let outside_flags = std::os::macos::fs::MetadataExt::st_flags(
            &std::fs::symlink_metadata(&outside_file).unwrap(),
        );
        run_tool(
            "/usr/bin/chflags",
            &["nouchg", outside_file.to_str().unwrap()],
        );
        run_tool("/bin/chmod", &["-N", outside_file.to_str().unwrap()]);

        if entry.exists() {
            let paths: Vec<&str> = acl_paths.iter().filter_map(|p| p.to_str()).collect();
            run_macos_unlock(
                "/usr/bin/chflags",
                &["-h", "nouchg"],
                &[ext_link.to_str().unwrap(), fortress.to_str().unwrap()],
            );
            run_macos_unlock("/bin/chmod", &["-h", "-N"], &[ext_link.to_str().unwrap()]);
            run_macos_unlock("/bin/chmod", &["-N"], &[fortress.to_str().unwrap()]);
            let _cleared = std::fs::set_permissions(&fortress, Permissions::from_mode(0o700));
            run_macos_unlock("/bin/chmod", &["-N"], &paths);
        }

        result.unwrap();
        assert!(!entry.exists());
        assert!(outside_still_exists);
        assert!(
            outside_still_has_acl,
            "symlink target ACL must be untouched"
        );
        assert_ne!(
            outside_flags & UF_IMMUTABLE,
            0,
            "symlink target uchg flag must be untouched"
        );
    }

    #[test]
    fn worktrees_snapshot_skips_historical_pr_json_and_batches_lookups() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU64, Ordering};

        let mut conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();

        // 400 streams (20 active environments, 380 retired/historical), 400 heavy PR snapshots,
        // 2 active previews, and 2 active sessions.
        let heavy_body = "x".repeat(16 * 1024);
        conn.execute_batch(&format!(
            "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
             VALUES ('00000000-0000-7000-7000-000000000001', 'acme', 'widgets', '/tmp/acme-widgets', 'main', 1);

             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i),
                    '00000000-0000-7000-7000-000000000001',
                    'Stream ' || i, '', 'user',
                    CASE WHEN i <= 15 THEN 'active' ELSE 'done' END,
                    i * 10, i * 10
             FROM n;

             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at)
             SELECT printf('00000000-0000-7000-e000-%012d', i),
                    printf('00000000-0000-7000-8000-%012d', i),
                    '00000000-0000-7000-7000-000000000001',
                    'worktree',
                    '/tmp/wt-' || i,
                    'branch-' || i,
                    'origin/main',
                    'abc123',
                    CASE WHEN i <= 20 THEN 'active' ELSE 'retired' END,
                    i * 10,
                    CASE WHEN i <= 20 THEN NULL ELSE i * 10 + 1 END
             FROM n;

             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
             SELECT printf('00000000-0000-7000-c000-%012d', i),
                    printf('00000000-0000-7000-8000-%012d', i),
                    'acme', 'widgets', i,
                    CASE WHEN i <= 10 THEN 'open' WHEN i % 2 = 0 THEN 'merged' ELSE 'closed' END,
                    '{{\"notEvenValidJson\":true,\"body\":\"{heavy_body}\"}}',
                    i * 10, i * 10
             FROM n;

             INSERT INTO stream_previews (stream_id, server_id, terminal_id, cwd, branch, teardown_command, cleanup_error, url)
             VALUES ('00000000-0000-7000-8000-000000000001', '00000000-0000-7000-5000-000000000001', 't1', '/tmp/wt-1', 'branch-1', '', '', ''),
                    ('00000000-0000-7000-8000-000000000002', '00000000-0000-7000-5000-000000000001', 't2', '/tmp/wt-2', 'branch-2', '', '', '');

             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
             VALUES ('00000000-0000-7000-a000-000000000001', '00000000-0000-7000-8000-000000000003', '00000000-0000-7000-e000-000000000003', 'codex', 'th-1', 'S1', '', 'working', 1, 1),
                    ('00000000-0000-7000-a000-000000000002', '00000000-0000-7000-8000-000000000004', '00000000-0000-7000-e000-000000000004', 'codex', 'th-2', 'S2', '', 'idle', 1, 1);"
        ))
        .unwrap();

        let steps = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&steps);
        conn.progress_handler(
            1000,
            Some(move || {
                let _previous = counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        let snapshot = WorktreeDbSnapshot::load(&conn).unwrap();
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        let vm_ksteps = steps.load(Ordering::Relaxed);

        assert_eq!(snapshot.repositories.len(), 1);
        assert_eq!(snapshot.environments_by_path.len(), 20);
        assert_eq!(snapshot.streams.len(), 20);
        assert_eq!(snapshot.pull_states.len(), 20);
        let s1 = StreamId::parse("00000000-0000-7000-8000-000000000001").unwrap();
        let s11 = StreamId::parse("00000000-0000-7000-8000-000000000011").unwrap();
        let s12 = StreamId::parse("00000000-0000-7000-8000-000000000012").unwrap();
        assert_eq!(
            snapshot.pull_states.get(&s1).map(Vec::as_slice),
            Some(&[PullRequestState::Open][..])
        );
        assert_eq!(
            snapshot.pull_states.get(&s11).map(Vec::as_slice),
            Some(&[PullRequestState::Closed][..])
        );
        assert_eq!(
            snapshot.pull_states.get(&s12).map(Vec::as_slice),
            Some(&[PullRequestState::Merged][..])
        );
        assert!(snapshot.preview_streams.contains(&s1));
        assert!(!snapshot.preview_streams.contains(&s11));
        let e3 = EnvironmentId::parse("00000000-0000-7000-e000-000000000003").unwrap();
        let e4 = EnvironmentId::parse("00000000-0000-7000-e000-000000000004").unwrap();
        assert!(snapshot.active_session_environments.contains(&e3));
        assert!(!snapshot.active_session_environments.contains(&e4));
        assert!(
            vm_ksteps < 10,
            "WorktreeDbSnapshot::load took {vm_ksteps}k VM steps over 400 heavy PRs"
        );
    }
}
