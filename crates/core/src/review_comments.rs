//! Comments on lines of a stream's diff, before any pull request: a person's
//! own now, an agent review's later. A comment anchors by its line's text, so
//! it follows the code as it moves; when the line is gone it's outdated.
use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{ActionOutcome, Actor};
use crate::db;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, ReviewCommentId, ReviewReplyId, SessionId, StreamId};
use crate::pulls::{PullRequestSnapshot, ReviewThread, ReviewThreadComment};
use crate::stream_code::CodeFile;
use crate::time::Timestamp;

/// Open comments that only this stream's readiness can report: local ones, and
/// GitHub threads reopened here while GitHub still shows them resolved (GitHub
/// counts open threads itself).
pub(crate) const OPEN_HERE: &str =
    "status = 'open' AND (author_github_login IS NULL OR github_resolved)";

/// A won't-fix resolution needs a posted or pending explanation on this thread.
pub(crate) const HAS_REQUIRED_EXPLANATION: &str =
    "c.status != 'wont_fix' OR c.github_wont_fix_replied OR EXISTS (
        SELECT 1 FROM review_comment_replies r
        WHERE r.comment_id = c.id AND r.github_comment_id IS NULL AND NOT r.local_only
    )";

struct SyncingReplies<'a>(&'a Core);

impl Drop for SyncingReplies<'_> {
    fn drop(&mut self) {
        if let Ok(mut replies) = self.0.syncing_replies.lock() {
            replies.clear();
        }
    }
}

pub use mergetray_types::domain::CommentSide;

text_enum!(
    /// How much an agent review's finding matters. A person's comments have none.
    CommentSeverity {
        Blocking => "blocking",
        Suggestion => "suggestion",
        Nit => "nit",
    }
);

text_enum!(
    /// Where a comment's thread stands.
    CommentStatus {
        Open => "open",
        Resolved => "resolved",
        WontFix => "wont_fix",
    }
);

text_enum!(
    /// Progress reported by an agent addressing a finding.
    CommentProgress {
        Open => "open",
        Fixing => "fixing",
        Resolved => "resolved",
        WontFix => "wont_fix",
    }
);

/// Who wrote a comment or reply, or resolved a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum CommentAuthor {
    Person,
    Agent { session_id: SessionId },
    Github { login: String, is_bot: bool },
}

impl CommentAuthor {
    const fn session(&self) -> Option<SessionId> {
        match self {
            Self::Person | Self::Github { .. } => None,
            Self::Agent { session_id } => Some(*session_id),
        }
    }

    const fn from_session(session: Option<SessionId>) -> Self {
        match session {
            None => Self::Person,
            Some(session_id) => Self::Agent { session_id },
        }
    }

    fn from_row(
        session: Option<SessionId>,
        github_login: Option<String>,
        github_bot: bool,
    ) -> Self {
        if let Some(login) = github_login {
            return Self::Github {
                login,
                is_bot: github_bot,
            };
        }
        Self::from_session(session)
    }

    /// How `resolved_by` stores it.
    fn stored(&self) -> String {
        match self {
            Self::Person => "person".to_owned(),
            Self::Agent { session_id } => session_id.to_string(),
            Self::Github { login, .. } => format!("github:{login}"),
        }
    }

    fn from_stored(value: &str) -> Option<Self> {
        if value == "person" {
            return Some(Self::Person);
        }
        if let Some(login) = value.strip_prefix("github:") {
            return Some(Self::Github {
                login: login.to_owned(),
                is_bot: false,
            });
        }
        SessionId::parse(value)
            .ok()
            .map(|session_id| Self::Agent { session_id })
    }
}

/// Link between a unified review comment and a GitHub PR review thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GithubCommentLink {
    pub thread_id: String,
    pub url: Option<String>,
    /// Last observed `isResolved` state on GitHub.
    pub resolved: bool,
    /// Last observed `isOutdated` state on GitHub.
    pub outdated: bool,
    /// True when local replies or resolve/reopen status have not yet been synced to GitHub.
    pub pending_sync: bool,
    pub pending_status: Option<GithubReviewStatusChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GithubReviewStatusChange {
    Resolve,
    Reopen,
    NeedsWontFixNote,
}

/// A thread on a line: the comment, where its line is now, and its replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeComment {
    pub id: ReviewCommentId,
    pub path: String,
    pub side: CommentSide,
    /// The line it was written on.
    pub line: u32,
    pub line_text: String,
    /// Where that line is in the diff shown; `None` when it's gone (outdated).
    pub anchor: Option<u32>,
    pub author: CommentAuthor,
    pub severity: Option<CommentSeverity>,
    pub review_id: Option<crate::ids::CodeReviewId>,
    pub body: String,
    pub edited: bool,
    pub status: CommentStatus,
    pub resolved_by: Option<CommentAuthor>,
    pub fixing_by: Option<SessionId>,
    pub created_at: Timestamp,
    pub replies: Vec<CodeReply>,
    pub github: Option<GithubCommentLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeReply {
    pub id: ReviewReplyId,
    pub author: CommentAuthor,
    pub body: String,
    pub edited: bool,
    pub created_at: Timestamp,
    pub github_comment_id: Option<String>,
    pub github_url: Option<String>,
    pub pending_sync: bool,
}

/// Every comment on the stream, oldest first, with its replies. Not anchored yet.
pub(crate) fn stream_comments(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<CodeComment>, CoreError> {
    let mut replies: HashMap<ReviewCommentId, Vec<CodeReply>> = HashMap::new();
    let mut statement = conn.prepare(
        "SELECT r.comment_id, r.id, r.author_session_id, r.author_github_login,
                r.author_github_bot, r.body, r.edited, r.created_at,
                r.github_comment_id, r.github_url,
                c.github_thread_id IS NOT NULL AND r.github_comment_id IS NULL AND NOT r.local_only
         FROM review_comment_replies r JOIN review_comments c ON c.id = r.comment_id
         WHERE c.stream_id = ?1 ORDER BY r.created_at, r.rowid",
    )?;
    for row in statement.query_map([stream_id], |row| {
        Ok((
            row.get::<_, ReviewCommentId>(0)?,
            CodeReply {
                id: row.get(1)?,
                author: CommentAuthor::from_row(row.get(2)?, row.get(3)?, row.get(4)?),
                body: row.get(5)?,
                edited: row.get(6)?,
                created_at: row.get(7)?,
                github_comment_id: row.get(8)?,
                github_url: row.get(9)?,
                pending_sync: row.get(10)?,
            },
        ))
    })? {
        let (comment_id, reply) = row?;
        replies.entry(comment_id).or_default().push(reply);
    }
    let mut statement = conn.prepare(
        "SELECT id, path, side, line, line_text, author_session_id, author_github_login,
                author_github_bot, body, edited, status, resolved_by, created_at, severity,
                review_id, fixing_session_id, github_thread_id, github_url,
                github_resolved, github_outdated, github_defer_resolution, github_wont_fix_replied
         FROM review_comments WHERE stream_id = ?1 ORDER BY created_at, rowid",
    )?;
    let comments = statement
        .query_map([stream_id], |row| {
            let status: CommentStatus = row.get(10)?;
            let github_thread_id: Option<String> = row.get(16)?;
            let github = if let Some(thread_id) = github_thread_id {
                let resolved = row.get::<_, Option<bool>>(18)?.unwrap_or(false);
                let deferred: bool = row.get(20)?;
                let wont_fix_replied: bool = row.get(21)?;
                Some(GithubCommentLink {
                    thread_id,
                    url: row.get(17)?,
                    resolved,
                    outdated: row.get(19)?,
                    pending_sync: false,
                    pending_status: match (status, resolved) {
                        (CommentStatus::Open, true) => Some(GithubReviewStatusChange::Reopen),
                        (_, true) | (CommentStatus::Open, false) => None,
                        (_, false) if deferred => None,
                        (CommentStatus::WontFix, false) if !wont_fix_replied => {
                            Some(GithubReviewStatusChange::NeedsWontFixNote)
                        }
                        (_, false) => Some(GithubReviewStatusChange::Resolve),
                    },
                })
            } else {
                None
            };
            Ok(CodeComment {
                id: row.get(0)?,
                path: row.get(1)?,
                side: row.get(2)?,
                line: row.get(3)?,
                line_text: row.get(4)?,
                anchor: None,
                author: CommentAuthor::from_row(row.get(5)?, row.get(6)?, row.get(7)?),
                body: row.get(8)?,
                edited: row.get(9)?,
                status,
                resolved_by: row
                    .get::<_, Option<String>>(11)?
                    .and_then(|value| CommentAuthor::from_stored(&value)),
                created_at: row.get(12)?,
                severity: row.get(13)?,
                review_id: row.get(14)?,
                fixing_by: row.get(15)?,
                replies: Vec::new(),
                github,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(comments
        .into_iter()
        .map(|mut comment| {
            comment.replies = replies.remove(&comment.id).unwrap_or_default();
            if let Some(github) = comment.github.as_mut() {
                let has_pending_reply = comment.replies.iter().any(|reply| reply.pending_sync);
                if has_pending_reply
                    && github.pending_status == Some(GithubReviewStatusChange::NeedsWontFixNote)
                {
                    github.pending_status = Some(GithubReviewStatusChange::Resolve);
                }
                github.pending_sync = github.pending_status.is_some() || has_pending_reply;
            }
            comment
        })
        .collect())
}

/// Freeze and validate an exact open selection at admission and before launch.
pub(crate) fn selected(
    conn: &Connection,
    stream: StreamId,
    ids: &[ReviewCommentId],
) -> Result<Vec<CodeComment>, CoreError> {
    let comments: Vec<_> = stream_comments(conn, stream)?
        .into_iter()
        .filter(|comment| {
            comment.status == CommentStatus::Open && (ids.is_empty() || ids.contains(&comment.id))
        })
        .collect();
    if comments.is_empty()
        || ids
            .iter()
            .any(|id| !comments.iter().any(|comment| comment.id == *id))
    {
        return Err(CoreError::invalid(
            "The selected comments are no longer open in this stream.",
        ));
    }
    Ok(comments)
}

pub(crate) fn append_address_instructions(
    comments: &[CodeComment],
    prompt: &mut String,
) -> Result<Vec<ReviewCommentId>, CoreError> {
    if comments.is_empty() {
        return Ok(Vec::new());
    }
    prompt.push_str(
        "\n\nMergeTray comment tools: call update_review_comment with status fixing when starting a comment, then resolved or wont_fix with a brief reply (reply without changing status to answer questions).\n\nSelected review comments (address only these IDs):\n",
    );
    prompt.push_str(&serde_json::to_string_pretty(comments)?);
    Ok(comments.iter().map(|comment| comment.id).collect())
}

pub(crate) fn address_context(
    conn: &Connection,
    stream: StreamId,
    selection: Option<&serde_json::Value>,
    prompt: &mut String,
) -> Result<Vec<ReviewCommentId>, CoreError> {
    let ids: Vec<ReviewCommentId> = serde_json::from_value(
        selection
            .cloned()
            .ok_or_else(|| CoreError::invalid("This addressing run has no selected comments."))?,
    )?;
    let comments = selected(conn, stream, &ids)?;
    append_address_instructions(&comments, prompt)
}

/// Open unified comments matching the given GitHub thread IDs, or all open
/// GitHub-linked comments on `stream` when `thread_ids` is empty.
pub(crate) fn open_by_github_threads(
    conn: &Connection,
    stream: StreamId,
    thread_ids: &[String],
) -> Result<Vec<CodeComment>, CoreError> {
    Ok(stream_comments(conn, stream)?
        .into_iter()
        .filter(|comment| {
            comment.status == CommentStatus::Open
                && comment.github.as_ref().is_some_and(|gh| {
                    thread_ids.is_empty() || thread_ids.iter().any(|id| id == &gh.thread_id)
                })
        })
        .collect())
}

/// Where a comment's line is in this file's diff: a line on its side with the
/// same text, the nearest to where it was written. `None` when there's none,
/// or when GitHub marked its thread outdated. GitHub threads imported without
/// a diff hunk fall back to matching their line number directly.
pub(crate) fn anchor(file: &CodeFile, comment: &CodeComment) -> Option<u32> {
    if comment
        .github
        .as_ref()
        .is_some_and(|github| github.outdated)
    {
        return None;
    }
    if comment.line_text.is_empty() && comment.github.is_some() {
        return file
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .filter_map(|line| match comment.side {
                CommentSide::Old => line.old_line,
                CommentSide::New => line.new_line,
            })
            .find(|&number| number == comment.line);
    }
    file.hunks
        .iter()
        .flat_map(|hunk| &hunk.lines)
        .filter(|line| line.text == comment.line_text)
        .filter_map(|line| match comment.side {
            CommentSide::Old => line.old_line,
            CommentSide::New => line.new_line,
        })
        // Code mostly moves down as lines are added above, so a tie goes down.
        .min_by_key(|number| (number.abs_diff(comment.line), *number < comment.line))
}

fn parse_iso_timestamp(iso: &str, fallback: Timestamp) -> Timestamp {
    iso.parse::<jiff::Timestamp>()
        .ok()
        .map_or(fallback, |ts| Timestamp::from_millis(ts.as_millisecond()))
}

fn last_hunk_line(diff_hunk: &str) -> Option<&str> {
    diff_hunk
        .lines()
        .rev()
        .find(|line| !line.starts_with("@@") && !line.is_empty())
}

fn extract_line_text(diff_hunk: &str) -> String {
    let Some(last) = last_hunk_line(diff_hunk) else {
        return String::new();
    };
    last.strip_prefix('+')
        .or_else(|| last.strip_prefix('-'))
        .or_else(|| last.strip_prefix(' '))
        .unwrap_or(last)
        .to_owned()
}

fn infer_side(thread: &ReviewThread) -> CommentSide {
    if let Some(side) = thread.side {
        return side;
    }
    if last_hunk_line(&thread.diff_hunk).is_some_and(|line| line.starts_with('-')) {
        CommentSide::Old
    } else {
        CommentSide::New
    }
}

/// Whether an unfinished review or addressing run in `stream_id` selected a
/// comment linked to a GitHub thread, which moving the pull request would take
/// out of its reach.
pub(crate) fn github_threads_selected(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM code_reviews r, json_each(r.comment_ids) selected
             JOIN review_comments c ON c.id = selected.value
             WHERE r.stream_id = ?1 AND r.finished_at IS NULL
               AND c.stream_id = ?1 AND c.github_thread_id IS NOT NULL)",
        [stream_id],
        |row| row.get(0),
    )?)
}

/// Moves GitHub-linked review comments when a pull request moves between streams.
pub(crate) fn move_github_threads(
    conn: &Connection,
    from_stream: StreamId,
    to_stream: StreamId,
) -> Result<(), CoreError> {
    if from_stream == to_stream {
        return Ok(());
    }
    let _removed = conn.execute(
        "DELETE FROM review_comments
         WHERE stream_id = ?1 AND github_thread_id IS NOT NULL
           AND github_thread_id IN (
               SELECT github_thread_id FROM review_comments
               WHERE stream_id = ?2 AND github_thread_id IS NOT NULL
           )",
        params![to_stream, from_stream],
    )?;
    let _moved = conn.execute(
        "UPDATE review_comments SET stream_id = ?2
         WHERE stream_id = ?1 AND github_thread_id IS NOT NULL",
        params![from_stream, to_stream],
    )?;
    Ok(())
}

/// Projects GitHub PR review threads into the stream's unified `review_comments`
/// table inside the same transaction as the pull request snapshot write.
pub(crate) fn sync_github_threads(
    conn: &Connection,
    stream_id: StreamId,
    snapshot: &PullRequestSnapshot,
    now: Timestamp,
) -> Result<(), CoreError> {
    if snapshot.review_threads_complete {
        let kept = snapshot
            .review_threads
            .iter()
            .filter_map(|thread| thread.id.as_deref())
            .collect::<Vec<_>>();
        prune_github_threads(conn, stream_id, &kept)?;
    }
    for thread in &snapshot.review_threads {
        sync_one_github_thread(conn, stream_id, thread, now)?;
    }
    Ok(())
}

/// Discards removed GitHub discussions and detaches local findings from them.
pub(crate) fn prune_github_threads(
    conn: &Connection,
    stream_id: StreamId,
    kept: &[&str],
) -> Result<(), CoreError> {
    let mut query = conn.prepare_cached(
        "SELECT id, author_github_login IS NOT NULL FROM review_comments
         WHERE stream_id = ?1 AND github_thread_id IS NOT NULL
           AND github_thread_id NOT IN (SELECT value FROM json_each(?2))",
    )?;
    let removed = query
        .query_map(params![stream_id, serde_json::to_string(kept)?], |row| {
            Ok((row.get::<_, ReviewCommentId>(0)?, row.get::<_, bool>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, imported) in removed {
        if imported {
            let _deleted = conn.execute("DELETE FROM review_comments WHERE id = ?1", [id])?;
        } else {
            let _deleted = conn.execute(
                "DELETE FROM review_comment_replies WHERE comment_id = ?1 AND author_github_login IS NOT NULL",
                [id],
            )?;
            let _replies = conn.execute(
                "UPDATE review_comment_replies SET github_comment_id = NULL, github_url = NULL
                 WHERE comment_id = ?1",
                [id],
            )?;
            let _detached = conn.execute(
                "UPDATE review_comments
                 SET github_thread_id = NULL, github_comment_id = NULL, github_url = NULL,
                     github_resolved = NULL, github_outdated = 0, github_defer_resolution = 0,
                     github_wont_fix_replied = 0 WHERE id = ?1",
                [id],
            )?;
        }
    }
    Ok(())
}

struct ExistingGithubRow {
    id: ReviewCommentId,
    github_login: Option<String>,
    body: String,
    status: CommentStatus,
    remote_resolved: Option<bool>,
}

struct RootThreadData<'a> {
    thread_id: &'a str,
    path: &'a str,
    author: &'a str,
    is_bot: bool,
    body: &'a str,
    url: Option<&'a str>,
    comment_id: Option<&'a str>,
    created_at: Timestamp,
    replies: &'a [ReviewThreadComment],
}

fn sync_one_github_thread(
    conn: &Connection,
    stream_id: StreamId,
    thread: &ReviewThread,
    now: Timestamp,
) -> Result<(), CoreError> {
    let (Some(thread_id), Some(path)) = (thread.id.as_deref(), thread.path.as_deref()) else {
        return Ok(());
    };
    if path.trim().is_empty() || crate::code_reviews::relative_path(path).is_err() {
        return Ok(());
    }
    let root = thread.thread_comments.first();
    let data = RootThreadData {
        thread_id,
        path,
        author: root
            .and_then(|c| c.author.as_deref())
            .or(thread.author.as_deref())
            .unwrap_or("github"),
        is_bot: root.is_some_and(|c| c.author_is_bot),
        body: root.map_or(thread.body.as_str(), |c| c.body.as_str()),
        url: root
            .and_then(|c| c.url.as_deref())
            .or(thread.url.as_deref()),
        comment_id: root.map(|c| c.id.as_str()),
        created_at: parse_iso_timestamp(
            root.map_or(thread.created_at.as_str(), |c| c.created_at.as_str()),
            now,
        ),
        replies: if thread.thread_comments.len() > 1 {
            thread.thread_comments.get(1..).unwrap_or_default()
        } else {
            &[]
        },
    };

    let existing: Option<ExistingGithubRow> = conn
        .query_row(
            "SELECT id, author_github_login, body, status, github_resolved
             FROM review_comments WHERE stream_id = ?1 AND github_thread_id = ?2",
            params![stream_id, thread_id],
            |row| {
                Ok(ExistingGithubRow {
                    id: row.get(0)?,
                    github_login: row.get(1)?,
                    body: row.get(2)?,
                    status: row.get(3)?,
                    remote_resolved: row.get(4)?,
                })
            },
        )
        .optional()?;

    if let Some(existing) = existing {
        return update_existing_github_thread(conn, &existing, thread, &data, now);
    }
    if link_marked_local_comment(conn, stream_id, thread, &data, now)? {
        return Ok(());
    }
    insert_github_thread(conn, stream_id, thread, &data, now)
}

fn update_existing_github_thread(
    conn: &Connection,
    existing: &ExistingGithubRow,
    thread: &ReviewThread,
    data: &RootThreadData<'_>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let new_replies = upsert_github_replies(conn, existing.id, data.replies, now)?;
    if thread.comments_complete {
        prune_github_replies(conn, existing.id, data.replies)?;
    }
    let remote_changed = existing.remote_resolved != Some(thread.resolved);
    let next_status = if remote_changed {
        if thread.resolved {
            if existing.status == CommentStatus::WontFix {
                CommentStatus::WontFix
            } else {
                CommentStatus::Resolved
            }
        } else {
            CommentStatus::Open
        }
    } else if !thread.resolved && new_replies > 0 && existing.status != CommentStatus::Open {
        CommentStatus::Open
    } else {
        existing.status
    };
    let body_changed = existing.github_login.is_some() && existing.body != data.body;
    let next_body = if body_changed {
        data.body
    } else {
        existing.body.as_str()
    };
    let line = thread.line.filter(|&line| line > 0);
    let _updated = conn.execute(
        "UPDATE review_comments
         SET github_comment_id = COALESCE(?2, github_comment_id),
             github_url = COALESCE(?3, github_url),
             github_resolved = ?4,
             github_outdated = ?5,
             line = COALESCE(?6, line),
             side = COALESCE(?7, side),
             body = ?8,
             edited = CASE WHEN ?9 THEN 1 ELSE edited END,
             status = ?10,
             github_defer_resolution = CASE WHEN ?10 != ?11 OR ?4 THEN 0 ELSE github_defer_resolution END,
             github_wont_fix_replied = CASE WHEN ?10 != ?11 THEN 0 ELSE github_wont_fix_replied END,
             resolved_by = CASE WHEN ?10 = 'open' THEN NULL ELSE resolved_by END,
             fixing_session_id = CASE WHEN ?10 != 'open' THEN NULL ELSE fixing_session_id END,
             updated_at = CASE WHEN ?9 OR ?10 != ?11 THEN ?12 ELSE updated_at END
         WHERE id = ?1",
        params![
            existing.id,
            data.comment_id,
            data.url,
            thread.resolved,
            thread.outdated,
            line,
            thread.side,
            next_body,
            body_changed,
            next_status,
            existing.status,
            now,
        ],
    )?;
    Ok(())
}

fn link_marked_local_comment(
    conn: &Connection,
    stream_id: StreamId,
    thread: &ReviewThread,
    data: &RootThreadData<'_>,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let Some(marked_id) = crate::pulls::agent_review::marked_comment(data.body) else {
        return Ok(false);
    };
    let Ok(comment_id) = ReviewCommentId::parse(marked_id) else {
        return Ok(false);
    };
    let existing_local: Option<CommentStatus> = conn
        .query_row(
            "SELECT status FROM review_comments
             WHERE id = ?1 AND stream_id = ?2 AND github_thread_id IS NULL",
            params![comment_id, stream_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(local_status) = existing_local else {
        return Ok(false);
    };
    let next_status = if thread.resolved && local_status == CommentStatus::Open {
        CommentStatus::Resolved
    } else {
        local_status
    };
    // The re-review owns resolutions made before this finding was posted.
    let _linked = conn.execute(
        "UPDATE review_comments
         SET github_thread_id = ?2,
             github_comment_id = ?3,
             github_url = ?4,
             github_resolved = ?5,
             github_outdated = ?6,
             status = ?7,
             github_defer_resolution = NOT ?5 AND ?7 != 'open'
         WHERE id = ?1",
        params![
            comment_id,
            data.thread_id,
            data.comment_id,
            data.url,
            thread.resolved,
            thread.outdated,
            next_status,
        ],
    )?;
    let _historical = conn.execute(
        "UPDATE review_comment_replies SET local_only = 1 WHERE comment_id = ?1",
        [comment_id],
    )?;
    let _new_replies = upsert_github_replies(conn, comment_id, data.replies, now)?;
    Ok(true)
}

fn insert_github_thread(
    conn: &Connection,
    stream_id: StreamId,
    thread: &ReviewThread,
    data: &RootThreadData<'_>,
    now: Timestamp,
) -> Result<(), CoreError> {
    let comment_id = ReviewCommentId::generate();
    let line = thread.line.filter(|&line| line > 0).unwrap_or(1);
    let side = infer_side(thread);
    let line_text = extract_line_text(&thread.diff_hunk);
    let status = if thread.resolved {
        CommentStatus::Resolved
    } else {
        CommentStatus::Open
    };
    let _inserted = conn.execute(
        "INSERT INTO review_comments (
             id, stream_id, path, side, line, line_text,
             author_session_id, author_github_login, author_github_bot,
             body, edited, status, resolved_by, created_at, updated_at,
             severity, review_id, fixing_session_id,
             github_thread_id, github_comment_id, github_url,
             github_resolved, github_outdated
         ) VALUES (
             ?1, ?2, ?3, ?4, ?5, ?6,
             NULL, ?7, ?8,
             ?9, 0, ?10, NULL, ?11, ?11,
             NULL, NULL, NULL,
             ?12, ?13, ?14,
             ?15, ?16
         )",
        params![
            comment_id,
            stream_id,
            data.path,
            side,
            line,
            line_text,
            data.author,
            data.is_bot,
            data.body,
            status,
            data.created_at,
            data.thread_id,
            data.comment_id,
            data.url,
            thread.resolved,
            thread.outdated,
        ],
    )?;
    let _new_replies = upsert_github_replies(conn, comment_id, data.replies, now)?;
    Ok(())
}

const REPLY_MARKER: &str = "\n\n<!-- mergetray-review-reply:";

fn marked_reply(body: &str) -> Option<(&str, ReviewReplyId)> {
    let (body, marker) = body.rsplit_once(REPLY_MARKER)?;
    let id = ReviewReplyId::parse(marker.strip_suffix(" -->")?).ok()?;
    Some((body, id))
}

fn record_github_reply(
    conn: &Connection,
    comment_id: ReviewCommentId,
    reply_id: ReviewReplyId,
    github_id: &str,
    url: Option<&str>,
) -> Result<bool, CoreError> {
    let updated = conn.execute(
        "UPDATE review_comment_replies SET github_comment_id = ?3, github_url = ?4
         WHERE id = ?1 AND comment_id = ?2 AND github_comment_id IS NULL AND NOT local_only",
        params![reply_id, comment_id, github_id, url],
    )?;
    if updated != 0 {
        let _noted = conn.execute(
            "UPDATE review_comments SET github_wont_fix_replied = 1
             WHERE id = ?1 AND status = 'wont_fix'",
            [comment_id],
        )?;
    }
    Ok(updated != 0)
}

fn upsert_github_replies(
    conn: &Connection,
    comment_id: ReviewCommentId,
    replies: &[ReviewThreadComment],
    now: Timestamp,
) -> Result<usize, CoreError> {
    let mut added = 0;
    for reply in replies {
        let marker = marked_reply(&reply.body);
        let body = marker.map_or(reply.body.as_str(), |(body, _)| body);
        let existing: Option<(ReviewReplyId, Option<String>, String)> = conn
            .query_row(
                "SELECT id, author_github_login, body FROM review_comment_replies
                 WHERE comment_id = ?1 AND github_comment_id = ?2",
                params![comment_id, reply.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((reply_id, github_login, existing_body)) = existing {
            let body_changed = github_login.is_some() && existing_body != body;
            let _updated = conn.execute(
                "UPDATE review_comment_replies
                 SET body = CASE WHEN ?2 THEN ?3 ELSE body END,
                     edited = CASE WHEN ?2 THEN 1 ELSE edited END,
                     github_url = COALESCE(?4, github_url),
                     updated_at = CASE WHEN ?2 THEN ?5 ELSE updated_at END
                 WHERE id = ?1",
                params![reply_id, body_changed, body, reply.url, now],
            )?;
            continue;
        }
        if let Some((_, local_id)) = marker
            && record_github_reply(conn, comment_id, local_id, &reply.id, reply.url.as_deref())?
        {
            continue;
        }
        let author_login = reply.author.as_deref().unwrap_or("github");
        let created_at = parse_iso_timestamp(&reply.created_at, now);
        let _inserted = conn.execute(
            "INSERT INTO review_comment_replies (
                 id, comment_id, author_session_id, author_github_login, author_github_bot,
                 body, edited, created_at, updated_at, github_comment_id, github_url
             ) VALUES (?1, ?2, NULL, ?3, ?4, ?5, 0, ?6, ?6, ?7, ?8)",
            params![
                ReviewReplyId::generate(),
                comment_id,
                author_login,
                reply.author_is_bot,
                body,
                created_at,
                reply.id,
                reply.url,
            ],
        )?;
        added += 1;
    }
    Ok(added)
}

/// Drops replies GitHub authored that its complete comment list no longer has.
/// Local replies, sent or not, stay.
fn prune_github_replies(
    conn: &Connection,
    comment_id: ReviewCommentId,
    replies: &[ReviewThreadComment],
) -> Result<(), CoreError> {
    let kept: Vec<&str> = replies.iter().map(|reply| reply.id.as_str()).collect();
    let _deleted = conn.execute(
        "DELETE FROM review_comment_replies
         WHERE comment_id = ?1 AND author_github_login IS NOT NULL
           AND github_comment_id IS NOT NULL
           AND github_comment_id NOT IN (SELECT value FROM json_each(?2))",
        params![comment_id, serde_json::to_string(&kept)?],
    )?;
    Ok(())
}

fn written(body: &str) -> Result<&str, CoreError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(CoreError::invalid("Write a comment first."));
    }
    Ok(body)
}

impl Core {
    pub(crate) fn clear_review_comments(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM code_reviews WHERE stream_id = ?1 AND finished_at IS NULL)",
                [stream_id], |row| row.get::<_, bool>(0),
            )? {
                return Err(CoreError::invalid("Wait for the review or addressing run to finish before clearing comments."));
            }
            let count = tx.execute(
                "DELETE FROM review_comments WHERE stream_id = ?1 AND github_thread_id IS NULL",
                [stream_id],
            )?;
            let _marked = tx.execute(
                "UPDATE code_reviews SET comments_cleared_at = ?2 WHERE stream_id = ?1 AND comments_cleared_at IS NULL",
                params![stream_id, self.now()],
            )?;
            db::insert_event(tx, &self.event(id, Some(stream_id), stream.repository_id,
                EventPayload::ReviewCommentsCleared { count: u32::try_from(count).unwrap_or(u32::MAX) }))?;
            Ok(ActionOutcome::ReviewHistoryChanged { stream })
        })
    }

    /// The comments among `comment_ids` with something GitHub can take now.
    pub(crate) fn pending_github_comments(
        &self,
        stream_id: StreamId,
        comment_ids: &[ReviewCommentId],
    ) -> Result<Vec<ReviewCommentId>, CoreError> {
        let comments = stream_comments(&*self.lock()?, stream_id)?;
        Ok(still_pending(comments, comment_ids)
            .into_iter()
            .map(|comment| comment.id)
            .collect())
    }

    pub(crate) fn sync_review_comments_to_github(
        &self,
        id: ActionId,
        stream_id: StreamId,
        comment_ids: &[ReviewCommentId],
    ) -> Result<ActionOutcome, CoreError> {
        let _sync = self
            .review_comment_sync
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let pull = self.open_pull_request(stream_id)?;
        // Refuse a selection with nothing to send before asking GitHub.
        let selected = select_pending_github_targets(
            stream_comments(&*self.lock()?, stream_id)?,
            comment_ids,
        )?;
        self.refuse_fixed_replies_before_push(stream_id, &selected)?;
        // A previous attempt may have reached GitHub without recording the reply ID.
        let ticket = self.pull_observations.begin();
        let remote = self.fetch_snapshot(&pull.repo, pull.snapshot.number)?;
        if remote.state != crate::pulls::PullRequestState::Open {
            return Err(CoreError::invalid(format!(
                "#{} isn't open.",
                remote.number
            )));
        }
        // Take in what GitHub has now before deciding what to publish: a reply
        // left since the last refresh reopens a thread resolved here.
        let claims = SyncingReplies(self);
        let targets = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            if crate::pulls::store::load(&tx, pull.id)?
                .is_none_or(|current| current.stream_id != stream_id)
            {
                return Err(CoreError::invalid(format!(
                    "#{} moved to another stream while syncing. Sync its comments there.",
                    remote.number
                )));
            }
            // A newer refresh saved meanwhile: this answer is older than what
            // the comments now show, so it can't decide what to publish.
            if !self.pull_observations.accept(pull.id, ticket)? {
                return Err(CoreError::invalid(format!(
                    "#{} changed on GitHub while syncing. Sync again.",
                    remote.number
                )));
            }
            sync_github_threads(&tx, stream_id, &remote, self.now())?;
            let targets = still_pending(stream_comments(&tx, stream_id)?, comment_ids);
            // Claim the selected replies before releasing the database lock.
            self.syncing_replies
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?
                .extend(targets.iter().flat_map(|comment| {
                    comment
                        .replies
                        .iter()
                        .filter(|reply| reply.pending_sync)
                        .map(|reply| (reply.id, comment.id))
                }));
            tx.commit()?;
            targets
        };
        let thread_of = |github: &GithubCommentLink| {
            remote
                .review_threads
                .iter()
                .find(|thread| thread.id.as_deref() == Some(github.thread_id.as_str()))
        };
        let missing = targets
            .iter()
            .filter_map(|comment| comment.github.as_ref())
            .filter(|github| thread_of(github).is_none())
            .count();
        if missing > 0 {
            return Err(CoreError::invalid(format!(
                "GitHub didn't return {missing} review {} with changes to sync. Refresh the pull request and try again.",
                if missing == 1 { "thread" } else { "threads" }
            )));
        }
        let mut count = 0_u32;
        for comment in &targets {
            let Some((github, thread)) = comment
                .github
                .as_ref()
                .and_then(|github| thread_of(github).map(|thread| (github, thread)))
            else {
                continue;
            };
            self.push_comment_changes_to_github(&pull.repo, comment, github, thread)?;
            count = count.saturating_add(1);
        }
        drop(claims);
        self.refresh_pull_request_then(id, pull.id, |tx| {
            if count == 0 {
                return Ok(());
            }
            let stream = db::require_stream(tx, stream_id)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream_id),
                    stream.repository_id,
                    EventPayload::ReviewCommentsSyncedToGithub { count },
                ),
            )?;
            Ok(())
        })
    }

    /// GitHub shouldn't hear a comment is fixed before it has the fix.
    /// Won't-fix notes and plain replies don't depend on it.
    fn refuse_fixed_replies_before_push(
        &self,
        stream_id: StreamId,
        selected: &[CodeComment],
    ) -> Result<(), CoreError> {
        if selected
            .iter()
            .any(|comment| comment.status == CommentStatus::Resolved)
            // Raw: while an agent is still working is exactly when the
            // worktree is most likely ahead of GitHub.
            && self
                .local_change_facts_raw(stream_id)?
                .0
                .is_some_and(|code| code.dirty || code.unpushed)
        {
            return Err(CoreError::invalid(
                "Push your fixes first. Update PR posts these replies after the push.",
            ));
        }
        Ok(())
    }

    fn push_comment_changes_to_github(
        &self,
        repo: &crate::domain::RepoRef,
        comment: &CodeComment,
        github: &GithubCommentLink,
        thread: &ReviewThread,
    ) -> Result<(), CoreError> {
        for reply in comment.replies.iter().filter(|reply| reply.pending_sync) {
            let gh_reply_id = if let Some(posted) = thread
                .thread_comments
                .iter()
                .skip(1)
                .find(|posted| marked_reply(&posted.body).is_some_and(|(_, id)| id == reply.id))
            {
                posted.id.clone()
            } else {
                let body = format!("{}{REPLY_MARKER}{} -->", reply.body, reply.id);
                self.deps
                    .github
                    .reply_to_review_thread(repo, &github.thread_id, &body)?
            };
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let _recorded = record_github_reply(&tx, comment.id, reply.id, &gh_reply_id, None)?;
            tx.commit()?;
        }
        let local_closed = comment.status != CommentStatus::Open;
        if github.pending_status.is_some() {
            if local_closed && !thread.resolved {
                self.deps
                    .github
                    .resolve_review_thread(repo, &github.thread_id)?;
            } else if !local_closed && thread.resolved {
                self.deps
                    .github
                    .unresolve_review_thread(repo, &github.thread_id)?;
            }
            let conn = self.lock()?;
            let _updated = conn.execute(
                "UPDATE review_comments SET github_resolved = ?2 WHERE id = ?1",
                params![comment.id, local_closed],
            )?;
        }
        Ok(())
    }

    pub(crate) fn reply_to_review_comment(
        &self,
        id: ActionId,
        actor: Actor,
        comment_id: ReviewCommentId,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let author = CommentAuthor::from_session(actor.session_id());
        let body = written(body)?;
        self.on_comment(id, comment_id, |tx, now| {
            let _rows = tx.execute(
                "INSERT INTO review_comment_replies (id, comment_id, author_session_id,
                             body, created_at, updated_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![
                    ReviewReplyId::generate(),
                    comment_id,
                    author.session(),
                    body,
                    now
                ],
            )?;
            Ok(EventPayload::ReviewCommentReplied { comment_id })
        })
    }

    pub(crate) fn edit_review_comment(
        &self,
        id: ActionId,
        actor: Actor,
        comment_id: ReviewCommentId,
        reply_id: Option<ReviewReplyId>,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let author = CommentAuthor::from_session(actor.session_id());
        let body = written(body)?;
        self.on_comment(id, comment_id, |tx, now| {
            by_author(tx, comment_id, reply_id, &author, "edit")?;
            if reply_id.is_some() {
                self.check_reply_sync(comment_id, reply_id)?;
            }
            let _rows = match reply_id {
                Some(reply_id) => tx.execute(
                    "UPDATE review_comment_replies SET body = ?2, edited = 1,
                                 updated_at = ?3 WHERE id = ?1",
                    params![reply_id, body, now],
                )?,
                None => tx.execute(
                    "UPDATE review_comments SET body = ?2, edited = 1 WHERE id = ?1",
                    params![comment_id, body],
                )?,
            };
            Ok(EventPayload::ReviewCommentEdited {
                comment_id,
                reply_id,
            })
        })
    }

    pub(crate) fn delete_review_comment(
        &self,
        id: ActionId,
        actor: Actor,
        comment_id: ReviewCommentId,
        reply_id: Option<ReviewReplyId>,
    ) -> Result<ActionOutcome, CoreError> {
        let author = CommentAuthor::from_session(actor.session_id());
        self.on_comment(id, comment_id, |tx, _now| {
            by_author(tx, comment_id, reply_id, &author, "delete")?;
            self.check_reply_sync(comment_id, reply_id)?;
            if let Some(reply_id) = reply_id {
                let _rows = tx.execute(
                    "DELETE FROM review_comment_replies WHERE id = ?1",
                    [reply_id],
                )?;
                return Ok(EventPayload::ReviewCommentDeleted {
                    comment_id,
                    reply_id: Some(reply_id),
                });
            }
            let _rows = tx.execute("DELETE FROM review_comments WHERE id = ?1", [comment_id])?;
            Ok(EventPayload::ReviewCommentDeleted {
                comment_id,
                reply_id: None,
            })
        })
    }

    fn check_reply_sync(
        &self,
        comment_id: ReviewCommentId,
        reply_id: Option<ReviewReplyId>,
    ) -> Result<(), CoreError> {
        let replies = self
            .syncing_replies
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        // Deleting a thread would cascade to all its replies.
        let syncing = match reply_id {
            Some(id) => replies.contains_key(&id),
            None => replies.values().any(|id| *id == comment_id),
        };
        if syncing {
            return Err(CoreError::invalid(
                "A reply in this thread is syncing to GitHub. Try again when it finishes.",
            ));
        }
        Ok(())
    }

    pub(crate) fn set_review_comment_status(
        &self,
        id: ActionId,
        actor: Actor,
        comment_id: ReviewCommentId,
        status: CommentStatus,
    ) -> Result<ActionOutcome, CoreError> {
        let author = CommentAuthor::from_session(actor.session_id());
        self.on_comment(id, comment_id, |tx, _now| {
                    let resolved_by = (status != CommentStatus::Open).then(|| author.stored());
                    let _rows = tx.execute(
                        "UPDATE review_comments SET status = ?2, resolved_by = ?3, fixing_session_id = NULL,
                         github_defer_resolution = CASE WHEN status != ?2 THEN 0 ELSE github_defer_resolution END,
                         github_wont_fix_replied = CASE WHEN status != ?2 THEN 0 ELSE github_wont_fix_replied END
                         WHERE id = ?1",
                        params![comment_id, status, resolved_by],
                    )?;
                    Ok(EventPayload::ReviewCommentStatusChanged { comment_id, status })
                })
    }

    pub(crate) fn update_review_comment(
        &self,
        id: ActionId,
        session: SessionId,
        comment_id: ReviewCommentId,
        status: CommentProgress,
        reply: Option<&str>,
    ) -> Result<ActionOutcome, CoreError> {
        let author = CommentAuthor::Agent {
            session_id: session,
        };
        let reply = reply.map(written).transpose()?;
        if status != CommentProgress::Fixing && reply.is_none() {
            return Err(CoreError::invalid(
                "Explain what changed or why you will not fix this finding.",
            ));
        }
        self.on_comment(id, comment_id, |tx, now| {
                    if status == CommentProgress::Fixing {
                        let review = crate::code_reviews::active_address(tx, session)?;
                        let selected: Vec<ReviewCommentId> = tx.query_row("SELECT comment_ids FROM code_reviews WHERE id = ?1", [review], |row| db::json_column(row, 0))?;
                        if !selected.contains(&comment_id) {
                            return Err(CoreError::invalid("This finding is not part of this turn's comments."));
                        }
                        let changed = tx.execute("UPDATE review_comments SET fixing_session_id = ?2 WHERE id = ?1 AND status = 'open'", params![comment_id, session])?;
                        if changed == 0 { return Err(CoreError::invalid("This finding is already closed.")); }
                        return Ok(EventPayload::ReviewCommentFixing { comment_id, session_id: session });
                    }
                    let status = match status {
                        CommentProgress::Open | CommentProgress::Fixing => CommentStatus::Open,
                        CommentProgress::Resolved => CommentStatus::Resolved,
                        CommentProgress::WontFix => CommentStatus::WontFix,
                    };
                    let _verified = tx.execute(
                        "UPDATE code_reviews
                         SET verified_comment_ids = json_insert(verified_comment_ids, '$[#]', ?2)
                         WHERE session_id = ?1 AND status = 'running' AND previous_review_id IS NOT NULL
                           AND turn_id = (SELECT current_turn_id FROM sessions WHERE id = ?1)
                           AND EXISTS (SELECT 1 FROM json_each(comment_ids) WHERE value = ?2)
                           AND NOT EXISTS (SELECT 1 FROM json_each(verified_comment_ids) WHERE value = ?2)",
                        params![session, comment_id],
                    )?;
                    if let Some(reply) = reply {
                        let _inserted = tx.execute("INSERT INTO review_comment_replies (id, comment_id, author_session_id, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)", params![ReviewReplyId::generate(), comment_id, session, reply, now])?;
                        let stream_id: StreamId = tx.query_row("SELECT stream_id FROM review_comments WHERE id = ?1", [comment_id], |row| row.get(0))?;
                        let stream = db::require_stream(tx, stream_id)?;
                        db::insert_event(tx, &self.event(id, Some(stream_id), stream.repository_id, EventPayload::ReviewCommentReplied { comment_id }))?;
                    }
                    let _changed = tx.execute("UPDATE review_comments SET status = ?2, resolved_by = ?3, fixing_session_id = NULL,
                         github_defer_resolution = CASE WHEN status != ?2 THEN 0 ELSE github_defer_resolution END,
                         github_wont_fix_replied = CASE WHEN status != ?2 THEN 0 ELSE github_wont_fix_replied END
                         WHERE id = ?1", params![comment_id, status, (status != CommentStatus::Open).then(|| author.stored())])?;
                    Ok(EventPayload::ReviewCommentStatusChanged { comment_id, status })
                })
    }

    pub(crate) fn add_review_comment(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        location: (&str, CommentSide, u32, &str),
        body: &str,
        finding: Option<(SessionId, CommentSeverity)>,
    ) -> Result<ActionOutcome, CoreError> {
        let (path, side, line, line_text) = location;
        let body = written(body)?;
        if path.trim().is_empty() || line == 0 {
            return Err(CoreError::invalid("Choose a line to comment on."));
        }
        crate::code_reviews::relative_path(path)?;
        let author = CommentAuthor::from_session(actor.session_id());
        if let Some((session, severity)) = finding {
            self.check_review_finding(session, stream_id, location, severity)?;
        }
        let comment_id = ReviewCommentId::generate();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let now = self.now();
            let review_id = if let Some((session, _)) = finding {
                let review = crate::code_reviews::active(tx, session)?;
                let duplicate: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM review_comments WHERE stream_id = ?1 AND path = ?2 AND side = ?3 AND line_text = ?4 AND trim(body) = ?5)",
                    params![stream_id, path, side, line_text, body], |row| row.get(0),
                )?;
                if duplicate { return Err(CoreError::invalid("This finding already exists. Reply to its thread instead.")); }
                Some(review)
            } else {
                None
            };
            let _rows = tx.execute(
                "INSERT INTO review_comments (id, stream_id, path, side, line, line_text,
                     author_session_id, body, created_at, updated_at, severity, review_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11)",
                params![
                    comment_id,
                    stream_id,
                    path,
                    side,
                    line,
                    line_text,
                    author.session(),
                    body,
                    now,
                    finding.map(|(_, severity)| severity),
                    review_id
                ],
            )?;
            if let Some(review_id) = review_id {
                let _counted = tx.execute(
                    "UPDATE code_reviews SET finding_count = finding_count + 1 WHERE id = ?1",
                    [review_id],
                )?;
            }
            let payload = EventPayload::ReviewCommentAdded {
                comment_id,
                path: path.to_owned(),
                line,
            };
            db::insert_event(
                tx,
                &self.event(id, Some(stream_id), stream.repository_id, payload),
            )?;
            Ok(ActionOutcome::ReviewCommentsChanged { stream, comment_id })
        })
    }

    /// Changes a thread and records its event in the same transaction.
    fn on_comment(
        &self,
        id: ActionId,
        comment_id: ReviewCommentId,
        change: impl FnOnce(&Connection, Timestamp) -> Result<EventPayload, CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let stream_id = comment_stream(tx, comment_id)?;
            let stream = db::require_stream(tx, stream_id)?;
            let now = self.now();
            let payload = change(tx, now)?;
            let _rows = tx.execute(
                "UPDATE review_comments SET updated_at = ?2 WHERE id = ?1",
                params![comment_id, now],
            )?;
            db::insert_event(
                tx,
                &self.event(id, Some(stream_id), stream.repository_id, payload),
            )?;
            Ok(ActionOutcome::ReviewCommentsChanged { stream, comment_id })
        })
    }
}

/// Only a comment's or reply's author may edit or delete it. GitHub-authored
/// comments and already-synced replies cannot be edited or deleted locally.
fn by_author(
    conn: &Connection,
    comment_id: ReviewCommentId,
    reply_id: Option<ReviewReplyId>,
    author: &CommentAuthor,
    verb: &str,
) -> Result<(), CoreError> {
    let written_by: Option<(Option<SessionId>, Option<String>, Option<String>)> = match reply_id {
        Some(reply_id) => conn
            .query_row(
                "SELECT author_session_id, author_github_login, github_comment_id
                 FROM review_comment_replies
                 WHERE id = ?1 AND comment_id = ?2",
                params![reply_id, comment_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?,
        None => conn
            .query_row(
                "SELECT author_session_id, author_github_login, github_thread_id
                 FROM review_comments WHERE id = ?1",
                [comment_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?,
    };
    match written_by {
        None => Err(CoreError::invalid("That reply doesn't exist.")),
        Some((_, None, Some(_))) if reply_id.is_some() => Err(CoreError::invalid(format!(
            "Replies already synced to GitHub cannot be {verb}d here."
        ))),
        Some((session, None, _)) if &CommentAuthor::from_session(session) == author => Ok(()),
        Some(_) => Err(CoreError::invalid(format!(
            "Only its author can {verb} this comment."
        ))),
    }
}

/// The comments among `comment_ids` (or all, when empty) that still have
/// changes GitHub can take, after taking in what GitHub has now.
fn still_pending(
    all_comments: Vec<CodeComment>,
    comment_ids: &[ReviewCommentId],
) -> Vec<CodeComment> {
    all_comments
        .into_iter()
        .filter(|comment| comment_ids.is_empty() || comment_ids.contains(&comment.id))
        .filter(|comment| {
            comment.github.as_ref().is_some_and(|gh| {
                gh.pending_sync
                    && gh.pending_status != Some(GithubReviewStatusChange::NeedsWontFixNote)
            })
        })
        .collect()
}

fn select_pending_github_targets(
    all_comments: Vec<CodeComment>,
    comment_ids: &[ReviewCommentId],
) -> Result<Vec<CodeComment>, CoreError> {
    let targets: Vec<CodeComment> = if comment_ids.is_empty() {
        all_comments
            .into_iter()
            .filter(|comment| {
                comment.github.as_ref().is_some_and(|gh| {
                    gh.pending_sync
                        && gh.pending_status != Some(GithubReviewStatusChange::NeedsWontFixNote)
                })
            })
            .collect()
    } else {
        let mut seen = HashSet::new();
        comment_ids
            .iter()
            .filter(|&&id| seen.insert(id))
            .map(|target_id| {
                all_comments
                    .iter()
                    .find(|comment| comment.id == *target_id)
                    .cloned()
                    .ok_or_else(|| CoreError::not_found("Review comment", target_id))
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    if targets.is_empty() {
        return Err(CoreError::invalid(
            "There are no pending GitHub comment changes to sync.",
        ));
    }
    for comment in &targets {
        let Some(github) = comment.github.as_ref() else {
            return Err(CoreError::invalid(
                "Only comments linked to a GitHub pull request thread can be synced to GitHub.",
            ));
        };
        if !github.pending_sync {
            return Err(CoreError::invalid(
                "This comment has no pending changes to sync to GitHub.",
            ));
        }
        if github.pending_status == Some(GithubReviewStatusChange::NeedsWontFixNote) {
            return Err(CoreError::invalid(
                "Write a comment explaining why you won't fix this before syncing to GitHub.",
            ));
        }
    }
    Ok(targets)
}

pub(crate) fn comment_stream(
    conn: &Connection,
    comment_id: ReviewCommentId,
) -> Result<StreamId, CoreError> {
    conn.query_row(
        "SELECT stream_id FROM review_comments WHERE id = ?1",
        [comment_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| CoreError::not_found("Review comment", &comment_id))
}
