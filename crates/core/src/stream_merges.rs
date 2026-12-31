//! What a stream's branch was compared against when it merged.
//!
//! Once a branch is in its base branch (a fast-forward, or a merge commit), the
//! live merge base of the two is the branch head itself, and the Code tab would
//! show nothing. A merge path that moves the base branch itself records the
//! base it saw right before the move, so the stream keeps showing what it
//! merged. GitHub merges need no record: their merge commit's first parent is
//! the base branch right before the merge (see `Core::branch_base`).
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::CoreError;
use crate::ids::StreamId;
use crate::time::Timestamp;
use crate::tools::git::Git;

/// A stream's branch, as it merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StreamMerge {
    /// The branch commit that merged.
    pub head: String,
    /// The merge base of `head` and the base branch right before it moved.
    pub base: String,
    /// The base branch's commit once the branch was in it. For a
    /// fast-forward, `head`.
    pub merge_commit: String,
    /// The branch it merged into, such as `main`.
    pub into_branch: String,
}

impl StreamMerge {
    /// The record for `head` merging into `into_branch`, which was at
    /// `base_tip_before` until the merge moved it to `merge_commit`. Read
    /// `base_tip_before` before moving the branch: afterwards the merge base
    /// is `head` itself.
    #[cfg_attr(
        not(feature = "test-fakes"),
        expect(
            dead_code,
            reason = "the local merge action will call it; until then only tests do"
        )
    )]
    pub(crate) fn before_moving(
        git: &Git,
        repository: &Path,
        head: &str,
        base_tip_before: &str,
        merge_commit: &str,
        into_branch: &str,
    ) -> Result<Self, CoreError> {
        Ok(Self {
            head: head.to_owned(),
            base: git.merge_base(repository, head, base_tip_before)?,
            merge_commit: merge_commit.to_owned(),
            into_branch: into_branch.to_owned(),
        })
    }
}

/// Records how the stream's branch merged, in the merge action's transaction.
/// A later merge of the same stream replaces it.
#[cfg_attr(
    not(feature = "test-fakes"),
    expect(
        dead_code,
        reason = "the local merge action will call it; until then only tests do"
    )
)]
pub(crate) fn record(
    tx: &Connection,
    stream_id: StreamId,
    merge: &StreamMerge,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _written = tx.execute(
        "INSERT INTO stream_merges (stream_id, head, base, merge_commit, into_branch, merged_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (stream_id) DO UPDATE SET
             head = excluded.head, base = excluded.base, merge_commit = excluded.merge_commit,
             into_branch = excluded.into_branch, merged_at = excluded.merged_at",
        params![
            stream_id,
            merge.head,
            merge.base,
            merge.merge_commit,
            merge.into_branch,
            now
        ],
    )?;
    Ok(())
}

pub(crate) fn load(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<StreamMerge>, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT head, base, merge_commit, into_branch FROM stream_merges WHERE stream_id = ?1",
        )?
        .query_row(params![stream_id], |row| {
            Ok(StreamMerge {
                head: row.get(0)?,
                base: row.get(1)?,
                merge_commit: row.get(2)?,
                into_branch: row.get(3)?,
            })
        })
        .optional()?)
}

#[cfg(feature = "test-fakes")]
impl crate::Core {
    /// Records a merge as a merge path that moves the base branch itself
    /// would, for tests until such a path exists to drive.
    #[doc(hidden)]
    pub fn record_stream_merge_for_tests(
        &self,
        stream_id: StreamId,
        head: &str,
        base_tip_before: &str,
        merge_commit: &str,
        into_branch: &str,
    ) -> Result<(), CoreError> {
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid("The stream has no worktree."))?;
        let merge = StreamMerge::before_moving(
            &self.git()?,
            Path::new(&environment.path),
            head,
            base_tip_before,
            merge_commit,
            into_branch,
        )?;
        record(&*self.lock()?, stream_id, &merge, self.now())
    }
}
