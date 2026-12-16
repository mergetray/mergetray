//! SQLite access for pull requests.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{PullRequest, PullRequestState};
use crate::domain::RepoRef;
use crate::error::CoreError;
use crate::ids::{PullRequestId, StreamId};

const COLUMNS: &str = "id, stream_id, repo_owner, repo_name, snapshot_json, fetched_at, created_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<PullRequest> {
    Ok(PullRequest {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        repo: RepoRef {
            owner: row.get(2)?,
            name: row.get(3)?,
        },
        snapshot: crate::db::json_column(row, 4)?,
        fetched_at: row.get(5)?,
        created_at: row.get(6)?,
    })
}

pub(crate) fn insert(conn: &Connection, pull_request: &PullRequest) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            pull_request.id,
            pull_request.stream_id,
            pull_request.repo.owner,
            pull_request.repo.name,
            pull_request.snapshot.number,
            pull_request.snapshot.state,
            serde_json::to_string(&pull_request.snapshot)?,
            pull_request.fetched_at,
            pull_request.created_at
        ],
    )?;
    remember_engagement(conn, pull_request)?;
    crate::review_comments::sync_github_threads(
        conn,
        pull_request.stream_id,
        &pull_request.snapshot,
        pull_request.fetched_at,
    )?;
    Ok(())
}

/// Drops a pull request, when a new one takes the place of one closed without merging.
pub(crate) fn delete(conn: &Connection, pull: &PullRequest) -> Result<(), CoreError> {
    crate::review_comments::prune_github_threads(conn, pull.stream_id, &[])?;
    let _rows = conn.execute("DELETE FROM pull_requests WHERE id = ?1", [pull.id])?;
    Ok(())
}

pub(crate) fn move_to_stream(
    conn: &Connection,
    id: PullRequestId,
    stream_id: StreamId,
) -> Result<(), CoreError> {
    let previous = load(conn, id)?;
    if let Some(pull) = &previous
        && pull.stream_id != stream_id
        && crate::review_comments::github_threads_selected(conn, pull.stream_id)?
    {
        return Err(CoreError::invalid(
            "Wait for the review or addressing run on this pull request's comments to finish before moving it.",
        ));
    }
    let _rows = conn.execute(
        "UPDATE pull_requests SET stream_id = ?2 WHERE id = ?1",
        params![id, stream_id],
    )?;
    if let Some(pull) = previous {
        // The rows move as they are: the stored snapshot is not a fresh
        // observation, so replaying it could undo a confirmed change.
        crate::review_comments::move_github_threads(conn, pull.stream_id, stream_id)?;
    }
    Ok(())
}

/// Records a freshly observed snapshot and projects its review threads.
pub(crate) fn save_snapshot(
    conn: &Connection,
    pull_request: &PullRequest,
) -> Result<(), CoreError> {
    save_stored_snapshot(conn, pull_request)?;
    crate::review_comments::sync_github_threads(
        conn,
        pull_request.stream_id,
        &pull_request.snapshot,
        pull_request.fetched_at,
    )?;
    Ok(())
}

/// Rewrites a snapshot derived from the stored one (such as recomputed
/// filtered counts) without treating its review threads as new observations.
pub(crate) fn save_stored_snapshot(
    conn: &Connection,
    pull_request: &PullRequest,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE pull_requests SET state = ?2, snapshot_json = ?3, fetched_at = ?4 WHERE id = ?1",
        params![
            pull_request.id,
            pull_request.snapshot.state,
            serde_json::to_string(&pull_request.snapshot)?,
            pull_request.fetched_at
        ],
    )?;
    remember_engagement(conn, pull_request)?;
    Ok(())
}

pub(crate) fn load(conn: &Connection, id: PullRequestId) -> Result<Option<PullRequest>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM pull_requests WHERE id = ?1"),
            params![id],
            from_row,
        )
        .optional()?)
}

pub(crate) fn by_number(
    conn: &Connection,
    repo: &RepoRef,
    number: u32,
) -> Result<Option<PullRequest>, CoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM pull_requests
                 WHERE lower(repo_owner) = lower(?1) AND lower(repo_name) = lower(?2) AND number = ?3"
            ),
            params![repo.owner, repo.name, number],
            from_row,
        )
        .optional()?)
}

/// A stream's pull request. A stream has at most one.
pub(crate) fn for_stream(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<PullRequest>, CoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM pull_requests WHERE stream_id = ?1"
        ))?
        .query_row(params![stream_id], from_row)
        .optional()?)
}

pub(crate) fn all(conn: &Connection) -> Result<Vec<PullRequest>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM pull_requests ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn for_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<Vec<PullRequest>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM pull_requests
         WHERE stream_id IN (SELECT value FROM json_each(?1))
         ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([serde_json::to_string(stream_ids)?], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The newest PR whose head is this PR's base, regardless of its stream or state.
pub(crate) fn stack_base(
    conn: &Connection,
    pull: &PullRequest,
) -> Result<Option<PullRequest>, CoreError> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM pull_requests
             WHERE repo_owner = ?1 AND repo_name = ?2
             AND json_extract(snapshot_json, '$.headBranch') = ?3 AND id != ?4
             ORDER BY created_at DESC, id DESC LIMIT 1"
        ))?
        .query_row(
            params![
                pull.repo.owner,
                pull.repo.name,
                pull.snapshot.base_branch,
                pull.id
            ],
            from_row,
        )
        .optional()?)
}

pub(crate) fn open(conn: &Connection) -> Result<Vec<PullRequest>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM pull_requests WHERE state = ?1 ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map(params![PullRequestState::Open], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn remember_engagement(conn: &Connection, pull: &PullRequest) -> Result<(), CoreError> {
    if pull.snapshot.viewer_review.is_some() || pull.snapshot.viewer_mentioned {
        let _rows = conn.execute(
            "UPDATE streams SET involvement_engaged = 1 WHERE id = ?1",
            [pull.stream_id],
        )?;
    }
    Ok(())
}
