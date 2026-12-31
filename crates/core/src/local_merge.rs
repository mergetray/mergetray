//! Merging a stream into the main branch of a repository with no GitHub
//! remote, in the repository's main checkout.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::actions::ActionOutcome;
use crate::db;
use crate::domain::EnvironmentKind;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, StreamId};
use crate::service::Core;
use crate::tools::git::Git;

/// The main branch the stream was merged into, if a person merged it locally.
pub(crate) fn merged_into(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT payload_json ->> '$.into' FROM events
             WHERE stream_id = ?1 AND kind = 'merged_locally'
             ORDER BY recorded_sequence DESC LIMIT 1",
            [stream_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// The main branch each stream in `scope` (or every stream) was merged into
/// locally.
pub(crate) fn merged_by_stream(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<StreamId, String>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id, payload_json ->> '$.into' FROM events
         WHERE kind = 'merged_locally' AND stream_id IS NOT NULL {filter}
         ORDER BY recorded_sequence"
    ))?;
    let rows = statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((row.get::<_, StreamId>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut merged = HashMap::new();
    for row in rows {
        let (stream, into) = row?;
        let _previous = merged.insert(stream, into);
    }
    Ok(merged)
}

/// Refuses, with a plain reason, a merge while the main checkout at `main`
/// isn't on `into` with nothing uncommitted. None of this depends on what's
/// merged, so it's checked before committing too.
fn check_main_ready(git: &Git, main: &Path, into: &str) -> Result<(), CoreError> {
    match git.current_branch(main)? {
        Some(current) if current == into => {}
        Some(current) => {
            return Err(CoreError::invalid(format!(
                "The main checkout is on {current}, not {into}. Switch it to {into} before merging."
            )));
        }
        None => {
            return Err(CoreError::invalid(format!(
                "The main checkout isn't on a branch. Switch it to {into} before merging."
            )));
        }
    }
    if git.has_tracked_changes(main)? || git.has_operation_in_progress(main)? {
        return Err(CoreError::invalid(format!(
            "The main checkout has uncommitted changes. Commit or discard them before merging into {into}."
        )));
    }
    Ok(())
}

/// Refuses, with a plain reason, a merge of `branch` that the main checkout
/// at `main` couldn't take cleanly onto `into`.
fn check_main_checkout(git: &Git, main: &Path, into: &str, branch: &str) -> Result<(), CoreError> {
    check_main_ready(git, main, into)?;
    let conflicts = git.merge_conflicts(main, into, branch)?;
    if !conflicts.is_empty() {
        return Err(CoreError::invalid(format!(
            "This stream's branch conflicts with {into} in {}. Merge {into} into the stream and resolve the conflicts first.",
            conflicts.join(", ")
        )));
    }
    // `git merge` refuses to overwrite untracked files, but only partway
    // through and in git's words.
    let untracked = git.untracked_paths(main)?;
    if !untracked.is_empty() {
        let incoming = git.changed_paths_between(main, into, branch)?;
        let blocking: Vec<&str> = incoming
            .iter()
            .filter(|path| untracked.contains(*path))
            .map(String::as_str)
            .collect();
        if !blocking.is_empty() {
            return Err(CoreError::invalid(format!(
                "The main checkout has untracked files the merge would overwrite: {}. Move or delete them before merging into {into}.",
                blocking.join(", ")
            )));
        }
    }
    Ok(())
}

impl Core {
    /// The main branch the stream was merged into, while that merge still
    /// covers its work. New commits on the branch or uncommitted changes in
    /// its worktree are work to merge again. A worktree that's gone can't
    /// have any.
    pub(crate) fn current_local_merge(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<String>, CoreError> {
        let merged = merged_into(&*self.lock()?, stream_id)?;
        self.local_merge_still_current(stream_id, merged)
    }

    /// [`Self::current_local_merge`] for a merge already read from the
    /// database.
    pub(crate) fn local_merge_still_current(
        &self,
        stream_id: StreamId,
        merged: Option<String>,
    ) -> Result<Option<String>, CoreError> {
        let Some(into) = merged else {
            return Ok(None);
        };
        let Ok(Some(environment)) = self.code_checkout(stream_id) else {
            return Ok(Some(into));
        };
        if environment.kind != EnvironmentKind::Worktree {
            return Ok(Some(into));
        }
        let git = self.git()?;
        let worktree = Path::new(&environment.path);
        let covered =
            git.is_ancestor(worktree, "HEAD", &into)? && !git.worktree_status(worktree)?.is_dirty();
        Ok(covered.then_some(into))
    }

    /// Claims every other stream's use of the repository's main checkout,
    /// refusing while an agent is working there.
    fn claim_main_checkout(
        &self,
        repository: &crate::domain::Repository,
    ) -> Result<Vec<crate::sessions::EnvironmentClaim<'_>>, CoreError> {
        let environments = db::active_environments(&*self.lock()?)?;
        let mut claims = Vec::new();
        for environment in environments.iter().filter(|environment| {
            environment.repository_id == Some(repository.id)
                && environment.kind == EnvironmentKind::LocalCheckout
        }) {
            if let Some(session) = self.active_session_for_environment(environment, None)? {
                return Err(CoreError::invalid(format!(
                    "The session \u{201c}{}\u{201d} is working in the main checkout. Wait for it or interrupt it before merging.",
                    session.title
                )));
            }
            claims.push(self.claim_environment(environment, None)?);
        }
        Ok(claims)
    }

    pub(crate) fn merge_into_base(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        self.merge_locally(id, stream_id, None)
    }

    /// Commits `paths`, which must be every uncommitted change, then merges.
    /// What would refuse the merge whatever was committed is refused first,
    /// so nothing is committed then.
    pub(crate) fn commit_and_merge_into_base(
        &self,
        id: ActionId,
        stream_id: StreamId,
        commit: &LocalCommit,
    ) -> Result<ActionOutcome, CoreError> {
        if commit.title.trim().is_empty() {
            return Err(CoreError::invalid("Give the commit a message."));
        }
        if commit.paths.is_empty() {
            return Err(CoreError::invalid("Choose the files to commit."));
        }
        self.merge_locally(id, stream_id, Some(commit))
    }

    fn merge_locally(
        &self,
        id: ActionId,
        stream_id: StreamId,
        commit: Option<&LocalCommit>,
    ) -> Result<ActionOutcome, CoreError> {
        let repository = {
            let conn = self.lock()?;
            let stream = db::require_stream(&conn, stream_id)?;
            let repository_id = stream.repository_id.ok_or_else(|| {
                CoreError::invalid("This stream has no repository to merge into.")
            })?;
            db::require_repository(&conn, repository_id)?
        };
        if repository.repo.is_some() {
            return Err(CoreError::invalid(
                "This repository is on GitHub. Merge its pull request instead.",
            ));
        }
        let into = repository.default_branch.as_str();
        let _preparing = self.begin_preparing(stream_id)?;
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no worktree to merge."))?;
        if environment.kind != EnvironmentKind::Worktree {
            return Err(CoreError::invalid(
                "This stream works in the main checkout, so there's no separate branch to merge.",
            ));
        }
        let _claim = self.claim_environment(&environment, None)?;
        // Streams working in the main checkout: no agent may change it while
        // the merge moves its branch.
        let _main_claims = self.claim_main_checkout(&repository)?;
        let git = self.git()?;
        let worktree = Path::new(&environment.path);
        let main = Path::new(&repository.clone_path);
        let branch = environment.branch.as_str();

        let committed = match commit {
            Some(commit) => {
                Some(self.commit_before_merging(&git, (worktree, main), into, commit)?)
            }
            None => None,
        };
        let title = commit.map_or("", |commit| commit.title.trim());
        let merged = merge_committed(&git, (worktree, main), (into, branch)).and_then(|()| {
            let fast_forward = git.is_ancestor(main, into, branch)?;
            git.merge_branch(main, branch)?;
            let sha = git.resolve_commit(main, "HEAD")?.ok_or_else(|| {
                CoreError::invalid(format!("{into} has no commit after merging."))
            })?;
            Ok((fast_forward, sha))
        });
        let (fast_forward, sha) = match (merged, &committed) {
            (Ok(merged), _) => merged,
            (Err(error), None) => return Err(error),
            // The commit stands even though the merge didn't happen, so the
            // stream records it before the action fails.
            (Err(error), Some((commit_sha, files))) => {
                let mut conn = self.lock()?;
                let tx = conn.transaction()?;
                let _stream = self.record_commit(&tx, id, stream_id, commit_sha, title, *files)?;
                tx.commit()?;
                return Err(CoreError::invalid(format!(
                    "Committed your changes, but didn't merge them. {error}"
                )));
            }
        };
        self.commit(id, |tx| {
            let stream = match &committed {
                Some((commit_sha, files)) => {
                    self.record_commit(tx, id, stream_id, commit_sha, title, *files)?
                }
                None => db::require_stream(tx, stream_id)?,
            };
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::MergedLocally {
                        branch: branch.to_owned(),
                        into: into.to_owned(),
                        sha: sha.clone(),
                    },
                ),
            )?;
            Ok(ActionOutcome::MergedIntoBase {
                stream,
                into: into.to_owned(),
                sha: sha.clone(),
                fast_forward,
            })
        })
    }

    /// Commits every uncommitted change, once the main checkout is ready for
    /// the merge that follows. Returns the commit and how many files it has.
    fn commit_before_merging(
        &self,
        git: &Git,
        (worktree, main): (&Path, &Path),
        into: &str,
        commit: &LocalCommit,
    ) -> Result<(String, usize), CoreError> {
        let changed = self.uncommitted_paths(worktree)?;
        let left: Vec<&str> = changed
            .iter()
            .filter(|path| !commit.paths.contains(*path))
            .map(String::as_str)
            .collect();
        if !left.is_empty() {
            return Err(CoreError::invalid(format!(
                "Commit and merge commits every change. Include {}, or commit some files first.",
                left.join(", ")
            )));
        }
        check_main_ready(git, main, into)?;
        self.commit_paths_in(worktree, &commit.paths, &commit.title, &commit.body)
    }
}

/// Refuses a merge of the stream's committed work that couldn't finish
/// cleanly.
fn merge_committed(
    git: &Git,
    (worktree, main): (&Path, &Path),
    (into, branch): (&str, &str),
) -> Result<(), CoreError> {
    if git.worktree_status(worktree)?.is_dirty() {
        return Err(CoreError::invalid(
            "Commit or discard the stream's uncommitted changes before merging.",
        ));
    }
    if git.is_ancestor(main, branch, into)? {
        return Err(CoreError::invalid(format!(
            "Nothing to merge: this stream has no commits that aren't on {into}."
        )));
    }
    check_main_checkout(git, main, into, branch)
}

/// What commit and merge commits.
pub(crate) struct LocalCommit {
    pub(crate) paths: Vec<String>,
    pub(crate) title: String,
    pub(crate) body: String,
}
