//! Environment and terminal actions, plus the terminal I/O that sits beside the
//! action interface (input, resize, and attaching a viewer are high-volume and
//! not logged).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::actions::{ActionOutcome, RepositoryCommand};
use crate::db;
use crate::device::DeviceIdentity;
use crate::domain::{
    Environment, EnvironmentKind, EnvironmentState, Repository, Stream, TerminalEndReason,
    TerminalSession,
};
use crate::environments::{self, EnvironmentHealth};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, EnvironmentId, RepositoryId, StreamId, TerminalId};
use crate::service::Core;
use crate::terminals::{Attachment, SpawnRequest, TerminalEvent, TerminalSink};
use crate::tools::git::{Git, GitWorktree};

/// Coordinates in-flight environment preparation with repository removal.
#[derive(Debug, Default)]
pub(crate) struct PreparingState {
    streams: HashMap<StreamId, Option<RepositoryId>>,
    removing_repositories: HashSet<RepositoryId>,
}

/// Removes a stream from the "being prepared" set when dropped.
pub(crate) struct PreparingGuard<'a> {
    core: &'a Core,
    stream_id: StreamId,
}

impl Drop for PreparingGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut preparing) = self.core.preparing.lock() {
            let _removed = preparing.streams.remove(&self.stream_id);
        }
    }
}

/// Removes a repository from the "being removed" set when dropped.
pub(crate) struct RemovingRepositoryGuard<'a> {
    core: &'a Core,
    repository_id: RepositoryId,
}

impl Drop for RemovingRepositoryGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut preparing) = self.core.preparing.lock() {
            let _removed = preparing.removing_repositories.remove(&self.repository_id);
        }
    }
}

/// How a new worktree's branch comes to be.
enum Start {
    /// A new branch for the stream, from this commit.
    New(String),
    /// A branch that already exists locally.
    Existing,
    /// A new local branch following this remote branch.
    Tracking(String),
}

fn resolve_base(git: &Git, clone: &Path, base_ref: &str) -> Result<String, CoreError> {
    git.resolve_commit(clone, base_ref)?.ok_or_else(|| {
        CoreError::invalid(format!(
            "The base {base_ref} has no commit in this repository. Create a commit on that branch before creating a worktree."
        ))
    })
}

fn require_clone(repository: &Repository) -> Result<(), CoreError> {
    if Path::new(&repository.clone_path).exists() {
        Ok(())
    } else {
        Err(CoreError::invalid(format!(
            "The folder for {} is missing from {}. Restore it there.",
            repository, repository.clone_path
        )))
    }
}

/// Refuses a folder that another stream's active environment uses: two
/// streams in one folder would edit the same files.
fn refuse_if_in_use(
    conn: &rusqlite::Connection,
    environment: &Environment,
) -> Result<(), CoreError> {
    let Some(other) = db::active_environment_at(conn, &environment.path)?
        .filter(|other| other.stream_id != environment.stream_id)
    else {
        return Ok(());
    };
    let title = db::load_stream(conn, other.stream_id)?.map_or_else(
        || "Another stream".to_owned(),
        |stream| format!("\u{201c}{}\u{201d}", stream.title),
    );
    Err(CoreError::Conflict {
        message: format!(
            "{title} is working in {}. Release its folder before checking out here.",
            environment.path
        ),
        stream_id: Some(other.stream_id),
        repository_id: environment.repository_id,
    })
}

/// Where `branch` is already checked out for the clone at `clone`, if
/// anywhere. Forgets worktrees whose folders are gone first, so a deleted
/// one doesn't hold the branch.
fn existing_checkout(
    git: &Git,
    clone: &Path,
    branch: &str,
) -> Result<Option<GitWorktree>, CoreError> {
    git.prune_worktrees(clone)?;
    Ok(git
        .worktrees(clone)?
        .into_iter()
        .find(|worktree| !worktree.prunable && worktree.branch.as_deref() == Some(branch)))
}

/// Checks that `clone` is the top of a git worktree.
fn require_toplevel(git: &Git, clone: &Path) -> Result<(), CoreError> {
    if git.toplevel(clone)?.canonicalize()? != clone.canonicalize()? {
        return Err(CoreError::invalid(
            "The directory is not the top of a git worktree.",
        ));
    }
    Ok(())
}

fn path_text(path: &Path) -> Result<String, CoreError> {
    path.to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| CoreError::invalid("Worktree paths must be valid UTF-8."))
}

impl Core {
    pub(crate) fn git(&self) -> Result<Git, CoreError> {
        Ok(self.deps.tools.git()?)
    }

    pub(crate) fn begin_preparing(
        &self,
        stream_id: StreamId,
    ) -> Result<PreparingGuard<'_>, CoreError> {
        self.begin_preparing_in_repository(stream_id, None)
    }

    pub(crate) fn begin_preparing_in_repository(
        &self,
        stream_id: StreamId,
        repository_id: Option<RepositoryId>,
    ) -> Result<PreparingGuard<'_>, CoreError> {
        let mut preparing = self
            .preparing
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        if let Some(repo_id) = repository_id
            && preparing.removing_repositories.contains(&repo_id)
        {
            return Err(CoreError::Conflict {
                message: "This repository is being removed.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: Some(repo_id),
            });
        }
        if preparing.streams.contains_key(&stream_id) {
            return Err(CoreError::Conflict {
                message: "This stream's working environment is already being prepared.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: None,
            });
        }
        let _previous = preparing.streams.insert(stream_id, repository_id);
        Ok(PreparingGuard {
            core: self,
            stream_id,
        })
    }

    /// Whether the stream's working environment is being prepared right now.
    pub(crate) fn is_preparing(&self, stream_id: StreamId) -> Result<bool, CoreError> {
        let preparing = self
            .preparing
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        Ok(preparing.streams.contains_key(&stream_id))
    }

    pub(crate) fn begin_removing_repository(
        &self,
        repository_id: RepositoryId,
    ) -> Result<RemovingRepositoryGuard<'_>, CoreError> {
        let mut preparing = self
            .preparing
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        if preparing.removing_repositories.contains(&repository_id) {
            return Err(CoreError::Conflict {
                message: "This repository is already being removed.".to_owned(),
                stream_id: None,
                repository_id: Some(repository_id),
            });
        }
        if preparing
            .streams
            .values()
            .any(|&repo| repo == Some(repository_id))
        {
            return Err(CoreError::Conflict {
                message: "A worktree is currently being prepared for this repository. Wait for it to finish before removing the repository.".to_owned(),
                stream_id: None,
                repository_id: Some(repository_id),
            });
        }
        let _inserted = preparing.removing_repositories.insert(repository_id);
        Ok(RemovingRepositoryGuard {
            core: self,
            repository_id,
        })
    }

    /// The stream and its repository; `without` explains a stream that has none.
    pub(crate) fn stream_and_repository(
        &self,
        stream_id: StreamId,
        without: &str,
    ) -> Result<(Stream, Repository), CoreError> {
        let conn = self.lock()?;
        let stream = db::require_stream(&conn, stream_id)?;
        let repository_id = stream
            .repository_id
            .ok_or_else(|| CoreError::invalid(without))?;
        let repository = db::require_repository(&conn, repository_id)?;
        Ok((stream, repository))
    }

    /// The stream and its repository, requiring a repository with a usable clone.
    fn stream_with_repository(
        &self,
        stream_id: StreamId,
    ) -> Result<(Stream, Repository), CoreError> {
        let (stream, repository) =
            self.stream_and_repository(stream_id, "This action requires a repository.")?;
        require_clone(&repository)?;
        Ok((stream, repository))
    }

    /// A local checkout environment for `stream_id`, on the branch the
    /// repository's clone has checked out now. Not yet recorded.
    pub(crate) fn plan_local_checkout(
        &self,
        stream_id: StreamId,
        repository: &Repository,
    ) -> Result<Environment, CoreError> {
        require_clone(repository)?;
        let git = self.git()?;
        let clone = Path::new(&repository.clone_path);
        require_toplevel(&git, clone)?;
        let branch = git.current_branch(clone)?.ok_or_else(|| {
            CoreError::invalid(format!(
                "{} isn't on a branch. Check one out there first.",
                repository.clone_path
            ))
        })?;
        let base_commit = resolve_base(&git, clone, "HEAD")?;
        Ok(Environment {
            id: EnvironmentId::generate(),
            stream_id,
            repository_id: Some(repository.id),
            kind: EnvironmentKind::LocalCheckout,
            path: path_text(&clone.canonicalize()?)?,
            base_ref: branch.clone(),
            branch,
            base_commit,
            state: EnvironmentState::Active,
            created_at: self.now(),
            retired_at: None,
        })
    }

    /// Records a new environment and its event, refusing a folder another
    /// stream is using.
    pub(crate) fn record_environment(
        &self,
        tx: &rusqlite::Transaction<'_>,
        action_id: ActionId,
        environment: &Environment,
    ) -> Result<(), CoreError> {
        refuse_if_in_use(tx, environment)?;
        // A move can commit while the folder is prepared outside this
        // transaction. The environment must belong to where the stream is now.
        let stream = db::require_stream(tx, environment.stream_id)?;
        if stream.repository_id != environment.repository_id {
            return Err(moved_while_preparing(environment.stream_id));
        }
        db::insert_environment(tx, environment)?;
        db::insert_event(
            tx,
            &self.event(
                action_id,
                Some(environment.stream_id),
                environment.repository_id,
                EventPayload::EnvironmentCreated {
                    environment_id: environment.id,
                    kind: environment.kind,
                    branch: environment.branch.clone(),
                    path: environment.path.clone(),
                    base_ref: environment.base_ref.clone(),
                    base_commit: environment.base_commit.clone(),
                },
            ),
        )
    }

    /// Reads the branch a local checkout is on now, so agents, terminals,
    /// and pull requests use it. A worktree's branch never changes.
    fn refresh_local_branch(&self, environment: &mut Environment) -> Result<(), CoreError> {
        if environment.kind != EnvironmentKind::LocalCheckout {
            return Ok(());
        }
        environment.branch = self
            .git()?
            .current_branch(Path::new(&environment.path))?
            .ok_or_else(|| {
                CoreError::invalid(format!(
                    "{} isn't on a branch. Check one out there first.",
                    environment.path
                ))
            })?;
        Ok(())
    }

    pub(crate) fn use_local_checkout(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) = self.stream_with_repository(stream_id)?;
        if let Some(existing) = db::environment_for_stream(&*self.lock()?, stream_id)? {
            return Err(CoreError::Conflict {
                message: match existing.kind {
                    EnvironmentKind::Standalone => {
                        "This stream already has a standalone working folder.".to_owned()
                    }
                    EnvironmentKind::Worktree | EnvironmentKind::ExistingWorktree => {
                        "This stream already has a worktree. Keep working there.".to_owned()
                    }
                    EnvironmentKind::LocalCheckout => {
                        "This stream already works in the local checkout.".to_owned()
                    }
                },
                stream_id: Some(stream_id),
                repository_id: Some(repository.id),
            });
        }
        let _guard = self.begin_preparing(stream_id)?;
        let environment = self.plan_local_checkout(stream_id, &repository)?;
        self.commit(id, |tx| {
            self.record_environment(tx, id, &environment)?;
            Ok(ActionOutcome::EnvironmentReady {
                stream: db::require_stream(tx, stream_id)?,
                environment: Box::new(environment),
                created: true,
            })
        })
    }

    /// The stream's open pull request, whose branch the worktree checks out.
    fn pull_request_to_check_out(
        &self,
        stream: &Stream,
    ) -> Result<Option<crate::pulls::PullRequestSnapshot>, CoreError> {
        Ok(crate::pulls::store::for_stream(&*self.lock()?, stream.id)?
            .map(|pull_request| pull_request.snapshot)
            .filter(|snapshot| snapshot.state == crate::pulls::PullRequestState::Open))
    }

    /// The branch a new worktree for `stream` uses, what it's based on, and
    /// how to create it.
    fn plan_branch(
        &self,
        git: &Git,
        clone: &Path,
        stream: &Stream,
        repository: &Repository,
    ) -> Result<(String, String, String, Start), CoreError> {
        require_toplevel(git, clone)?;
        let stream_id = stream.id;
        Ok(if let Some(pr) = self.pull_request_to_check_out(stream)? {
            // A pull request's stream works on the pull request's own branch.
            let head_already_fetched = !pr.head_sha.is_empty()
                && git
                    .resolve_commit(clone, &format!("refs/remotes/origin/{}", pr.head_branch))?
                    .as_deref()
                    == Some(pr.head_sha.as_str());
            if head_already_fetched {
                git.fetch_origin_branch(clone, &pr.base_branch)?;
            } else {
                git.fetch_origin_branches(clone, &[&pr.base_branch, &pr.head_branch])?;
            }
            let base_ref = format!("origin/{}", pr.base_branch);
            let base_commit = resolve_base(git, clone, &format!("refs/remotes/{base_ref}"))?;
            let start = if git.branch_exists(clone, &pr.head_branch)? {
                Start::Existing
            } else {
                Start::Tracking(format!("refs/remotes/origin/{}", pr.head_branch))
            };
            (pr.head_branch, base_ref, base_commit, start)
        } else {
            // Every stream starts from its repository's default branch.
            // GitHub repositories fetch it first; local repositories use the
            // local tip, or `origin/<branch>` if only the remote tracking ref exists.
            let (base_ref, base_commit) = if repository.repo.is_some() {
                git.fetch_origin_branch(clone, &repository.default_branch)?;
                let base = format!("origin/{}", repository.default_branch);
                let commit = resolve_base(git, clone, &format!("refs/remotes/{base}"))?;
                (base, commit)
            } else {
                let local_ref = format!("refs/heads/{}", repository.default_branch);
                if let Some(commit) = git.resolve_commit(clone, &local_ref)? {
                    (repository.default_branch.clone(), commit)
                } else {
                    let remote_base = format!("origin/{}", repository.default_branch);
                    let remote_ref = format!("refs/remotes/{remote_base}");
                    if let Some(commit) = git.resolve_commit(clone, &remote_ref)? {
                        (remote_base, commit)
                    } else {
                        let commit = resolve_base(git, clone, &local_ref)?;
                        (repository.default_branch.clone(), commit)
                    }
                }
            };
            let branch = environments::branch_name(stream);
            if git.branch_exists(clone, &branch)? {
                return Err(CoreError::Conflict {
                    message: format!(
                        "A branch named {branch} already exists in the repository's repository."
                    ),
                    stream_id: Some(stream_id),
                    repository_id: Some(repository.id),
                });
            }
            let start = Start::New(base_commit.clone());
            (branch, base_ref, base_commit, start)
        })
    }

    /// What a checkout git already has is to MergeTray: the repository's own
    /// folder, a worktree in MergeTray's folder, or one made elsewhere.
    fn checkout_kind(&self, checkout: &GitWorktree) -> EnvironmentKind {
        if checkout.main {
            EnvironmentKind::LocalCheckout
        } else if crate::worktrees::resolved(&checkout.path)
            .starts_with(crate::worktrees::resolved(&self.deps.worktrees_root))
        {
            EnvironmentKind::Worktree
        } else {
            EnvironmentKind::ExistingWorktree
        }
    }

    /// A stream's recorded environment, if it's ready to use; otherwise why not.
    fn ready_environment(
        &self,
        mut existing: Environment,
        repository: &Repository,
    ) -> Result<Environment, CoreError> {
        let conflict = |message: String| CoreError::Conflict {
            message,
            stream_id: Some(existing.stream_id),
            repository_id: Some(repository.id),
        };
        let git = self.git()?;
        match environments::inspect_health(&git, &self.deps.worktrees_root, &existing, repository) {
            EnvironmentHealth::Ready => {
                self.refresh_local_branch(&mut existing)?;
                if existing.kind != EnvironmentKind::LocalCheckout {
                    let current = self.git()?.current_branch(Path::new(&existing.path))?;
                    if current.as_deref() != Some(existing.branch.as_str()) {
                        let current = current.unwrap_or_else(|| "detached HEAD".to_owned());
                        return Err(CoreError::invalid(format!(
                            "The worktree is on {current} instead of {}. Check out {} there first.",
                            existing.branch, existing.branch
                        )));
                    }
                }
                Ok(existing)
            }
            EnvironmentHealth::Retired => Err(conflict(match existing.kind {
                EnvironmentKind::Standalone => {
                    "This stream’s working folder is retired.".to_owned()
                }
                EnvironmentKind::LocalCheckout => {
                    "This stream stopped using the local checkout. Use it again to keep working."
                        .to_owned()
                }
                EnvironmentKind::ExistingWorktree => format!(
                    "This stream stopped using the worktree at {}. Use it again to keep working.",
                    existing.path
                ),
                EnvironmentKind::Worktree => {
                    "This stream's worktree was retired. Recreate it to keep working.".to_owned()
                }
            })),
            EnvironmentHealth::Missing => Err(conflict(format!(
                "This stream's worktree is missing from {}. Recreate it from branch {}.",
                existing.path, existing.branch
            ))),
            EnvironmentHealth::Unrecognized { detail } => Err(CoreError::invalid(detail)),
            EnvironmentHealth::CloneMissing => Err(CoreError::invalid(
                "This stream's worktree can't be used right now.",
            )),
        }
    }

    /// Makes sure the stream has a ready worktree. Returns it, and whether it was
    /// created now. Creation records its own event under `action_id`.
    pub(crate) fn ensure_environment(
        &self,
        action_id: ActionId,
        stream_id: StreamId,
    ) -> Result<(Environment, bool), CoreError> {
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        let Some(repository_id) = stream.repository_id else {
            return self.ensure_standalone_environment(action_id, stream_id);
        };
        let _guard = self.begin_preparing_in_repository(stream_id, Some(repository_id))?;
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        if stream.repository_id.is_some() && stream.repository_id != Some(repository_id) {
            return Err(moved_while_preparing(stream_id));
        }
        if stream.repository_id != Some(repository_id) {
            return Err(CoreError::invalid("This stream's repository was removed."));
        }
        let repository = self.repository(repository_id)?;
        require_clone(&repository)?;
        let existing = db::environment_for_stream(&*self.lock()?, stream_id)?;
        if let Some(existing) = existing {
            let existing = self.ready_environment(existing, &repository)?;
            db::update_environment_branch(&*self.lock()?, &existing)?;
            return Ok((existing, false));
        }

        let git = self.git()?;
        let clone = PathBuf::from(&repository.clone_path);

        let (branch, base_ref, base_commit, start) =
            self.plan_branch(&git, &clone, &stream, &repository)?;
        let checkout = match start {
            Start::Existing => existing_checkout(&git, &clone, &branch)?,
            Start::New(_) | Start::Tracking(_) => None,
        };
        let (kind, path) = if let Some(checkout) = checkout {
            // Git checks a branch out in one place only, so work where it already is.
            (self.checkout_kind(&checkout), checkout.path)
        } else {
            let path = environments::worktree_path(&self.deps.worktrees_root, &repository, &stream);
            if path.exists() {
                return Err(CoreError::Conflict {
                    message: format!("Something already exists at {}.", path.display()),
                    stream_id: Some(stream_id),
                    repository_id: Some(repository.id),
                });
            }
            crate::fs_security::ensure_private_dir(&self.deps.worktrees_root)?;
            if let Some(parent) = path.parent() {
                crate::fs_security::ensure_private_dir(parent)?;
            }
            match &start {
                Start::New(commit) => {
                    git.add_worktree_new_branch(&clone, &path, &branch, commit)?;
                }
                Start::Existing => git.add_worktree_existing_branch(&clone, &path, &branch)?,
                Start::Tracking(upstream) => {
                    git.add_worktree_new_branch(&clone, &path, &branch, upstream)?;
                    git.set_upstream(&clone, &branch, upstream)?;
                }
            }
            (EnvironmentKind::Worktree, path)
        };

        let environment = Environment {
            id: EnvironmentId::generate(),
            stream_id,
            repository_id: Some(repository.id),
            kind,
            path: path_text(&path.canonicalize()?)?,
            branch,
            base_ref,
            base_commit,
            state: EnvironmentState::Active,
            created_at: self.now(),
            retired_at: None,
        };
        let environment = self.ready_environment(environment, &repository)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        self.record_environment(&tx, action_id, &environment)?;
        tx.commit()?;
        Ok((environment, true))
    }

    fn ensure_standalone_environment(
        &self,
        action_id: ActionId,
        stream_id: StreamId,
    ) -> Result<(Environment, bool), CoreError> {
        let _guard = self.begin_preparing(stream_id)?;
        if db::require_stream(&*self.lock()?, stream_id)?
            .repository_id
            .is_some()
        {
            return Err(moved_while_preparing(stream_id));
        }
        if let Some(environment) = db::environment_for_stream(&*self.lock()?, stream_id)? {
            if environment.kind != EnvironmentKind::Standalone {
                return Err(CoreError::invalid("This stream's repository was removed."));
            }
            match environments::standalone_health(&environment) {
                EnvironmentHealth::Ready => return Ok((environment, false)),
                EnvironmentHealth::Retired
                | EnvironmentHealth::Missing
                | EnvironmentHealth::CloneMissing
                | EnvironmentHealth::Unrecognized { .. } => {
                    return Err(CoreError::invalid(format!(
                        "Working folder is missing or unusable: {}. Restore it before continuing.",
                        environment.path
                    )));
                }
            }
        }
        let path = environments::standalone_path(&self.deps.chats_root, stream_id);
        crate::fs_security::ensure_private_dir(&self.deps.chats_root)?;
        if let Some(parent) = path.parent() {
            crate::fs_security::ensure_private_dir(parent)?;
        }
        crate::fs_security::create_private_dir(&path)?;
        let environment = Environment {
            id: EnvironmentId::generate(),
            stream_id,
            repository_id: None,
            kind: EnvironmentKind::Standalone,
            path: path_text(&path.canonicalize()?)?,
            branch: String::new(),
            base_ref: String::new(),
            base_commit: String::new(),
            state: EnvironmentState::Active,
            created_at: self.now(),
            retired_at: None,
        };
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        self.record_environment(&tx, action_id, &environment)?;
        tx.commit()?;
        Ok((environment, true))
    }

    pub(crate) fn ensure_environment_action(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let (environment, created) = self.ensure_environment(id, stream_id)?;
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            Ok(ActionOutcome::EnvironmentReady {
                stream,
                environment: Box::new(environment),
                created,
            })
        })
    }

    pub(crate) fn pull_latest(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let (stream, repository, environment) = self.pull_latest_environment(stream_id)?;
        self.commit(id, |tx| {
            db::update_environment_branch(tx, &environment)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository.id),
                    EventPayload::EnvironmentPulled {
                        environment_id: environment.id,
                    },
                ),
            )?;
            Ok(ActionOutcome::EnvironmentPulled { stream })
        })
    }

    pub(crate) fn pull_latest_for_action(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<(), CoreError> {
        let (_stream, repository, environment) = self.pull_latest_environment(stream_id)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        db::update_environment_branch(&tx, &environment)?;
        db::insert_event(
            &tx,
            &self.event(
                id,
                Some(stream_id),
                Some(repository.id),
                EventPayload::EnvironmentPulled {
                    environment_id: environment.id,
                },
            ),
        )?;
        tx.commit()?;
        Ok(())
    }

    fn pull_latest_environment(
        &self,
        stream_id: StreamId,
    ) -> Result<(Stream, Repository, Environment), CoreError> {
        let _guard = self.begin_preparing(stream_id)?;
        let (stream, repository) = self.stream_with_repository(stream_id)?;
        let _repo = repository.github_repo()?;
        let environment = db::environment_for_stream(&*self.lock()?, stream_id)?
            .filter(|environment| environment.state == EnvironmentState::Active)
            .ok_or_else(|| CoreError::invalid("This stream has no active worktree."))?;
        if self
            .active_session_for_environment(&environment, None)?
            .is_some()
        {
            return Err(CoreError::invalid(
                "Wait for the working session to finish before pulling latest.",
            ));
        }
        let git = self.git()?;
        let environment = self.ready_environment(environment, &repository)?;
        let path = Path::new(&environment.path);
        if git.changed_paths(path)? != 0 {
            return Err(CoreError::invalid(
                "Commit or discard changes before pulling latest.",
            ));
        }
        git.pull_fast_forward(path)?;
        Ok((stream, repository, environment))
    }

    /// Validates hard safety blockers before retirement closes any terminals
    /// or touches the folder.
    fn check_retire_hard_blockers(
        &self,
        environment: Environment,
        repository: &Repository,
        clone: &Path,
        health: Option<&EnvironmentHealth>,
    ) -> Result<Environment, CoreError> {
        match health {
            None => Ok(environment),
            Some(EnvironmentHealth::Ready) => {
                let environment = self.ready_environment(environment, repository)?;
                let path = Path::new(&environment.path);
                if let Some(reason) = self.worktree_removal_blocker(clone, path)? {
                    return Err(CoreError::invalid(format!(
                        "Cannot remove this worktree: {reason}."
                    )));
                }
                Ok(environment)
            }
            Some(EnvironmentHealth::Missing) => {
                if let Some(reason) =
                    self.worktree_removal_blocker(clone, Path::new(&environment.path))?
                {
                    return Err(CoreError::invalid(reason));
                }
                Ok(environment)
            }
            Some(EnvironmentHealth::Unrecognized { detail }) => Err(CoreError::invalid(format!(
                "{detail} MergeTray won't remove a folder it doesn't recognize."
            ))),
            Some(EnvironmentHealth::Retired | EnvironmentHealth::CloneMissing) => Err(
                CoreError::invalid("This worktree can't be retired right now."),
            ),
        }
    }

    fn close_or_reject_running_terminals(
        &self,
        actor: crate::actions::Actor,
        stream_id: StreamId,
        repository_id: RepositoryId,
        force: bool,
    ) -> Result<(), CoreError> {
        let running_terminals = self.terminals.running_for_stream(stream_id)?;
        if running_terminals.is_empty() {
            return Ok(());
        }
        if !force {
            return Err(CoreError::Conflict {
                message: "Close this stream's terminal before retiring its worktree.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: Some(repository_id),
            });
        }
        for terminal_id in running_terminals {
            let _closed =
                self.dispatch(actor, crate::actions::Action::CloseTerminal { terminal_id })?;
        }
        Ok(())
    }

    pub(crate) fn retire_environment(
        &self,
        id: ActionId,
        actor: crate::actions::Actor,
        stream_id: StreamId,
        release: Option<EnvironmentId>,
        force: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let _guard = self.begin_preparing(stream_id)?;
        let (_stream, repository) = self.stream_with_repository(stream_id)?;
        let environment = db::environment_for_stream(&*self.lock()?, stream_id)?
            .filter(|environment| environment.state == EnvironmentState::Active)
            .ok_or_else(|| CoreError::invalid("This stream has no active worktree to retire."))?;
        if release.is_some_and(|expected| environment.id != expected) {
            return Err(CoreError::invalid("Folder changed. Check out again."));
        }
        if release.is_some()
            && !matches!(
                environment.kind,
                EnvironmentKind::LocalCheckout | EnvironmentKind::ExistingWorktree
            )
        {
            return Err(CoreError::invalid(
                "This worktree cannot be released without deleting its folder.",
            ));
        }
        if self.preview_in_use(stream_id)? {
            return Err(CoreError::Conflict {
                message: "Stop this stream's preview and clean up its resources before retiring its worktree."
                    .to_owned(),
                stream_id: Some(stream_id),
                repository_id: Some(repository.id),
            });
        }
        let _claim = self.claim_environment(&environment, None)?;
        let git = self.git()?;
        let clone = PathBuf::from(&repository.clone_path);
        let health = if environment.kind == EnvironmentKind::Worktree {
            Some(environments::inspect_health(
                &git,
                &self.deps.worktrees_root,
                &environment,
                &repository,
            ))
        } else {
            // A folder MergeTray didn't make: stop using it, never remove it.
            None
        };
        let mut environment =
            self.check_retire_hard_blockers(environment, &repository, &clone, health.as_ref())?;
        self.close_or_reject_running_terminals(actor, stream_id, repository.id, force)?;
        match health {
            None => {
                self.stop_headless_agents(&environment)?;
                // The folder stays, but whoever uses it next may open these sketches over it.
                self.save_sketches_before_removal(Path::new(&environment.path), force)?;
            }
            Some(EnvironmentHealth::Ready) => {
                let path = Path::new(&environment.path);
                if !force {
                    let changed = git.changed_paths(path)?;
                    if changed > 0 {
                        return Err(CoreError::Conflict {
                            message: format!(
                                "The worktree has {changed} uncommitted change{}. Commit or discard {} before retiring.",
                                if changed == 1 { "" } else { "s" },
                                if changed == 1 { "it" } else { "them" }
                            ),
                            stream_id: Some(stream_id),
                            repository_id: Some(repository.id),
                        });
                    }
                }
                self.stop_headless_agents(&environment)?;
                self.discard_worktree(&clone, path, force)?;
            }
            // Nothing left to remove; just forget it.
            Some(EnvironmentHealth::Missing) => {
                self.stop_headless_agents(&environment)?;
                git.prune_worktrees(&clone)?;
            }
            Some(
                EnvironmentHealth::Unrecognized { .. }
                | EnvironmentHealth::Retired
                | EnvironmentHealth::CloneMissing,
            ) => {}
        }
        environment.state = EnvironmentState::Retired;
        environment.retired_at = Some(self.now());
        let outcome = self.commit(id, |tx| {
            db::update_environment_state(tx, &environment)?;
            let stream = db::require_stream(tx, stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository.id),
                    EventPayload::EnvironmentRetired {
                        environment_id: environment.id,
                    },
                ),
            )?;
            Ok(ActionOutcome::EnvironmentRetired {
                stream,
                environment: Box::new(environment),
            })
        })?;
        self.evict_git_observation(stream_id);
        Ok(outcome)
    }

    fn stop_headless_agents(&self, environment: &Environment) -> Result<(), CoreError> {
        for session in crate::sessions::store::sessions_for_stream(
            &*self.lock()?,
            environment.stream_id,
            u32::MAX,
        )?
        .into_iter()
        .filter(|session| {
            session.environment_id == environment.id
                && matches!(
                    session.provider,
                    crate::sessions::SessionProvider::ClaudeCode
                        | crate::sessions::SessionProvider::Pi
                        | crate::sessions::SessionProvider::Antigravity
                )
        }) {
            self.sessions.remove_headless(session.id);
            self.revoke_control_session(session.id);
        }
        Ok(())
    }

    pub(crate) fn recreate_environment(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        if self.preview_in_use(stream_id)? {
            return Err(CoreError::invalid(
                "Stop this stream's preview before recreating its worktree.",
            ));
        }
        let (stream, repository) = self.stream_with_repository(stream_id)?;
        let mut environment =
            db::environment_for_stream(&*self.lock()?, stream_id)?.ok_or_else(|| {
                CoreError::invalid("This stream has never had a worktree. Create one instead.")
            })?;
        if environment.kind == EnvironmentKind::LocalCheckout
            || (environment.kind == EnvironmentKind::ExistingWorktree
                && Path::new(&environment.path).exists())
        {
            return self.reuse_checkout(id, environment, &repository);
        }
        if environment.kind == EnvironmentKind::ExistingWorktree {
            // The worktree made elsewhere is gone: recreate it in MergeTray's own folder.
            environment.kind = EnvironmentKind::Worktree;
            environment.path = path_text(&environments::worktree_path(
                &self.deps.worktrees_root,
                &repository,
                &stream,
            ))?;
        }
        let path = PathBuf::from(&environment.path);
        if environment.state == EnvironmentState::Active && path.exists() {
            return Err(CoreError::Conflict {
                message: "This stream's worktree already exists.".to_owned(),
                stream_id: Some(stream_id),
                repository_id: Some(repository.id),
            });
        }
        if path.exists() {
            return Err(CoreError::Conflict {
                message: format!(
                    "Something already exists at {}. Move it aside first.",
                    path.display()
                ),
                stream_id: Some(stream_id),
                repository_id: Some(repository.id),
            });
        }
        let _guard = self.begin_preparing_in_repository(stream_id, Some(repository.id))?;
        let stream = db::require_stream(&*self.lock()?, stream_id)?;
        if stream.repository_id != Some(repository.id) {
            return Err(CoreError::invalid("This stream's repository was removed."));
        }
        let _claim = self.claim_environment(&environment, None)?;
        self.stop_headless_agents(&environment)?;
        let git = self.git()?;
        let clone = PathBuf::from(&repository.clone_path);
        git.prune_worktrees(&clone)?;
        if !git.branch_exists(&clone, &environment.branch)? {
            return Err(CoreError::invalid(format!(
                "The branch {} no longer exists in the repository's repository, so the worktree can't be recreated.",
                environment.branch
            )));
        }
        crate::fs_security::ensure_private_dir(&self.deps.worktrees_root)?;
        if let Some(parent) = path.parent() {
            crate::fs_security::ensure_private_dir(parent)?;
        }
        git.add_worktree_existing_branch(&clone, &path, &environment.branch)?;
        environment.path = path_text(&path.canonicalize()?)?;
        environment.state = EnvironmentState::Active;
        environment.retired_at = None;
        self.commit(id, |tx| {
            db::update_environment_state(tx, &environment)?;
            db::update_environment_location(tx, &environment)?;
            let stream = db::require_stream(tx, stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    Some(repository.id),
                    EventPayload::EnvironmentRecreated {
                        environment_id: environment.id,
                    },
                ),
            )?;
            Ok(ActionOutcome::EnvironmentReady {
                stream,
                environment: Box::new(environment),
                created: true,
            })
        })
    }

    /// Uses a checkout MergeTray didn't make (the local checkout, or a
    /// worktree made elsewhere) again after the stream stopped using it.
    fn reuse_checkout(
        &self,
        id: ActionId,
        mut environment: Environment,
        repository: &Repository,
    ) -> Result<ActionOutcome, CoreError> {
        let stream_id = environment.stream_id;
        let local = environment.kind == EnvironmentKind::LocalCheckout;
        if environment.state == EnvironmentState::Active {
            return Err(CoreError::Conflict {
                message: if local {
                    "This stream already works in the local checkout.".to_owned()
                } else {
                    format!("This stream already works in {}.", environment.path)
                },
                stream_id: Some(stream_id),
                repository_id: environment.repository_id,
            });
        }
        environment.state = EnvironmentState::Active;
        environment.retired_at = None;
        let environment = self.ready_environment(environment, repository)?;
        self.commit(id, |tx| {
            refuse_if_in_use(tx, &environment)?;
            db::update_environment_state(tx, &environment)?;
            db::update_environment_branch(tx, &environment)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    environment.repository_id,
                    EventPayload::EnvironmentRecreated {
                        environment_id: environment.id,
                    },
                ),
            )?;
            Ok(ActionOutcome::EnvironmentReady {
                stream: db::require_stream(tx, stream_id)?,
                environment: Box::new(environment),
                created: true,
            })
        })
    }

    pub(crate) fn open_terminal(
        &self,
        id: ActionId,
        stream_id: StreamId,
        rows: u16,
        cols: u16,
    ) -> Result<ActionOutcome, CoreError> {
        self.open_terminal_with_command(id, stream_id, rows, cols, None, None)
    }

    pub(crate) fn run_repository_command(
        &self,
        id: ActionId,
        stream_id: StreamId,
        kind: RepositoryCommand,
        rows: u16,
        cols: u16,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        let command = match kind {
            RepositoryCommand::Launch => repository.launch_command,
            RepositoryCommand::Checks => repository.checks_command,
            // Logged before servers: the first one.
            RepositoryCommand::Preview => {
                return self.start_first_preview(id, stream_id, repository.id, (rows, cols));
            }
        };
        if command.is_empty() {
            return Err(CoreError::invalid(
                "Configure this command in repository settings first.",
            ));
        }
        self.open_terminal_with_command(id, stream_id, rows, cols, Some(&command), None)
    }

    /// Opens a terminal running `server`, owned by the stream until torn down.
    pub(crate) fn open_server_terminal(
        &self,
        id: ActionId,
        stream_id: StreamId,
        rows: u16,
        cols: u16,
        server: &crate::previews::RepositoryServer,
    ) -> Result<ActionOutcome, CoreError> {
        self.open_terminal_with_command(
            id,
            stream_id,
            rows,
            cols,
            Some(&server.command),
            Some(server),
        )
    }

    fn open_terminal_with_command(
        &self,
        id: ActionId,
        stream_id: StreamId,
        rows: u16,
        cols: u16,
        command: Option<&str>,
        server: Option<&crate::previews::RepositoryServer>,
    ) -> Result<ActionOutcome, CoreError> {
        let (environment, environment_created) = self.ensure_environment(id, stream_id)?;
        let shell = self.deps.shell.clone();
        let terminal = TerminalSession {
            id: TerminalId::generate(),
            stream_id,
            environment_id: environment.id,
            cwd: environment.path.clone(),
            shell: shell.display().to_string(),
            session_id: None,
            started_at: self.now(),
            ended_at: None,
            exit_code: None,
            end_reason: None,
        };
        if let Some(server) = server {
            self.record_preview_start(id, &terminal, &environment.branch, server)?;
        }
        let mut env = crate::previews::server_env(
            &self.deps.tools.path_env,
            stream_id,
            &environment.branch,
            server.map(|server| server.name.as_str()),
        );
        env.extend([
            ("TERM", "xterm-256color".to_owned()),
            ("COLORTERM", "truecolor".to_owned()),
        ]);
        // Insert the terminal row before spawning so even an instant exit is
        // recorded, but keep PTY process spawning outside the SQLite write lock.
        {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let _stream = db::require_stream(&tx, stream_id)?;
            let _active = db::environment_for_stream(&tx, stream_id)?
                .filter(|env| env.id == environment.id && env.state == EnvironmentState::Active)
                .ok_or_else(|| CoreError::invalid("This stream's worktree is no longer active."))?;
            db::insert_terminal(&tx, &terminal)?;
            tx.commit()?;
        }
        let spawned = self.terminals.spawn(
            terminal.id,
            Some(stream_id),
            &SpawnRequest {
                program: &shell,
                args: command.map_or_else(
                    || vec!["-l".to_owned()],
                    |command| vec!["-lc".to_owned(), command.to_owned()],
                ),
                cwd: Path::new(&environment.path),
                env,
                rows,
                cols,
                input: None,
            },
        );
        if let Err(error) = spawned {
            if let Ok(conn) = self.lock() {
                let _deleted = db::delete_terminal(&conn, terminal.id);
            }
            return Err(error);
        }
        let outcome = self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::TerminalOpened {
                        terminal_id: terminal.id,
                    },
                ),
            )?;
            Ok(ActionOutcome::TerminalOpened {
                stream,
                terminal: Box::new(terminal.clone()),
                environment_created,
            })
        });
        if outcome.is_err() {
            if self.terminals.is_running(terminal.id).unwrap_or(false) {
                // The shell started but its record didn't commit; don't leave it orphaned.
                let _ended = self.terminals.end(terminal.id, TerminalEndReason::Closed);
            }
            if let Ok(conn) = self.lock() {
                let _ended = db::end_terminal(
                    &conn,
                    terminal.id,
                    &db::TerminalEnd {
                        at: self.now(),
                        code: None,
                        reason: TerminalEndReason::Closed,
                        scrollback: &[],
                    },
                );
            }
        }
        outcome
    }

    pub(crate) fn close_terminal(
        &self,
        id: ActionId,
        terminal_id: TerminalId,
    ) -> Result<ActionOutcome, CoreError> {
        let terminal = db::load_terminal(&*self.lock()?, terminal_id)?
            .ok_or_else(|| CoreError::not_found("Terminal", &terminal_id))?;
        if !self.terminals.is_running(terminal_id)? {
            return Err(CoreError::invalid("This terminal has already ended."));
        }
        self.terminals.end(terminal_id, TerminalEndReason::Closed)?;
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, terminal.stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(terminal.stream_id),
                    stream.repository_id,
                    EventPayload::TerminalClosed { terminal_id },
                ),
            )?;
            Ok(ActionOutcome::TerminalClosed {
                stream,
                terminal: Box::new(terminal),
            })
        })
    }

    /// Attaches a local viewer to a terminal. A running terminal sends its
    /// scrollback and then live output, and returns an attachment token for
    /// [`Core::detach_terminal`]. An ended one sends its saved scrollback and
    /// exit, and returns `None`.
    pub fn attach_terminal(
        &self,
        terminal_id: TerminalId,
        sink: &TerminalSink,
    ) -> Result<Option<u64>, CoreError> {
        let viewer = self.device_identity()?;
        self.attach_terminal_as(terminal_id, viewer, false, sink, &|| true)
    }

    /// Attaches a viewer on `device` to a terminal. The viewer it replaces
    /// receives [`TerminalEvent::TakenOver`]. With `resume`, a terminal that
    /// another device is viewing stays there: `sink` receives that event
    /// instead, and this returns `None`. So does a viewer no longer `wanted` when
    /// its turn comes, which replaces nobody.
    pub fn attach_terminal_as(
        &self,
        terminal_id: TerminalId,
        device: DeviceIdentity,
        resume: bool,
        sink: &TerminalSink,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Option<u64>, CoreError> {
        match self
            .terminals
            .attach(terminal_id, device, resume, sink.clone(), wanted)?
        {
            Attachment::Attached(token) => return Ok(Some(token)),
            Attachment::HeldElsewhere | Attachment::Unwanted => return Ok(None),
            Attachment::NotRunning => {}
        }
        let conn = self.lock()?;
        let terminal = db::load_terminal(&conn, terminal_id)?
            .ok_or_else(|| CoreError::not_found("Terminal", &terminal_id))?;
        let scrollback = db::terminal_scrollback(&conn, terminal_id)?;
        drop(conn);
        sink(TerminalEvent::output(&scrollback));
        sink(TerminalEvent::Exited {
            code: terminal.exit_code,
        });
        Ok(None)
    }

    /// Detaches the viewer that received `token`; a newer viewer stays attached.
    pub fn detach_terminal(&self, terminal_id: TerminalId, token: u64) -> Result<(), CoreError> {
        self.terminals.detach(terminal_id, token)
    }

    pub fn write_terminal(&self, terminal_id: TerminalId, data: &[u8]) -> Result<(), CoreError> {
        self.terminals.write(terminal_id, data)
    }

    pub fn resize_terminal(
        &self,
        terminal_id: TerminalId,
        rows: u16,
        cols: u16,
    ) -> Result<(), CoreError> {
        self.terminals.resize(terminal_id, rows, cols)
    }
}

fn moved_while_preparing(stream_id: StreamId) -> CoreError {
    CoreError::Conflict {
        message: "This stream moved to another repository while its working folder was being prepared. Try again.".to_owned(),
        stream_id: Some(stream_id),
        repository_id: None,
    }
}

#[cfg(test)]
mod tests {
    use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
    use crate::error::CoreError;
    use crate::service::{Core, CoreDeps};
    use crate::tools::env::ToolPaths;
    use crate::tools::process::Invocation;

    fn git(tools: &ToolPaths, dir: &std::path::Path, args: &[&str]) {
        let output = Invocation::new(std::path::Path::new("git"), &tools.path_env)
            .cwd(dir)
            .args(args.iter().copied())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .run()
            .unwrap();
        assert!(output.success, "git {args:?} failed: {}", output.stderr);
    }

    #[test]
    fn recreate_environment_refuses_while_repository_is_being_removed() {
        let temp = tempfile::tempdir().unwrap();
        let mut tools = ToolPaths::resolve();
        tools.isolate_git_config();
        let clone = temp.path().join("repo");
        std::fs::create_dir_all(&clone).unwrap();
        git(&tools, &clone, &["init", "-b", "main"]);
        git(
            &tools,
            &clone,
            &["config", "user.email", "test@example.com"],
        );
        git(&tools, &clone, &["config", "user.name", "Test"]);
        std::fs::write(clone.join("README.md"), b"hello\n").unwrap();
        git(&tools, &clone, &["add", "README.md"]);
        git(&tools, &clone, &["commit", "-m", "initial"]);

        let deps = CoreDeps::system(tools, temp.path().join("worktrees"));
        let core = Core::open_in_memory(deps).unwrap();

        let ActionOutcome::RepositoryRegistered { repository } = core
            .dispatch(
                Actor::Human,
                Action::RegisterRepository {
                    path: clone.to_str().unwrap().to_owned(),
                },
            )
            .unwrap()
        else {
            panic!("expected RepositoryRegistered");
        };
        let ActionOutcome::StreamCreated { stream } = core
            .dispatch(
                Actor::Human,
                Action::CreateStream {
                    title: "Work".to_owned(),
                    intent: String::new(),
                    repository_id: Some(repository.id),
                    parent_id: None,
                    source: None,
                    local_checkout: false,
                    kind: Some(crate::domain::StreamKind::Delivery),
                },
            )
            .unwrap()
        else {
            panic!("expected StreamCreated");
        };
        let ActionOutcome::EnvironmentReady { environment, .. } = core
            .dispatch(
                Actor::Human,
                Action::EnsureEnvironment {
                    stream_id: stream.id,
                },
            )
            .unwrap()
        else {
            panic!("expected EnvironmentReady");
        };
        let worktree_path = std::path::PathBuf::from(&environment.path);
        assert!(worktree_path.exists());

        // Archiving retires and removes the clean worktree on disk.
        let _done = core
            .dispatch(
                Actor::Human,
                Action::SetAttention {
                    stream_id: stream.id,
                    change: AttentionChange::Done,
                },
            )
            .unwrap();
        assert!(!worktree_path.exists());

        // Hold the repository removal guard to simulate an in-flight repository removal.
        let _removing = core.begin_removing_repository(repository.id).unwrap();
        let error = core
            .dispatch(
                Actor::Human,
                Action::RecreateEnvironment {
                    stream_id: stream.id,
                },
            )
            .unwrap_err();
        assert!(
            matches!(error, CoreError::Conflict { .. }),
            "expected Conflict while repository is being removed, got: {error:?}"
        );
        assert!(
            !worktree_path.exists(),
            "recreate_environment must not create a worktree while repository removal is in progress"
        );
    }
}
