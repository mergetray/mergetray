//! Comments on lines of a stream's diff, before any pull request: a person's
//! own now, an agent review's later. A comment anchors by its line's text, so
//! it follows the code as it moves; when the line is gone it's outdated.
use std::collections::HashMap;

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
use crate::stream_code::CodeFile;
use crate::time::Timestamp;

text_enum!(
    /// The side of the diff a comment is on: removed lines are old, the rest new.
    CommentSide {
        Old => "old",
        New => "new",
    }
);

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum CommentAuthor {
    Person,
    Agent { session_id: SessionId },
}

impl CommentAuthor {
    const fn session(self) -> Option<SessionId> {
        match self {
            Self::Person => None,
            Self::Agent { session_id } => Some(session_id),
        }
    }

    const fn from_session(session: Option<SessionId>) -> Self {
        match session {
            None => Self::Person,
            Some(session_id) => Self::Agent { session_id },
        }
    }

    /// How `resolved_by` stores it.
    fn stored(self) -> String {
        self.session()
            .map_or_else(|| "person".to_owned(), |session| session.to_string())
    }

    fn from_stored(value: &str) -> Option<Self> {
        if value == "person" {
            return Some(Self::Person);
        }
        SessionId::parse(value)
            .ok()
            .map(|session_id| Self::Agent { session_id })
    }
}

/// A thread on a line: the comment, where its line is now, and its replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeReply {
    pub id: ReviewReplyId,
    pub author: CommentAuthor,
    pub body: String,
    pub edited: bool,
    pub created_at: Timestamp,
}

/// Every comment on the stream, oldest first, with its replies. Not anchored yet.
pub(crate) fn stream_comments(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<CodeComment>, CoreError> {
    let mut replies: HashMap<ReviewCommentId, Vec<CodeReply>> = HashMap::new();
    let mut statement = conn.prepare(
        "SELECT r.comment_id, r.id, r.author_session_id, r.body, r.edited, r.created_at
         FROM review_comment_replies r JOIN review_comments c ON c.id = r.comment_id
         WHERE c.stream_id = ?1 ORDER BY r.created_at, r.rowid",
    )?;
    for row in statement.query_map([stream_id], |row| {
        Ok((
            row.get::<_, ReviewCommentId>(0)?,
            CodeReply {
                id: row.get(1)?,
                author: CommentAuthor::from_session(row.get(2)?),
                body: row.get(3)?,
                edited: row.get(4)?,
                created_at: row.get(5)?,
            },
        ))
    })? {
        let (comment_id, reply) = row?;
        replies.entry(comment_id).or_default().push(reply);
    }
    let mut statement = conn.prepare(
        "SELECT id, path, side, line, line_text, author_session_id, body, edited,
                status, resolved_by, created_at, severity, review_id, fixing_session_id
         FROM review_comments WHERE stream_id = ?1 ORDER BY created_at, rowid",
    )?;
    let comments = statement
        .query_map([stream_id], |row| {
            Ok(CodeComment {
                id: row.get(0)?,
                path: row.get(1)?,
                side: row.get(2)?,
                line: row.get(3)?,
                line_text: row.get(4)?,
                anchor: None,
                author: CommentAuthor::from_session(row.get(5)?),
                body: row.get(6)?,
                edited: row.get(7)?,
                status: row.get(8)?,
                resolved_by: row
                    .get::<_, Option<String>>(9)?
                    .and_then(|value| CommentAuthor::from_stored(&value)),
                created_at: row.get(10)?,
                severity: row.get(11)?,
                review_id: row.get(12)?,
                fixing_by: row.get(13)?,
                replies: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(comments
        .into_iter()
        .map(|mut comment| {
            comment.replies = replies.remove(&comment.id).unwrap_or_default();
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
    prompt.push_str(
        "\n\nMergeTray comment tools: call update_review_comment with status fixing when starting a comment, then resolved or wont_fix with a brief reply (reply without changing status to answer questions).\n\nSelected local comments (address only these IDs):\n",
    );
    prompt.push_str(&serde_json::to_string_pretty(&comments)?);
    Ok(comments.into_iter().map(|comment| comment.id).collect())
}

/// Where a comment's line is in this file's diff: a line on its side with the
/// same text, the nearest to where it was written. `None` when there's none.
pub(crate) fn anchor(file: &CodeFile, comment: &CodeComment) -> Option<u32> {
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
            let count = tx.execute("DELETE FROM review_comments WHERE stream_id = ?1", [stream_id])?;
            let _marked = tx.execute(
                "UPDATE code_reviews SET comments_cleared_at = ?2 WHERE stream_id = ?1 AND comments_cleared_at IS NULL",
                params![stream_id, self.now()],
            )?;
            db::insert_event(tx, &self.event(id, Some(stream_id), stream.repository_id,
                EventPayload::ReviewCommentsCleared { count: u32::try_from(count).unwrap_or(u32::MAX) }))?;
            Ok(ActionOutcome::ReviewHistoryChanged { stream })
        })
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
            by_author(tx, comment_id, reply_id, author, "edit")?;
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
            by_author(tx, comment_id, reply_id, author, "delete")?;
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
                        "UPDATE review_comments SET status = ?2, resolved_by = ?3, fixing_session_id = NULL WHERE id = ?1",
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
                    let _changed = tx.execute("UPDATE review_comments SET status = ?2, resolved_by = ?3, fixing_session_id = NULL WHERE id = ?1", params![comment_id, status, (status != CommentStatus::Open).then(|| author.stored())])?;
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

/// Only a comment's or reply's author may edit or delete it.
fn by_author(
    conn: &Connection,
    comment_id: ReviewCommentId,
    reply_id: Option<ReviewReplyId>,
    author: CommentAuthor,
    verb: &str,
) -> Result<(), CoreError> {
    let written_by: Option<Option<SessionId>> = match reply_id {
        Some(reply_id) => conn
            .query_row(
                "SELECT author_session_id FROM review_comment_replies
                 WHERE id = ?1 AND comment_id = ?2",
                params![reply_id, comment_id],
                |row| row.get(0),
            )
            .optional()?,
        None => conn
            .query_row(
                "SELECT author_session_id FROM review_comments WHERE id = ?1",
                [comment_id],
                |row| row.get(0),
            )
            .optional()?,
    };
    match written_by {
        None => Err(CoreError::invalid("That reply doesn't exist.")),
        Some(session) if CommentAuthor::from_session(session) == author => Ok(()),
        Some(_) => Err(CoreError::invalid(format!(
            "Only its author can {verb} this comment."
        ))),
    }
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
