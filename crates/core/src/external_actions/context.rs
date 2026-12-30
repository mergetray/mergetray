//! Context doc tools, scoped to the authenticated session's stream. Agents
//! read the doc and edit it; their edits wait for a person to accept or undo.
//! They add images the doc can show, which the core copies into the stream's
//! context images, so a sandboxed agent needs no write access outside its
//! worktree.
//! They also comment on it in threads, edit their own comments, react, and
//! resolve threads.
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor, ActorKind};
use crate::context::ContextEdit;
use crate::context_comments::ContextThread;
use crate::context_images::ContextImageAnswer;
use crate::error::CoreError;
use crate::ids::{ApprovalId, ContextCommentId, SessionId, StreamId};

use super::SessionToolScope;

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ReadContext {
        stream_id: Option<StreamId>,
    },
    EditContext {
        stream_id: Option<StreamId>,
        doc: Option<String>,
        section: Option<String>,
        replace: Option<String>,
        old_text: Option<String>,
        new_text: Option<String>,
        reason: String,
        base_revision: u32,
    },
    AddContextImage {
        stream_id: Option<StreamId>,
        path: String,
    },
    ContextHistory {
        stream_id: Option<StreamId>,
        #[serde(default = "default_versions")]
        limit: usize,
    },
    ListContextComments {
        stream_id: Option<StreamId>,
        #[serde(default)]
        include_resolved: bool,
    },
    AddContextComment {
        stream_id: Option<StreamId>,
        body: String,
        section: Option<String>,
        quote: Option<String>,
        reply_to: Option<ContextCommentId>,
    },
    EditContextComment {
        stream_id: Option<StreamId>,
        comment_id: ContextCommentId,
        base: String,
        body: String,
    },
    ReactToContextComment {
        stream_id: Option<StreamId>,
        comment_id: ContextCommentId,
        emoji: String,
        #[serde(default)]
        remove: bool,
    },
    ResolveContextThread {
        stream_id: Option<StreamId>,
        thread_id: ContextCommentId,
        #[serde(default)]
        reopen: bool,
    },
}

/// A thread as an agent reads it: who wrote each comment relative to the
/// agent ("you", "person", or another "agent").
fn thread_json(thread: &ContextThread, session_id: SessionId) -> Value {
    let author = |actor: ActorKind, session: Option<SessionId>| match (actor, session) {
        (ActorKind::Agent, Some(id)) if id == session_id => "you",
        (ActorKind::Human, _) => "person",
        _ => "agent",
    };
    let comments: Vec<Value> = thread
        .comments
        .iter()
        .map(|comment| {
            json!({
                "id": comment.id,
                "parentId": comment.parent_id,
                "author": author(comment.actor, comment.session_id),
                "body": comment.body,
                "edited": comment.edited_at.is_some(),
                "deleted": comment.deleted_at.is_some(),
                "revision": comment.revision,
                "createdAt": comment.created_at,
                "reactions": comment.reactions.iter().map(|r| json!({
                    "emoji": r.emoji,
                    "author": author(r.actor, r.session_id),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!({
        "id": thread.id,
        "section": thread.section,
        "quote": thread.quote,
        "resolved": thread.resolved_at.is_some(),
        "comments": comments,
    })
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "This adapter expects a context comment outcome."
)]
fn comment_result(
    outcome: Result<ActionOutcome, CoreError>,
) -> Result<ContextCommentId, CoreError> {
    match outcome? {
        ActionOutcome::ContextCommentsChanged { comment_id, .. } => Ok(comment_id),
        _ => Err(CoreError::invalid("Unexpected comment result.")),
    }
}

const fn default_versions() -> usize {
    10
}

fn add_context_image_tool(
    core: &Core,
    session_id: SessionId,
    stream_id: StreamId,
    path: &str,
) -> Result<Value, CoreError> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(CoreError::invalid("Pass the image's absolute path."));
    }
    let waiting = |approval_id: ApprovalId| {
        json!({
            "status": "approval_required",
            "approvalId": approval_id,
            "path": path,
            "message": "Waiting for a person to approve copying this image from outside the worktree. Once approved, call add_context_image with the same path again to get the copied Markdown link.",
        })
    };
    match core.claim_context_image_answer(session_id, stream_id, path)? {
        Some(ContextImageAnswer::Copied(copied)) => {
            return Ok(json!({
                "markdown": format!("![]({copied})"),
                "path": copied,
                "message": "Paste the Markdown into the doc with edit_context to show the image.",
            }));
        }
        Some(ContextImageAnswer::Pending(approval_id)) => return Ok(waiting(approval_id)),
        Some(ContextImageAnswer::Failed(error)) => {
            return Err(CoreError::invalid(format!(
                "A person approved the image, but copying it failed: {error}"
            )));
        }
        Some(ContextImageAnswer::Declined(approval_id)) => {
            return Ok(json!({
                "status": "declined",
                "approvalId": approval_id,
                "path": path,
                "message": "A person declined copying this image. Calling add_context_image again asks them again.",
            }));
        }
        None => {}
    }
    match core.dispatch(
        Actor::Agent { session_id },
        Action::AddContextImage {
            stream_id,
            path: path.to_owned(),
        },
    ) {
        Ok(ActionOutcome::ContextImageAdded { path, .. }) => Ok(json!({
            "markdown": format!("![]({path})"),
            "path": path,
            "message": "Paste the Markdown into the doc with edit_context to show the image.",
        })),
        Ok(_) => Err(CoreError::invalid("Unexpected context image result.")),
        Err(CoreError::ContextImageApprovalRequired) => {
            let approval_id = core.request_context_image_approval(session_id, stream_id, path)?;
            Ok(waiting(approval_id))
        }
        Err(error) => Err(error),
    }
}

fn context_history_tool(
    core: &Core,
    stream_id: StreamId,
    scope: SessionToolScope,
    target_stream: Option<StreamId>,
    limit: usize,
) -> Result<Value, CoreError> {
    let target_id = super::resolve_read_stream(core, stream_id, scope, target_stream)?;
    let versions: Vec<Value> = core
        .context_history(target_id)?
        .into_iter()
        .take(limit)
        .map(|version| {
            json!({
                "revision": version.revision,
                "actor": version.actor,
                "sessionId": version.session_id,
                "review": version.review,
                "sections": version.sections,
                "reason": version.reason,
                "restoredFrom": version.restored_from,
                "createdAt": version.created_at,
            })
        })
        .collect();
    Ok(json!({ "versions": versions }))
}

pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    stream_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    match request {
        Request::ReadContext {
            stream_id: target_stream,
        } => {
            let target_id = super::resolve_read_stream(core, stream_id, scope, target_stream)?;
            core.read_context(target_id)
        }
        Request::EditContext {
            stream_id: target_stream,
            doc,
            section,
            replace,
            old_text,
            new_text,
            reason,
            base_revision,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            let edit = match (replace, old_text, new_text) {
                (Some(body), None, None) => ContextEdit::Replace { body },
                (None, Some(old_text), Some(new_text)) => {
                    ContextEdit::ReplaceText { old_text, new_text }
                }
                _ => {
                    return Err(CoreError::invalid(
                        "Pass either replace, or oldText and newText.",
                    ));
                }
            };
            let outcome = core.dispatch(
                Actor::Agent { session_id },
                Action::AgentEditContext {
                    stream_id: target_id,
                    doc,
                    section,
                    edit,
                    reason,
                    base_revision,
                },
            );
            match outcome {
                Ok(ActionOutcome::AgentContextEdited {
                    proposal, revision, ..
                }) => Ok(json!({
                    "status": "applied",
                    "streamId": target_id,
                    "editId": proposal.id,
                    "revision": revision,
                    "doc": proposal.doc,
                    "section": proposal.section,
                    "message": "In the doc now, marked as yours until a person accepts or undoes it. Use this revision as baseRevision for your next edit.",
                })),
                Ok(_) => Err(CoreError::invalid("Unexpected context edit result.")),
                // The doc moved on: hand back what it says now, to edit again.
                Err(CoreError::Conflict { message, .. }) => {
                    let mut current = core.read_context(target_id)?;
                    if let Value::Object(fields) = &mut current {
                        let _previous = fields.insert("status".to_owned(), json!("conflict"));
                        let _previous = fields.insert("message".to_owned(), json!(message));
                    }
                    Ok(current)
                }
                Err(error) => Err(error),
            }
        }
        Request::AddContextImage {
            stream_id: target_stream,
            path,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            add_context_image_tool(core, session_id, target_id, &path)
        }
        Request::ContextHistory {
            stream_id: target_stream,
            limit,
        } => context_history_tool(core, stream_id, scope, target_stream, limit),
        request @ (Request::ListContextComments { .. }
        | Request::AddContextComment { .. }
        | Request::EditContextComment { .. }
        | Request::ReactToContextComment { .. }
        | Request::ResolveContextThread { .. }) => {
            comments(core, session_id, stream_id, scope, request)
        }
    }
}

/// The comment tools.
#[expect(
    clippy::too_many_lines,
    reason = "handles all five context-comment MCP tools in one flat match"
)]
fn comments(
    core: &Core,
    session_id: SessionId,
    stream_id: StreamId,
    scope: SessionToolScope,
    request: Request,
) -> Result<Value, CoreError> {
    let actor = Actor::Agent { session_id };
    match request {
        Request::ListContextComments {
            stream_id: target_stream,
            include_resolved,
        } => {
            let target_id = super::resolve_read_stream(core, stream_id, scope, target_stream)?;
            let threads = core.context_threads(target_id)?;
            let resolved = threads.iter().filter(|t| t.resolved_at.is_some()).count();
            let shown: Vec<Value> = threads
                .iter()
                .filter(|t| include_resolved || t.resolved_at.is_none())
                .map(|t| thread_json(t, session_id))
                .collect();
            let revision = core.read_context(target_id)?.get("revision").cloned();
            Ok(json!({
                "revision": revision,
                "threads": shown,
                "resolvedThreads": if include_resolved { 0 } else { resolved },
            }))
        }
        Request::AddContextComment {
            stream_id: target_stream,
            body,
            section,
            quote,
            reply_to,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            let comment_id = comment_result(core.dispatch(
                actor,
                Action::AddContextComment {
                    stream_id: target_id,
                    reply_to,
                    section,
                    quote,
                    body,
                },
            ))?;
            let thread = core
                .context_threads(target_id)?
                .into_iter()
                .find(|t| t.comments.iter().any(|c| c.id == comment_id))
                .map_or(comment_id, |t| t.id);
            Ok(json!({ "streamId": target_id, "commentId": comment_id, "threadId": thread }))
        }
        Request::EditContextComment {
            stream_id: target_stream,
            comment_id,
            base,
            body,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            let comment_id = comment_result(core.dispatch(
                actor,
                Action::EditContextComment {
                    stream_id: target_id,
                    comment_id,
                    base: Some(base),
                    body,
                },
            ))?;
            Ok(json!({ "streamId": target_id, "commentId": comment_id }))
        }
        Request::ReactToContextComment {
            stream_id: target_stream,
            comment_id,
            emoji,
            remove,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            let _comment = comment_result(core.dispatch(
                actor,
                Action::ReactToContextComment {
                    stream_id: target_id,
                    comment_id,
                    emoji,
                    add: !remove,
                },
            ))?;
            Ok(json!({ "streamId": target_id, "reacted": !remove }))
        }
        Request::ResolveContextThread {
            stream_id: target_stream,
            thread_id,
            reopen,
        } => {
            let target_id = target_stream.unwrap_or(stream_id);
            let thread = comment_result(core.dispatch(
                actor,
                Action::ResolveContextThread {
                    stream_id: target_id,
                    thread_id,
                    resolved: !reopen,
                },
            ))?;
            Ok(json!({ "streamId": target_id, "threadId": thread, "resolved": !reopen }))
        }
        Request::ReadContext { .. }
        | Request::EditContext { .. }
        | Request::AddContextImage { .. }
        | Request::ContextHistory { .. } => Err(CoreError::invalid("Not a comment tool.")),
    }
}
