//! Worktree cleanup: what's on disk and in git, set against what streams use.
//!
//! Worktrees outlive their need: a stream is marked done with its worktree
//! still there, or a folder outlives its records (a database reset, a failed
//! creation, the dev and release apps using separate folders). This finds
//! them and removes only what loses nothing: never uncommitted work, never a
//! worktree outside MergeTray's own folder, and only through actions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;
use ts_rs::TS;

use crate::actions::{Action, ActionOutcome, Actor};
use crate::db;
use crate::domain::{Attention, Environment, Repository};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, RepositoryId, SessionId, StreamId};
use crate::pulls::PullRequestState;
use crate::pulls::store as pull_store;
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
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorktreeStream {
    pub id: StreamId,
    pub title: String,
    pub attention: Attention,
}

#[derive(Debug, Clone, Serialize, TS)]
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

#[derive(Debug, Clone, Serialize, TS)]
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

/// Deletes discarded worktrees' files, off the caller's thread.
fn empty_trash_later(folders: Vec<PathBuf>) {
    if folders.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("worktree-trash".to_owned())
        .spawn(move || {
            for folder in folders {
                if let Err(error) = std::fs::remove_dir_all(&folder) {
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

fn worktree_changes(git: &Git<'_>, path: &Path) -> (Option<u32>, Option<String>) {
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

impl Core {
    /// Every worktree MergeTray can see, with Git's cleanup protections and errors.
    pub fn worktrees(&self) -> Result<WorktreesView, CoreError> {
        let root = resolved(&self.deps.worktrees_root);
        let (repositories, environments, streams, pull_requests) = {
            let conn = self.lock()?;
            let environments = db::active_environments(&conn)?;
            let mut streams = Vec::new();
            for environment in &environments {
                if let Some(stream) = db::load_stream(&conn, environment.stream_id)? {
                    streams.push(stream);
                }
            }
            (
                db::all_repositories(&conn)?,
                environments,
                streams,
                pull_store::all(&conn)?,
            )
        };
        let git = self.git()?;
        let mut entries = Vec::new();
        let mut problems = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();

        let stream_of = |environment: &Environment| {
            streams
                .iter()
                .find(|stream| stream.id == environment.stream_id)
        };
        for repository in &repositories {
            let clone = Path::new(&repository.clone_path);
            let listed = match git.worktrees(clone) {
                Ok(listed) => listed,
                Err(error) => {
                    problems.push(format!("{repository}: {error}"));
                    continue;
                }
            };
            let inspect = |worktree: &GitWorktree| {
                let path = resolved(&worktree.path);
                let environment = environments
                    .iter()
                    .find(|environment| resolved(Path::new(&environment.path)) == path);
                let stream = environment.and_then(stream_of);
                let exists = path.exists();
                let (changed, inspection_error) = worktree_changes(&git, &path);
                let kind = if worktree.prunable || !exists {
                    WorktreeKind::Missing
                } else if let Some(stream) = stream {
                    let states: Vec<PullRequestState> = pull_requests
                        .iter()
                        .filter(|pr| pr.stream_id == stream.id)
                        .map(|pr| pr.snapshot.state)
                        .collect();
                    if finished(stream.attention, &states) {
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
                    None => self.entry_blocker(kind, environment, clone, &path, worktree, changed),
                };
                WorktreeEntry {
                    path: path.display().to_string(),
                    kind,
                    repository_id: Some(repository.id),
                    repository: Some(repository.to_string()),
                    branch: worktree.branch.clone(),
                    stream: stream.map(|stream| WorktreeStream {
                        id: stream.id,
                        title: stream.title.clone(),
                        attention: stream.attention,
                    }),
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

    fn entry_blocker(
        &self,
        kind: WorktreeKind,
        environment: Option<&Environment>,
        clone: &Path,
        path: &Path,
        worktree: &GitWorktree,
        changed: Option<u32>,
    ) -> (Option<String>, bool) {
        match (kind, environment) {
            (
                WorktreeKind::InUse | WorktreeKind::Finished | WorktreeKind::Missing,
                Some(environment),
            ) => match self.retire_blocker(environment, Some(worktree), changed) {
                Ok(Some(blocker)) => (
                    Some(blocker.reason),
                    kind == WorktreeKind::Finished && blocker.forceable,
                ),
                Ok(None) => (None, false),
                Err(error) => (Some(error.to_string()), false),
            },
            (WorktreeKind::Orphaned | WorktreeKind::Missing, _) => {
                match self.inspect_removal(clone, path, worktree.locked.as_deref()) {
                    Ok(Some(reason)) => (Some(reason), false),
                    Ok(None) => {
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
        let target = resolved(path);
        let worktree = self
            .git()?
            .worktrees(clone)?
            .into_iter()
            .find(|worktree| resolved(&worktree.path) == target);
        self.inspect_removal(
            clone,
            path,
            worktree.as_ref().and_then(|tree| tree.locked.as_deref()),
        )
    }

    /// Reuse the view's inventory; mutations always fetch a fresh inventory above.
    fn inspect_removal(
        &self,
        clone: &Path,
        path: &Path,
        locked: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        let git = self.git()?;
        let target = resolved(path);
        if let Some(reason) = locked {
            return Ok(Some(if reason.is_empty() {
                "worktree is locked".to_owned()
            } else {
                format!("worktree is locked: {reason}")
            }));
        }
        if path.exists() {
            if resolved(&git.toplevel(path)?) != target
                || git.common_dir(path)? != git.common_dir(clone)?
            {
                return Ok(Some(
                    "the directory no longer belongs to this repository".to_owned(),
                ));
            }
            if git.current_branch(path)?.is_none() {
                return Ok(Some("worktree is on detached HEAD; create a branch to preserve its history before removing it".to_owned()));
            }
            if git.has_operation_in_progress(path)? {
                return Ok(Some(
                    "a Git operation is in progress; finish or abort it before removing the worktree"
                        .to_owned(),
                ));
            }
            if git.has_hidden_index_entries(path)? {
                return Ok(Some(
                    "worktree has assume-unchanged or skip-worktree index flags; clear them and check for edits before removing it"
                        .to_owned(),
                ));
            }
            if git.has_submodules(path)? {
                return Ok(Some(
                    "worktree contains submodules; remove it manually after preserving their work"
                        .to_owned(),
                ));
            }
        }
        Ok(None)
    }

    /// Why a stream's worktree can't be retired right now, if anything.
    /// Hard safety blockers are checked before forceable ones (open terminals,
    /// uncommitted changes) so `forceable` is only true when forcing can succeed.
    fn retire_blocker(
        &self,
        environment: &Environment,
        worktree: Option<&GitWorktree>,
        changed: Option<u32>,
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
        if removes_folder {
            let repository = self.repository(
                environment
                    .repository_id
                    .ok_or_else(|| CoreError::invalid("A worktree requires a repository."))?,
            )?;
            let clone = Path::new(&repository.clone_path);
            let blocker = match worktree {
                Some(tree) => self.inspect_removal(clone, path, tree.locked.as_deref())?,
                None => self.worktree_removal_blocker(clone, path)?,
            };
            if let Some(reason) = blocker {
                return Ok(Some(RetireBlocker::hard(reason)));
            }
        }
        let mut uncommitted = 0_u32;
        if removes_folder && path.exists() {
            let current = self.git()?.current_branch(path)?;
            if current.as_deref() != Some(environment.branch.as_str()) {
                return Ok(Some(RetireBlocker::hard(format!(
                    "worktree is on {} instead of {}; check out the stream's branch before retiring it",
                    current.unwrap_or_else(|| "detached HEAD".to_owned()),
                    environment.branch
                ))));
            }
            uncommitted = match changed {
                Some(count) => count,
                None => self.git()?.changed_paths(path)?,
            };
        }
        let has_terminal = !self
            .terminals
            .running_for_stream(environment.stream_id)?
            .is_empty();
        match (has_terminal, uncommitted > 0) {
            (true, true) => Ok(Some(RetireBlocker::forceable(format!(
                "a terminal or agent is running in it, and {}",
                changes_blocker(uncommitted)
            )))),
            (true, false) => Ok(Some(RetireBlocker::forceable(
                "a terminal or agent is running in it",
            ))),
            (false, true) => Ok(Some(RetireBlocker::forceable(changes_blocker(uncommitted)))),
            (false, false) => Ok(None),
        }
    }

    /// After a stream is marked done: retire its worktree if that loses
    /// nothing (no running terminal or agent, no working session, no
    /// uncommitted changes; the branch always stays). Otherwise it stays, and
    /// the Worktrees page says why.
    pub(crate) fn retire_when_done(&self, actor: Actor, stream_id: StreamId) -> Option<String> {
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
        match self.retire_blocker(&environment, None, None) {
            Ok(None) => self
                .dispatch(
                    actor,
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

    /// Remember to retry retirement once when an agent resolved its own
    /// stream while still working in the worktree.
    pub(crate) fn defer_retirement(&self, stream_id: StreamId, session_id: SessionId) {
        let working = self
            .lock()
            .and_then(|conn| crate::sessions::store::require_session(&conn, session_id))
            .is_ok_and(|session| session.state.is_active());
        if working && let Ok(mut deferred) = self.deferred_retirements.lock() {
            let _previous = deferred.insert(stream_id, session_id);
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
            if let Ok(mut deferred) = self.deferred_retirements.lock() {
                let _retry = deferred.remove(&stream_id);
            }
            let done = db::require_stream(&*self.lock()?, stream_id)
                .is_ok_and(|stream| stream.attention == Attention::Done);
            if done && let Some(detail) = self.retire_when_done(Actor::Automation, stream_id) {
                tracing::info!(%stream_id, %detail, "resolved stream worktree retained");
            }
        }
        Ok(())
    }

    pub(crate) fn repository(&self, repository_id: RepositoryId) -> Result<Repository, CoreError> {
        db::require_repository(&*self.lock()?, repository_id)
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
        let missing = |git: &Git<'_>| -> Result<u32, CoreError> {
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
