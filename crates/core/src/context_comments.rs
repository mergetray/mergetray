//! Threaded comments on the stream's context doc, from people and agents.
//!
//! A thread is its first comment and the replies under it, as a tree: any
//! comment can be answered, and each reply names the comment it answers (its
//! parent) and the thread it's in, as Reddit and Hacker News keep them. The
//! interface decides how deep to indent. Each comment records the doc's
//! revision when it was written, and a thread may be about one section, named
//! by its heading. People and agents react from a small fixed set, and resolve
//! threads; a new reply reopens one. People and agents edit their own comments;
//! people tick task boxes in any comment and delete any; a deleted comment
//! with replies under it keeps its place without its text.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::{ActionOutcome, Actor, ActorKind};
use crate::db;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, ContextCommentId, SessionId, StreamId};
use crate::time::Timestamp;

/// The reactions there are. A fixed set keeps them quick to give and read,
/// and gives agents plain signals: 👀 seen, ✅ done.
pub const REACTIONS: [&str; 5] = ["👍", "👎", "👀", "✅", "🎉"];

/// The longest comment, in characters.
const MAX_LENGTH: usize = 20_000;

/// How much of a comment its event keeps for the activity list, in characters.
const EXCERPT_LENGTH: usize = 140;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommentReaction {
    pub emoji: String,
    pub actor: ActorKind,
    /// The agent's session; `None` for a person.
    pub session_id: Option<SessionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextComment {
    pub id: ContextCommentId,
    /// The thread's first comment; its own id for that comment.
    pub thread_id: ContextCommentId,
    /// The comment this one answers; `None` for a thread's first comment.
    pub parent_id: Option<ContextCommentId>,
    /// Who wrote it: a person, or an agent.
    pub actor: ActorKind,
    pub session_id: Option<SessionId>,
    /// The doc's revision when it was written.
    pub revision: u32,
    /// Markdown; empty once deleted.
    pub body: String,
    pub created_at: Timestamp,
    pub edited_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
    pub reactions: Vec<CommentReaction>,
}

/// A thread: its first comment and the replies after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextThread {
    /// The first comment's id.
    pub id: ContextCommentId,
    /// The heading it's about, as the doc spelled it; `None` for the whole doc.
    pub section: Option<String>,
    /// For an inline thread: the doc's text it's about, as the doc showed it.
    /// The doc may have changed since.
    pub quote: Option<String>,
    pub resolved_at: Option<Timestamp>,
    pub resolved_by: Option<ActorKind>,
    pub resolved_session_id: Option<SessionId>,
    /// The first comment, then its replies at every depth, oldest first; each
    /// names its parent. A deleted comment stays, without its text, while
    /// replies under it remain; otherwise it's left out.
    pub comments: Vec<ContextComment>,
}

/// A stored comment, with its thread's fields when it starts one.
struct Row {
    comment: ContextComment,
    stream_id: StreamId,
    section: Option<String>,
    quote: Option<String>,
    resolved_at: Option<Timestamp>,
    resolved_by: Option<ActorKind>,
    resolved_session_id: Option<SessionId>,
}

const COLUMNS: &str = "id, thread_id, actor, session_id, revision, body, created_at, edited_at,
    deleted_at, stream_id, section, quote, resolved_at, resolved_actor, resolved_session_id,
    parent_id";

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        comment: ContextComment {
            id: row.get(0)?,
            thread_id: row.get(1)?,
            actor: row.get(2)?,
            session_id: row.get(3)?,
            revision: row.get(4)?,
            body: row.get(5)?,
            created_at: row.get(6)?,
            edited_at: row.get(7)?,
            deleted_at: row.get(8)?,
            parent_id: row.get(15)?,
            reactions: Vec::new(),
        },
        stream_id: row.get(9)?,
        section: row.get(10)?,
        quote: row.get(11)?,
        resolved_at: row.get(12)?,
        resolved_by: row.get(13)?,
        resolved_session_id: row.get(14)?,
    })
}

/// The stream's threads, oldest first, leaving out what's been deleted.
pub(crate) fn threads(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<ContextThread>, CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM context_comments WHERE stream_id = ?1 ORDER BY created_at, rowid"
    ))?;
    let rows = statement
        .query_map([stream_id], from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    let mut reactions: HashMap<ContextCommentId, Vec<CommentReaction>> = HashMap::new();
    let mut statement = conn.prepare_cached(
        "SELECT r.comment_id, r.emoji, r.actor, r.session_id
         FROM context_comment_reactions r JOIN context_comments c ON c.id = r.comment_id
         WHERE c.stream_id = ?1 ORDER BY r.created_at, r.rowid",
    )?;
    let found = statement.query_map([stream_id], |row| {
        Ok((
            row.get::<_, ContextCommentId>(0)?,
            CommentReaction {
                emoji: row.get(1)?,
                actor: row.get(2)?,
                session_id: row.get(3)?,
            },
        ))
    })?;
    for item in found {
        let (id, reaction) = item?;
        reactions.entry(id).or_default().push(reaction);
    }
    // A deleted comment stays while a reply under it does. Replies come after
    // what they answer, so walking back from the newest sees children first.
    let mut needed: HashSet<ContextCommentId> = HashSet::new();
    let mut kept: HashSet<ContextCommentId> = HashSet::new();
    for row in rows.iter().rev() {
        let comment = &row.comment;
        if comment.deleted_at.is_none() || needed.contains(&comment.id) {
            let _new = kept.insert(comment.id);
            if let Some(parent) = comment.parent_id {
                let _new = needed.insert(parent);
            }
        }
    }
    let mut threads: Vec<ContextThread> = Vec::new();
    for row in rows {
        let mut comment = row.comment;
        if !kept.contains(&comment.id) {
            continue;
        }
        comment.reactions = reactions.remove(&comment.id).unwrap_or_default();
        if comment.id == comment.thread_id {
            threads.push(ContextThread {
                id: comment.id,
                section: row.section,
                quote: row.quote,
                resolved_at: row.resolved_at,
                resolved_by: row.resolved_by,
                resolved_session_id: row.resolved_session_id,
                comments: vec![comment],
            });
        } else if let Some(thread) = threads.iter_mut().find(|t| t.id == comment.thread_id) {
            thread.comments.push(comment);
        }
    }
    Ok(threads)
}

fn require(conn: &Connection, id: ContextCommentId, stream_id: StreamId) -> Result<Row, CoreError> {
    let row = conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM context_comments WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()?
        .ok_or_else(|| CoreError::not_found("comment", &id))?;
    if row.stream_id != stream_id {
        return Err(CoreError::invalid("That comment is on another stream."));
    }
    Ok(row)
}

/// The thread `id` is in, by its first comment, refusing one that's been deleted.
fn require_thread(
    conn: &Connection,
    id: ContextCommentId,
    stream_id: StreamId,
) -> Result<Row, CoreError> {
    let row = require(conn, id, stream_id)?;
    let root = if row.comment.thread_id == row.comment.id {
        row
    } else {
        require(conn, row.comment.thread_id, stream_id)?
    };
    let live: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM context_comments WHERE thread_id = ?1 AND deleted_at IS NULL)",
        [root.comment.id],
        |r| r.get(0),
    )?;
    if !live {
        return Err(CoreError::invalid("That thread was deleted."));
    }
    Ok(root)
}

fn checked_body(body: &str) -> Result<&str, CoreError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(CoreError::invalid("Write a comment first."));
    }
    if body.chars().count() > MAX_LENGTH {
        return Err(CoreError::invalid(format!(
            "A comment can be at most {MAX_LENGTH} characters."
        )));
    }
    Ok(body)
}

fn excerpt(body: &str) -> String {
    let line = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= EXCERPT_LENGTH {
        return line;
    }
    let cut: String = line.chars().take(EXCERPT_LENGTH).collect();
    format!("{}…", cut.trim_end())
}

/// The key that makes one reaction per author and emoji.
fn reaction_author(actor: Actor) -> String {
    actor
        .session_id()
        .map_or_else(|| "human".to_owned(), |id| id.to_string())
}

impl Core {
    pub fn context_threads(&self, stream_id: StreamId) -> Result<Vec<ContextThread>, CoreError> {
        let conn = self.lock()?;
        let _stream = db::require_stream(&conn, stream_id)?;
        threads(&conn, stream_id)
    }

    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "This lookup accepts only context comment events."
    )]
    fn comment_event(
        &self,
        tx: &Transaction<'_>,
        id: ActionId,
        stream_id: StreamId,
        payload: EventPayload,
    ) -> Result<ActionOutcome, CoreError> {
        let stream = db::require_stream(tx, stream_id)?;
        let comment_id = match &payload {
            EventPayload::ContextCommented { comment_id, .. }
            | EventPayload::ContextCommentEdited { comment_id }
            | EventPayload::ContextCommentDeleted { comment_id }
            | EventPayload::ContextCommentReacted { comment_id, .. } => *comment_id,
            EventPayload::ContextThreadResolved { thread_id, .. } => *thread_id,
            _ => return Err(CoreError::invalid("Expected a comment event.")),
        };
        db::insert_event(
            tx,
            &self.event(id, Some(stream_id), stream.repository_id, payload),
        )?;
        Ok(ActionOutcome::ContextCommentsChanged {
            stream: db::require_stream(tx, stream_id)?,
            comment_id,
        })
    }

    pub(crate) fn add_context_comment(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        reply_to: Option<ContextCommentId>,
        (section, quote): (Option<&str>, Option<&str>),
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let body = checked_body(body)?;
        let section = section.map(str::trim).filter(|s| !s.is_empty());
        let now = self.now();
        self.commit(id, |tx| {
            let stream = db::require_stream(tx, stream_id)?;
            let revision = crate::context::revision(tx, stream_id)?;
            let comment_id = ContextCommentId::generate();
            let (thread, parent, section, quote) = match reply_to {
                Some(target) => {
                    if section.is_some() || quote.is_some() {
                        return Err(CoreError::invalid(
                            "A reply belongs to its thread's section and quote; leave them out.",
                        ));
                    }
                    if require(tx, target, stream_id)?.comment.deleted_at.is_some() {
                        return Err(CoreError::invalid(
                            "That comment was deleted; reply to another in its thread.",
                        ));
                    }
                    let root = require_thread(tx, target, stream_id)?;
                    // New talk reopens a resolved thread, and the activity says so.
                    if root.resolved_at.is_some() {
                        db::insert_event(
                            tx,
                            &self.event(
                                id,
                                Some(stream_id),
                                stream.repository_id,
                                EventPayload::ContextThreadResolved {
                                    thread_id: root.comment.id,
                                    resolved: false,
                                    session_id: actor.session_id(),
                                },
                            ),
                        )?;
                    }
                    let _reopened = tx.execute(
                        "UPDATE context_comments
                         SET resolved_at = NULL, resolved_actor = NULL, resolved_session_id = NULL
                         WHERE id = ?1",
                        [root.comment.id],
                    )?;
                    (root.comment.id, Some(target), root.section, None)
                }
                None => match quote {
                    Some(quote) => {
                        let (section, quote) =
                            crate::context::find_quote(&stream.intent, section, quote)?;
                        (comment_id, None, section, Some(quote))
                    }
                    None => (
                        comment_id,
                        None,
                        section
                            .map(|name| crate::context::find_heading(&stream.intent, name))
                            .transpose()?,
                        None,
                    ),
                },
            };
            let _inserted = tx.execute(
                "INSERT INTO context_comments
                     (id, stream_id, thread_id, parent_id, actor, session_id, section, quote,
                      revision, body, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    comment_id,
                    stream_id,
                    thread,
                    parent,
                    actor.kind(),
                    actor.session_id(),
                    if thread == comment_id {
                        section.clone()
                    } else {
                        None
                    },
                    quote,
                    revision,
                    body,
                    now
                ],
            )?;
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextCommented {
                    comment_id,
                    thread_id: thread,
                    parent_id: parent,
                    session_id: actor.session_id(),
                    section,
                    reply: thread != comment_id,
                    excerpt: excerpt(body),
                },
            )
        })
    }

    pub(crate) fn edit_context_comment(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        comment_id: ContextCommentId,
        base: Option<&str>,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let body = checked_body(body)?;
        let now = self.now();
        self.commit(id, |tx| {
            let row = require(tx, comment_id, stream_id)?;
            if row.comment.deleted_at.is_some() {
                return Err(CoreError::invalid("That comment was deleted."));
            }
            if row.comment.actor != actor.kind() || row.comment.session_id != actor.session_id() {
                return Err(CoreError::invalid("You can only edit your own comments."));
            }
            if base.is_some_and(|base| base != row.comment.body) {
                return Err(changed_since());
            }
            if row.comment.body == body {
                return Err(CoreError::invalid("The edit changes nothing."));
            }
            let _edited = tx.execute(
                "UPDATE context_comments SET body = ?2, edited_at = ?3 WHERE id = ?1",
                params![comment_id, body, now],
            )?;
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextCommentEdited { comment_id },
            )
        })
    }

    /// Tick or untick task boxes, in anyone's comment, without marking it
    /// edited. Anything beyond the marks in its boxes is an edit, and a tick
    /// made on a copy older than the comment is refused, so it can't undo a
    /// newer tick.
    pub(crate) fn check_context_comment_tasks(
        &self,
        id: ActionId,
        stream_id: StreamId,
        comment_id: ContextCommentId,
        base: &str,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let row = require(tx, comment_id, stream_id)?;
            if row.comment.deleted_at.is_some() {
                return Err(CoreError::invalid("That comment was deleted."));
            }
            if base != row.comment.body {
                return Err(changed_since());
            }
            if base == body {
                return Err(CoreError::invalid("That changes nothing."));
            }
            if !only_boxes_differ(base, body) {
                return Err(CoreError::invalid(
                    "You can only tick or untick task boxes in that comment.",
                ));
            }
            let _checked = tx.execute(
                "UPDATE context_comments SET body = ?2 WHERE id = ?1",
                params![comment_id, body],
            )?;
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextCommentEdited { comment_id },
            )
        })
    }

    pub(crate) fn delete_context_comment(
        &self,
        id: ActionId,
        stream_id: StreamId,
        comment_id: ContextCommentId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let row = require(tx, comment_id, stream_id)?;
            if row.comment.deleted_at.is_some() {
                return Err(CoreError::invalid("That comment was already deleted."));
            }
            let _deleted = tx.execute(
                "UPDATE context_comments SET body = '', deleted_at = ?2 WHERE id = ?1",
                params![comment_id, now],
            )?;
            let _cleared = tx.execute(
                "DELETE FROM context_comment_reactions WHERE comment_id = ?1",
                [comment_id],
            )?;
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextCommentDeleted { comment_id },
            )
        })
    }

    pub(crate) fn react_to_context_comment(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        comment_id: ContextCommentId,
        emoji: &str,
        add: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let emoji = emoji.trim();
        if !REACTIONS.contains(&emoji) {
            return Err(CoreError::invalid(format!(
                "React with one of {}.",
                REACTIONS.join(" ")
            )));
        }
        let now = self.now();
        self.commit(id, |tx| {
            let row = require(tx, comment_id, stream_id)?;
            if row.comment.deleted_at.is_some() {
                return Err(CoreError::invalid("That comment was deleted."));
            }
            let author = reaction_author(actor);
            let changed = if add {
                tx.execute(
                    "INSERT OR IGNORE INTO context_comment_reactions
                         (comment_id, emoji, author, actor, session_id, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        comment_id,
                        emoji,
                        author,
                        actor.kind(),
                        actor.session_id(),
                        now
                    ],
                )?
            } else {
                tx.execute(
                    "DELETE FROM context_comment_reactions
                     WHERE comment_id = ?1 AND emoji = ?2 AND author = ?3",
                    params![comment_id, emoji, author],
                )?
            };
            // Reacting again, or taking back a reaction not given, changes
            // nothing: no event, so a retried call is harmless.
            if changed == 0 {
                return Ok(ActionOutcome::ContextCommentsChanged {
                    stream: db::require_stream(tx, stream_id)?,
                    comment_id,
                });
            }
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextCommentReacted {
                    comment_id,
                    emoji: emoji.to_owned(),
                    added: add,
                },
            )
        })
    }

    pub(crate) fn resolve_context_thread(
        &self,
        id: ActionId,
        actor: Actor,
        stream_id: StreamId,
        thread_id: ContextCommentId,
        resolved: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let root = require_thread(tx, thread_id, stream_id)?;
            match (resolved, root.resolved_at.is_some()) {
                (true, true) => return Err(CoreError::invalid("That thread is already resolved.")),
                (false, false) => return Err(CoreError::invalid("That thread is open.")),
                _ => {}
            }
            let _changed = if resolved {
                tx.execute(
                    "UPDATE context_comments
                     SET resolved_at = ?2, resolved_actor = ?3, resolved_session_id = ?4
                     WHERE id = ?1",
                    params![root.comment.id, now, actor.kind(), actor.session_id()],
                )?
            } else {
                tx.execute(
                    "UPDATE context_comments
                     SET resolved_at = NULL, resolved_actor = NULL, resolved_session_id = NULL
                     WHERE id = ?1",
                    [root.comment.id],
                )?
            };
            self.comment_event(
                tx,
                id,
                stream_id,
                EventPayload::ContextThreadResolved {
                    thread_id: root.comment.id,
                    resolved,
                    session_id: actor.session_id(),
                },
            )
        })
    }
}

fn changed_since() -> CoreError {
    CoreError::invalid(
        "That comment has changed since you read it. Read it again and make your change to what it says now.",
    )
}

/// Whether `after` is `before` with only task-box marks changed: every
/// character that differs is a space, `x` or `X` between `[` and `]`.
fn only_boxes_differ(before: &str, after: &str) -> bool {
    let before: Vec<char> = before.chars().collect();
    let after: Vec<char> = after.chars().collect();
    if before.len() != after.len() {
        return false;
    }
    let mark = |c: char| matches!(c, ' ' | 'x' | 'X');
    before
        .iter()
        .zip(&after)
        .enumerate()
        .filter(|(_, (old, new))| old != new)
        .all(|(at, (old, new))| {
            mark(*old)
                && mark(*new)
                && at
                    .checked_sub(1)
                    .and_then(|open| before.get(open))
                    .is_some_and(|open| *open == '[')
                && before.get(at + 1).is_some_and(|close| *close == ']')
        })
}
