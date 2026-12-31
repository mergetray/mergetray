//! SQLite access for pull requests.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::PullRequest;
use crate::domain::RepoRef;
use crate::error::CoreError;
use crate::ids::{PullRequestId, StreamId};
use crate::time::Timestamp;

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

/// Just the state of a stream's pull request, without deserializing its snapshot.
pub(crate) fn state_for_stream(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<super::PullRequestState>, CoreError> {
    Ok(conn
        .prepare_cached("SELECT state FROM pull_requests WHERE stream_id = ?1")?
        .query_row(params![stream_id], |row| row.get(0))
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

/// Every pull request for stream summary projection: full snapshots for open
/// pull requests (via `pull_requests_open`), and compact header-only snapshots
/// from `pull_request_summaries` for closed/merged history so `list_streams`
/// avoids reading and deserializing historical bodies, threads, timelines,
/// files, deployments, and avatars.
pub(crate) fn all_for_summaries(conn: &Connection) -> Result<Vec<PullRequest>, CoreError> {
    let mut pulls = open(conn)?;
    let mut statement = conn.prepare_cached(
        "SELECT pull_request_id, stream_id, repo_owner, repo_name, summary_json, fetched_at, created_at
         FROM pull_request_summaries",
    )?;
    for pull in statement.query_map([], from_row)? {
        pulls.push(pull?);
    }
    pulls.sort_by_key(|pull| (pull.created_at, pull.id));
    Ok(pulls)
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
    // Literal `'open'` lets SQLite use the `pull_requests_open` partial index.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM pull_requests WHERE state = 'open' ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([], from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Open pull request fields needed to decide polling intervals, without
/// deserializing full `snapshot_json` blobs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenPullSchedule {
    pub id: PullRequestId,
    pub stream_id: StreamId,
    pub checks_state: super::ChecksState,
    pub mergeable: super::Mergeability,
}

pub(crate) fn open_schedule_info(conn: &Connection) -> Result<Vec<OpenPullSchedule>, CoreError> {
    // Literal `'open'` lets SQLite use the `pull_requests_open` partial index.
    let mut statement = conn.prepare_cached(
        "SELECT id, stream_id,
                json_extract(snapshot_json, '$.checks.state'),
                json_extract(snapshot_json, '$.mergeable')
         FROM pull_requests
         WHERE state = 'open'
         ORDER BY created_at, id",
    )?;
    Ok(statement
        .query_map([], |row| {
            Ok(OpenPullSchedule {
                id: row.get(0)?,
                stream_id: row.get(1)?,
                checks_state: row.get(2)?,
                mergeable: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Loads specific pull requests in creation order.
pub(crate) fn by_ids(
    conn: &Connection,
    ids: &[PullRequestId],
) -> Result<Vec<PullRequest>, CoreError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM pull_requests
         WHERE id IN (SELECT value FROM json_each(?1))
         ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([serde_json::to_string(ids)?], from_row)?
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

/// How many of a base branch's latest pull requests show whether it runs checks.
const CHECKS_HISTORY_PULLS: u32 = 5;
/// How far back those pull requests count: older ones may predate the
/// repository's current CI.
const CHECKS_HISTORY_MILLIS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Whether GitHub has reported checks on one of the latest pull requests in
/// `repo` into `base_branch`, other than #`except`, seen within the last 30
/// days, so a new one there should get them too. Older pull requests, and
/// ones into other branches, may run under different CI or none.
pub(crate) fn base_branch_runs_checks(
    conn: &Connection,
    repo: &RepoRef,
    base_branch: &str,
    except: u32,
    now: Timestamp,
) -> Result<bool, CoreError> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (
                 SELECT 1 FROM (
                     SELECT snapshot_json FROM pull_requests
                     WHERE lower(repo_owner) = lower(?1) AND lower(repo_name) = lower(?2)
                       AND number != ?3
                       AND json_extract(snapshot_json, '$.baseBranch') = ?4
                       AND fetched_at >= ?5
                     ORDER BY fetched_at DESC
                     LIMIT ?6
                 )
                 WHERE json_extract(snapshot_json, '$.checks.state') != 'none'
                    OR json_array_length(snapshot_json, '$.checks.runs') > 0
             )",
        )?
        .query_row(
            params![
                repo.owner,
                repo.name,
                except,
                base_branch,
                now.plus_millis(-CHECKS_HISTORY_MILLIS),
                CHECKS_HISTORY_PULLS,
            ],
            |row| row.get(0),
        )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_skips_historical_closed_and_merged_pull_requests() {
        let mut conn = crate::db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        conn.execute_batch(
            r#"WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
               INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                          snapshot_json, fetched_at, created_at)
               SELECT printf('00000000-0000-7000-c000-%012d', i),
                      printf('00000000-0000-7000-8000-%012d', i),
                      'acme', 'widgets', i,
                      CASE WHEN i IN (500, 1500) THEN 'open'
                           WHEN i % 2 = 0 THEN 'merged' ELSE 'closed' END,
                      json_set('{"title":"PR","url":"","isDraft":false,"viewerIsAuthor":true,
                                 "reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],
                                 "reviewRequestedFrom":[],"checks":{"state":"none","passed":0,"failed":0,
                                 "pending":0,"failing":[]},"mergeable":"unknown","mergeState":"",
                                 "autoMerge":false,"additions":0,"deletions":0,"changedFiles":0,"updatedAt":""}',
                               '$.number', i,
                               '$.state', CASE WHEN i IN (500, 1500) THEN 'open'
                                               WHEN i % 2 = 0 THEN 'merged' ELSE 'closed' END,
                               '$.headBranch', 'branch-' || i, '$.baseBranch', 'main', '$.headSha', 'sha'),
                      1000, i
               FROM n;"#,
        )
        .unwrap();

        let steps = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let counter = std::sync::Arc::clone(&steps);
        conn.progress_handler(
            100,
            Some(move || {
                let _previous = counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        let pulls = open(&conn).unwrap();
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();

        let numbers: Vec<u32> = pulls.iter().map(|pull| pull.snapshot.number).collect();
        assert_eq!(numbers, vec![500, 1500]);
        let hundreds = steps.load(std::sync::atomic::Ordering::Relaxed);
        assert!(
            hundreds < 10,
            "open() took {hundreds} hundred VM steps instead of using a partial open index"
        );
    }

    #[test]
    fn all_for_summaries_keeps_open_details_and_strips_historical_blobs() {
        let conn = crate::db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let make_json = |number: u32, state: &str| {
            serde_json::json!({
                "number": number,
                "title": format!("PR #{number}"),
                "body": "B".repeat(2048),
                "url": format!("https://github.com/acme/widgets/pull/{number}"),
                "state": state,
                "isDraft": false,
                "headBranch": format!("branch-{number}"),
                "headSha": format!("sha-{number}"),
                "baseBranch": "main",
                "author": "alice",
                "viewerIsAuthor": true,
                "reviewRequestedFromViewer": false,
                "approvedBy": ["bob"],
                "changesRequestedBy": [],
                "reviewRequestedFrom": [],
                "unresolvedThreads": 1,
                "reviewThreads": [{"id": "t1", "resolved": false, "outdated": false, "body": "thread body", "createdAt": "2026-05-01T00:00:00Z", "comments": 1}],
                "checks": {"state": "passing", "passed": 2, "failed": 0, "pending": 0, "failing": [], "runs": []},
                "mergeable": "mergeable",
                "mergeState": "clean",
                "autoMerge": false,
                "additions": 12,
                "deletions": 3,
                "changedFiles": 1,
                "files": [{"path": "src/main.rs", "additions": 12, "deletions": 3}],
                "updatedAt": "2026-05-01T00:00:00Z",
                "timeline": [{"kind": "comment", "text": "c", "occurredAt": "", "body": "timeline body"}],
                "deployments": [{"environment": "prod", "state": "active", "url": null, "sha": "sha", "creator": null, "updatedAt": ""}],
                "avatars": {"alice": "https://example.com/a.png"}
            })
            .to_string()
        };
        for (i, state) in [(1_u32, "merged"), (2, "open"), (3, "closed"), (4, "open")] {
            let _rows = conn
                .execute(
                    "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                     VALUES (?1, ?2, 'acme', 'widgets', ?3, ?4, ?5, 1000, ?6)",
                    params![
                        format!("00000000-0000-7000-c000-{i:012}"),
                        format!("00000000-0000-7000-8000-{i:012}"),
                        i,
                        state,
                        make_json(i, state),
                        i64::from(i) * 100
                    ],
                )
                .unwrap();
        }

        let summary_pulls = all_for_summaries(&conn).unwrap();
        let full_pulls = all(&conn).unwrap();

        let summary_numbers: Vec<u32> = summary_pulls.iter().map(|p| p.snapshot.number).collect();
        let full_numbers: Vec<u32> = full_pulls.iter().map(|p| p.snapshot.number).collect();
        assert_eq!(summary_numbers, vec![1, 2, 3, 4]);
        assert_eq!(summary_numbers, full_numbers);

        // Open PRs retain full snapshots (including review_threads and timeline).
        for idx in [1, 3] {
            assert_eq!(summary_pulls[idx], full_pulls[idx]);
            assert_eq!(summary_pulls[idx].snapshot.review_threads.len(), 1);
            assert_eq!(summary_pulls[idx].snapshot.timeline.len(), 1);
        }
        // Historical closed/merged PRs omit heavy blobs while preserving summary metadata.
        for idx in [0, 2] {
            let pull = &summary_pulls[idx];
            let full = &full_pulls[idx];
            assert_eq!(pull.id, full.id);
            assert_eq!(pull.stream_id, full.stream_id);
            assert_eq!(pull.repo, full.repo);
            assert_eq!(pull.fetched_at, full.fetched_at);
            assert_eq!(pull.created_at, full.created_at);
            assert_eq!(pull.snapshot.state, full.snapshot.state);
            assert_eq!(pull.snapshot.head_branch, full.snapshot.head_branch);
            assert_eq!(pull.snapshot.base_branch, full.snapshot.base_branch);
            assert_eq!(pull.snapshot.approved_by, full.snapshot.approved_by);
            assert!(pull.snapshot.body.is_empty());
            assert!(pull.snapshot.review_threads.is_empty());
            assert!(pull.snapshot.timeline.is_empty());
            assert!(pull.snapshot.files.is_empty());
            assert!(pull.snapshot.deployments.is_empty());
            assert!(pull.snapshot.avatars.is_empty());
        }
    }
}
