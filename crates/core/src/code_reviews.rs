//! Durable evidence from a review turn. Completion is explicitly reported and
//! only becomes successful when that same turn finishes successfully.
use std::fmt::Write as _;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::db;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, CodeReviewId, EventId, ReviewCommentId, SessionId, StreamId};
use crate::sessions::{Session, SessionState, store};
use crate::time::Timestamp;

text_enum!(
    /// A completed review can have zero findings; an incomplete one cannot say so.
    ReviewStatus {
        Running => "running",
        Completed => "completed",
        Incomplete => "incomplete",
        Failed => "failed",
    }
);

text_enum!(
    ReviewKind {
        Review => "review",
        Address => "address",
    }
);

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeReview {
    pub id: CodeReviewId,
    pub kind: ReviewKind,
    pub comment_ids: Vec<ReviewCommentId>,
    pub previous_review_id: Option<CodeReviewId>,
    pub verified_comment_ids: Vec<ReviewCommentId>,
    pub session_id: SessionId,
    pub turn_id: Option<String>,
    /// A Git tree pinned under refs/mergetray/reviews/<id>, including dirty files.
    pub snapshot: Option<String>,
    pub head: Option<String>,
    pub status: ReviewStatus,
    pub reviewed_files: Vec<String>,
    pub finding_count: u32,
    pub detail: Option<String>,
    pub created_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    pub comments_cleared_at: Option<Timestamp>,
}

pub(crate) fn list(conn: &Connection, stream: StreamId) -> Result<Vec<CodeReview>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT id, session_id, turn_id, snapshot, head, status, reviewed_files,
                detail, created_at, finished_at, finding_count, kind, comment_ids, previous_review_id, verified_comment_ids, comments_cleared_at FROM code_reviews
         WHERE stream_id = ?1 ORDER BY created_at, rowid",
    )?;
    Ok(statement
        .query_map([stream], |row| {
            Ok(CodeReview {
                id: row.get(0)?,
                session_id: row.get(1)?,
                turn_id: row.get(2)?,
                snapshot: row.get(3)?,
                head: row.get(4)?,
                status: row.get(5)?,
                reviewed_files: db::json_column(row, 6)?,
                detail: row.get(7)?,
                created_at: row.get(8)?,
                finished_at: row.get(9)?,
                finding_count: row.get(10)?,
                kind: row.get(11)?,
                comment_ids: db::json_column(row, 12)?,
                previous_review_id: row.get(13)?,
                verified_comment_ids: db::json_column(row, 14)?,
                comments_cleared_at: row.get(15)?,
            })
        })?
        .collect::<Result<_, _>>()?)
}

const REVIEW_TOOLS_CONTRACT: &str = "\n\nMergeTray review tools: use read_review_diff (branch_base) for the review snapshot and Code tab line numbers, check list_review_comments first, post each new finding with add_review_comment, and call report_review_coverage with complete: true when finished (even with no findings). If blocked, explain what remains and do not set complete: true.";

/// The saved instructions remain editable; MergeTray's review tool contract
/// (and re-review evidence when applicable) is appended for this launch.
pub(crate) fn review_context(
    conn: &Connection,
    stream: StreamId,
    prompt: &mut String,
) -> Result<Option<CodeReviewId>, CoreError> {
    let previous = list(conn, stream)?
        .into_iter()
        .rev()
        .find(|r| r.kind == ReviewKind::Review && r.comments_cleared_at.is_none());
    let Some(previous) = previous else {
        prompt.push_str(REVIEW_TOOLS_CONTRACT);
        return Ok(None);
    };
    let tree = previous.snapshot.as_deref().ok_or_else(|| {
        CoreError::invalid(
            "The previous review has no code snapshot. Its comparison is unavailable.",
        )
    })?;
    let diff_guidance = if previous.status == ReviewStatus::Completed {
        "Use read_review_diff (previous_review) to see what changed since then (branch_base for Code tab line numbers)."
    } else {
        "That earlier review did not finish, so it does not establish full coverage — inspect the full branch_base diff with read_review_diff (and previous_review to see changes since then)."
    };
    let _written = write!(
        prompt,
        "\n\nRe-review after review {} ({}, tree {tree}). {diff_guidance} Verify every earlier comment below with update_review_comment and a brief reply (resolved, open, or wont_fix) instead of duplicating it. Post new findings with add_review_comment (suggestions and nits apply only to lines changed since the earlier review). Call report_review_coverage with complete: true only after verifying all earlier comments and finishing; if blocked, explain what remains without setting complete: true.\n\nEarlier comments:\n",
        previous.id, previous.status,
    );
    let earlier_comments: Vec<_> = crate::review_comments::stream_comments(conn, stream)?
        .into_iter()
        .filter(|c| {
            c.review_id.is_some()
                || !matches!(
                    c.author,
                    crate::review_comments::CommentAuthor::Github { .. }
                )
        })
        .collect();
    prompt.push_str(&serde_json::to_string_pretty(&earlier_comments)?);
    Ok(Some(previous.id))
}

pub(crate) fn begin(
    conn: &Connection,
    session: &Session,
    id: CodeReviewId,
    snapshot: Result<(&str, &str), String>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let (tree, head, detail) = match snapshot {
        Ok((tree, head)) => (Some(tree), Some(head), None),
        Err(error) => (None, None, Some(error)),
    };
    let status = if detail.is_some() {
        ReviewStatus::Failed
    } else {
        ReviewStatus::Running
    };
    let previous = match &session.task {
        Some(crate::prompts::AgentTask::LocalReview {
            previous_review_id, ..
        }) => *previous_review_id,
        _ => None,
    };
    let address_ids = session
        .task
        .as_ref()
        .map_or(&[][..], crate::prompts::AgentTask::address_comment_ids);
    let (kind, comments) = if !address_ids.is_empty()
        || matches!(
            session.task,
            Some(crate::prompts::AgentTask::AddressComments { .. })
        ) {
        (ReviewKind::Address, address_ids.to_vec())
    } else {
        (
            ReviewKind::Review,
            if previous.is_some() {
                crate::review_comments::stream_comments(conn, session.stream_id)?
                    .into_iter()
                    .filter(|c| {
                        c.review_id.is_some()
                            || !matches!(
                                c.author,
                                crate::review_comments::CommentAuthor::Github { .. }
                            )
                    })
                    .map(|c| c.id)
                    .collect()
            } else {
                Vec::new()
            },
        )
    };
    let _inserted = conn.execute(
        "INSERT INTO code_reviews(id, stream_id, session_id, snapshot, head, status, detail, created_at, kind, comment_ids, previous_review_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![id, session.stream_id, session.id, tree, head, status, detail, now, kind, serde_json::to_string(&comments)?, previous],
    )?;
    record(conn, session, id, status, None, now)
}

fn record(
    conn: &Connection,
    session: &Session,
    review_id: CodeReviewId,
    status: ReviewStatus,
    action_id: Option<ActionId>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let stream = db::require_stream(conn, session.stream_id)?;
    db::insert_event(
        conn,
        &Event {
            id: EventId::generate(),
            stream_id: Some(stream.id),
            repository_id: stream.repository_id,
            action_id,
            payload: EventPayload::CodeReviewChanged { review_id, status },
            occurred_at: now,
        },
    )
}

/// Called in the session's state transaction, including failures before turn/start.
pub(crate) fn settle(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    if session.state.is_active() {
        return Ok(());
    }
    let mut statement = conn.prepare("SELECT id, completion_reported, status, detail, kind, comment_ids FROM code_reviews WHERE session_id = ?1 AND finished_at IS NULL")?;
    let pending = statement
        .query_map([session.id], |row| {
            Ok((
                row.get::<_, CodeReviewId>(0)?,
                row.get::<_, bool>(1)?,
                row.get::<_, ReviewStatus>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, ReviewKind>(4)?,
                db::json_column::<Vec<ReviewCommentId>>(row, 5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, reported, previous, error, kind, comments) in pending {
        let reported = if kind == ReviewKind::Address {
            !conn.query_row("SELECT EXISTS(SELECT 1 FROM review_comments WHERE id IN (SELECT value FROM json_each(?1)) AND status = 'open')", [serde_json::to_string(&comments)?], |row| row.get::<_, bool>(0))?
        } else {
            reported
        };
        let status = if previous == ReviewStatus::Failed || session.state != SessionState::Idle {
            ReviewStatus::Failed
        } else if reported {
            ReviewStatus::Completed
        } else {
            ReviewStatus::Incomplete
        };
        let detail = match status {
            ReviewStatus::Incomplete => Some(if kind == ReviewKind::Address {
                "The agent stopped with selected comments still open."
            } else {
                "The agent finished without reporting review completion."
            }),
            ReviewStatus::Failed => Some(
                error
                    .as_deref()
                    .or(session.state_detail.as_deref())
                    .unwrap_or(if kind == ReviewKind::Address {
                        "The addressing turn failed or was interrupted."
                    } else {
                        "The review turn failed or was interrupted."
                    }),
            ),
            ReviewStatus::Running | ReviewStatus::Completed => None,
        };
        let _updated = conn.execute(
            "UPDATE code_reviews SET status = ?2, detail = ?3, finished_at = ?4 WHERE id = ?1",
            params![id, status, detail, session.updated_at],
        )?;
        let _cleared = conn.execute(
            "UPDATE review_comments SET fixing_session_id = NULL WHERE fixing_session_id = ?1",
            [session.id],
        )?;
        record(conn, session, id, status, None, session.updated_at)?;
    }
    Ok(())
}

pub(crate) fn active(conn: &Connection, session_id: SessionId) -> Result<CodeReviewId, CoreError> {
    active_kind(conn, session_id, ReviewKind::Review)
}

pub(crate) fn active_address(
    conn: &Connection,
    session: SessionId,
) -> Result<CodeReviewId, CoreError> {
    active_kind(conn, session, ReviewKind::Address)
}

fn active_kind(
    conn: &Connection,
    session_id: SessionId,
    kind: ReviewKind,
) -> Result<CodeReviewId, CoreError> {
    let session = store::require_session(conn, session_id)?;
    if !session.state.is_active() || session.ended_at.is_some() {
        return Err(CoreError::invalid(
            "This session has no active review turn.",
        ));
    }
    conn.query_row(
        "SELECT id FROM code_reviews WHERE session_id = ?1 AND turn_id = ?2 AND status = 'running' AND kind = ?3",
        params![session_id, session.current_turn_id, kind],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| CoreError::invalid("This turn has no active code review."))
}

/// Read only the finding's file, comparing immutable trees and literal paths.
fn changed_line(
    command: &crate::tools::process::Invocation,
    before: &str,
    after: &str,
    path: &str,
    side: crate::review_comments::CommentSide,
    line: u32,
    text: &str,
) -> Result<bool, CoreError> {
    use crate::review_comments::CommentSide;
    let before = crate::tools::git::check_ref_arg(before, "revision")?;
    let after = crate::tools::git::check_ref_arg(after, "revision")?;
    let diff = command
        .clone()
        .args([
            "--literal-pathspecs",
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--no-renames",
            "-U0",
            "--end-of-options",
            before,
            after,
            "--",
            path,
        ])
        .run()?
        .stdout;
    Ok(crate::stream_code::parse_file(path.to_owned(), &diff)
        .hunks
        .iter()
        .flat_map(|h| &h.lines)
        .any(|entry| {
            entry.text == text
                && match side {
                    CommentSide::New => entry.new_line == Some(line),
                    CommentSide::Old => entry.old_line == Some(line),
                }
        }))
}

impl Core {
    /// Compare the active review's pinned snapshot against one of its bases.
    pub fn read_review_diff(
        &self,
        session_id: SessionId,
        comparison: ReviewComparison,
        path: Option<&str>,
    ) -> Result<ReviewDiff, CoreError> {
        let (snapshot, head, previous, stream_id, environment_id) = {
            let conn = self.lock()?;
            let review = active(&conn, session_id)?;
            conn.query_row(
                "SELECT r.snapshot, r.head, p.snapshot, r.stream_id, s.environment_id
                 FROM code_reviews r JOIN sessions s ON s.id = r.session_id
                 LEFT JOIN code_reviews p ON p.id = r.previous_review_id AND p.stream_id = r.stream_id
                 WHERE r.id = ?1",
                [review],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?, row.get(3)?, row.get::<_, crate::ids::EnvironmentId>(4)?)),
            )?
        };
        let environment = self
            .code_checkout(stream_id)?
            .filter(|environment| environment.id == environment_id)
            .ok_or_else(|| CoreError::invalid("The review's checkout is unavailable."))?;
        let worktree = std::path::Path::new(&environment.path);
        let reader = crate::stream_code::Reader {
            git: self.git()?,
            worktree,
        };
        let base = match comparison {
            ReviewComparison::BranchBase => reader.base_commit(&environment, &head)?,
            ReviewComparison::PreviousReview => previous
                .ok_or_else(|| CoreError::invalid("This review has no earlier pinned snapshot."))?,
        };
        let base = crate::tools::git::check_ref_arg(&base, "revision")?;
        let snapshot = crate::tools::git::check_ref_arg(&snapshot, "snapshot")?;
        let command = reader.command(&[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
        ]);
        if let Some(path) = path {
            relative_path(path)?;
            let diff = command
                .args(["--patch", "--end-of-options", base, snapshot, "--", path])
                .run()?
                .stdout;
            Ok(ReviewDiff::Patch { patch: diff })
        } else {
            let paths = command
                .args([
                    "--name-only",
                    "-z",
                    "--end-of-options",
                    base,
                    snapshot,
                    "--",
                ])
                .run()?
                .stdout;
            let files = paths
                .split_terminator('\0')
                .map(ToOwned::to_owned)
                .collect();
            Ok(ReviewDiff::Files { files })
        }
    }

    pub(crate) fn check_review_finding(
        &self,
        session: SessionId,
        stream_id: StreamId,
        location: (&str, crate::review_comments::CommentSide, u32, &str),
        severity: crate::review_comments::CommentSeverity,
    ) -> Result<(), CoreError> {
        use crate::review_comments::{CommentSeverity, CommentSide};
        let (path, side, line, line_text) = location;
        relative_path(path)?;
        let comparison = {
            let conn = self.lock()?;
            let review = active(&conn, session)?;
            conn.query_row("SELECT previous.snapshot, current.snapshot, current.head FROM code_reviews current JOIN code_reviews previous ON previous.id = current.previous_review_id WHERE current.id = ?1", [review], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))).optional()?
        };
        if severity == CommentSeverity::Blocking {
            return Ok(());
        }
        let Some((before, after, head)) = comparison else {
            return Ok(());
        };
        let (Some(before), Some(after), Some(head)) = (before, after, head) else {
            return Err(CoreError::invalid(
                "The re-review comparison snapshot is unavailable.",
            ));
        };
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid("The review needs a worktree."))?;
        let command = self.git()?.command(std::path::Path::new(&environment.path));
        let changed = match side {
            CommentSide::New => {
                changed_line(&command, &before, &after, path, side, line, line_text)?
            }
            CommentSide::Old => {
                // Old-side Code tab coordinates belong to the branch base, not the previous review tree.
                let base = if environment.kind == crate::domain::EnvironmentKind::LocalCheckout {
                    environment.base_commit
                } else {
                    let git = self.git()?;
                    let worktree = std::path::Path::new(&environment.path);
                    let base = crate::stream_code::resolve_base_ref(
                        &git,
                        worktree,
                        &environment.base_ref,
                    )?;
                    git.merge_base(worktree, &base, &head)?
                };
                changed_line(&command, &base, &after, path, side, line, line_text)?
                    && !changed_line(&command, &base, &before, path, side, line, line_text)?
            }
        };
        if !changed {
            return Err(CoreError::invalid(
                "This line is unchanged since the earlier review. Only blocking findings are accepted on unchanged code.",
            ));
        }
        Ok(())
    }

    pub(crate) fn report_review_coverage(
        &self,
        id: ActionId,
        session_id: SessionId,
        paths: &[String],
        complete: bool,
    ) -> Result<ActionOutcome, CoreError> {
        for path in paths {
            relative_path(path)?;
        }
        self.commit(id, |tx| {
            let review_id = active(tx, session_id)?;
            let session = store::require_session(tx, session_id)?;
            if complete && tx.query_row("SELECT EXISTS(SELECT 1 FROM code_reviews r, json_each(r.comment_ids) c WHERE r.id = ?1 AND r.previous_review_id IS NOT NULL AND c.value NOT IN (SELECT value FROM json_each(r.verified_comment_ids)) AND EXISTS (SELECT 1 FROM review_comments WHERE id = c.value))", [review_id], |r| r.get::<_, bool>(0))? {
                return Err(CoreError::invalid("Verify every earlier comment with update_review_comment and an explanatory reply before completing the re-review."));
            }
            let mut reviewed: Vec<String> = tx.query_row("SELECT reviewed_files FROM code_reviews WHERE id = ?1", [review_id], |row| db::json_column(row, 0))?;
            reviewed.extend_from_slice(paths);
            reviewed.sort();
            reviewed.dedup();
            let _updated = tx.execute("UPDATE code_reviews SET reviewed_files = ?2, completion_reported = MAX(completion_reported, ?3) WHERE id = ?1", params![review_id, serde_json::to_string(&reviewed)?, complete])?;
            record(tx, &session, review_id, ReviewStatus::Running, Some(id), self.now())?;
            Ok(ActionOutcome::ReviewHistoryChanged { stream: db::require_stream(tx, session.stream_id)? })
        })
    }
}

#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewComparison {
    #[default]
    BranchBase,
    PreviousReview,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ReviewDiff {
    Files { files: Vec<String> },
    Patch { patch: String },
}

pub(crate) fn relative_path(path: &str) -> Result<(), CoreError> {
    if path.is_empty()
        || std::path::Path::new(path)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(CoreError::invalid(
            "Use a file path relative to the repository root.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_context_warns_when_earlier_review_was_incomplete_or_failed() {
        let conn = db::open(None).unwrap();
        let stream_id = StreamId::generate();
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES (?1, 'Test', '', 'user', 'active', 1, 1)",
                [stream_id],
            )
            .unwrap();

        // First review gets the base review tool contract.
        let mut first = "Check for bugs.".to_owned();
        assert_eq!(review_context(&conn, stream_id, &mut first).unwrap(), None);
        assert!(first.contains("read_review_diff (branch_base)"), "{first}");
        assert!(first.contains("report_review_coverage"), "{first}");

        // After an incomplete review, re-review warns that coverage is incomplete.
        let env_id = crate::ids::EnvironmentId::generate();
        let session_id = SessionId::generate();
        let review_id = CodeReviewId::generate();
        let _rows = conn
            .execute(
                "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                 VALUES (?1, ?2, 'standalone', '/tmp/t', '', '', '', 'active', 1)",
                params![env_id, stream_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'codex', 'thr-1', 'Review', '', 'idle', 1, 1)",
                params![session_id, stream_id, env_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO code_reviews (id, stream_id, session_id, snapshot, head, status, created_at, kind)
                 VALUES (?1, ?2, ?3, 'abc1234', 'head123', 'incomplete', 1, 'review')",
                params![review_id, stream_id, session_id],
            )
            .unwrap();

        let mut after_incomplete = "Check for bugs.".to_owned();
        assert_eq!(
            review_context(&conn, stream_id, &mut after_incomplete).unwrap(),
            Some(review_id)
        );
        assert!(
            after_incomplete.contains("does not establish full coverage"),
            "{after_incomplete}"
        );
        assert!(
            after_incomplete.contains("branch_base"),
            "{after_incomplete}"
        );

        // After a completed review, re-review compares against previous_review without the warning.
        let _rows = conn
            .execute(
                "UPDATE code_reviews SET status = 'completed' WHERE id = ?1",
                [review_id],
            )
            .unwrap();
        let mut after_completed = "Check for bugs.".to_owned();
        assert_eq!(
            review_context(&conn, stream_id, &mut after_completed).unwrap(),
            Some(review_id)
        );
        assert!(
            !after_completed.contains("does not establish full coverage"),
            "{after_completed}"
        );
        assert!(
            after_completed.contains("previous_review"),
            "{after_completed}"
        );
    }
}
