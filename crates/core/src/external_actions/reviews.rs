//! Review inspection, active-review finding tools, and local/PR review initiation.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::Core;
use crate::actions::{Action, ActionOutcome, Actor};
use crate::error::CoreError;
use crate::ids::{ReviewCommentId, SessionId, StreamId};
use crate::prompts::AgentTaskKind;
use crate::review_comments::{CommentSeverity, CommentSide, CommentStatus};
use crate::sessions::{ApprovalLevel, SessionProvider, store};

use super::SessionToolScope;

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum ToolCall {
    ListReviewComments {
        stream_id: Option<StreamId>,
    },
    ListReviews {
        stream_id: Option<StreamId>,
    },
    StartLocalReview {
        stream_id: Option<StreamId>,
        provider: Option<SessionProvider>,
        model: Option<String>,
        effort: Option<String>,
        approval_level: Option<ApprovalLevel>,
    },
    ReReviewPullRequest {
        session_id: SessionId,
    },
    ReadReviewDiff {
        #[serde(default)]
        comparison: crate::code_reviews::ReviewComparison,
        path: Option<String>,
    },
    AddReviewComment {
        path: String,
        #[serde(default = "new_side")]
        side: CommentSide,
        line: u32,
        line_text: String,
        severity: CommentSeverity,
        body: String,
    },
    UpdateReviewComment {
        comment_id: ReviewCommentId,
        status: Option<crate::review_comments::CommentProgress>,
        reply: Option<String>,
    },
    ReportReviewCoverage {
        paths: Vec<String>,
        complete: bool,
    },
}

const fn new_side() -> CommentSide {
    CommentSide::New
}

pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    stream_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: ToolCall = super::parse_request(name, args)?;
    let action = match request {
        ToolCall::ReadReviewDiff { comparison, path } => {
            return Ok(serde_json::to_value(core.read_review_diff(
                session_id,
                comparison,
                path.as_deref(),
            )?)?);
        }
        ToolCall::ListReviewComments {
            stream_id: target_stream,
        } => {
            let target_id = super::resolve_read_stream(core, stream_id, scope, target_stream)?;
            return Ok(serde_json::to_value(
                crate::review_comments::stream_comments(&*core.lock()?, target_id)?,
            )?);
        }
        ToolCall::ListReviews {
            stream_id: target_stream,
        } => {
            let target_id = super::resolve_read_stream(core, stream_id, scope, target_stream)?;
            return list_reviews(core, target_id);
        }
        ToolCall::StartLocalReview {
            stream_id: target_stream,
            provider,
            model,
            effort,
            approval_level,
        } => {
            return start_local_review(
                core,
                session_id,
                stream_id,
                target_stream,
                provider,
                model,
                effort,
                approval_level,
            );
        }
        ToolCall::ReReviewPullRequest {
            session_id: target_session_id,
        } => {
            return re_review_pull_request(core, session_id, target_session_id);
        }
        ToolCall::AddReviewComment {
            path,
            side,
            line,
            line_text,
            severity,
            body,
        } => Action::AddReviewFinding {
            stream_id,
            path,
            side,
            line,
            line_text,
            severity,
            body,
        },
        ToolCall::UpdateReviewComment {
            comment_id,
            status: Some(status),
            reply,
        } => Action::UpdateReviewComment {
            comment_id,
            status,
            reply,
        },
        ToolCall::UpdateReviewComment {
            comment_id,
            status: None,
            reply,
        } => Action::ReplyToReviewComment {
            comment_id,
            body: reply.ok_or_else(|| CoreError::invalid("Write a reply or set a status."))?,
        },
        ToolCall::ReportReviewCoverage { paths, complete } => Action::ReportReviewCoverage {
            session_id,
            paths,
            complete,
        },
    };
    Ok(serde_json::to_value(
        core.dispatch(Actor::Agent { session_id }, action)?,
    )?)
}

fn list_reviews(core: &Core, target_id: StreamId) -> Result<Value, CoreError> {
    let (local_review_state, local_review_error) = match core.local_change_probe(target_id, false) {
        Ok(probe) => (probe.facts.map(|facts| facts.review), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let (reviews, posted, comments, pr_review_sessions) = {
        let conn = core.lock()?;
        let reviews = crate::code_reviews::list(&conn, target_id)?;
        let posted: Vec<Value> = crate::pulls::agent_review::posted(&conn, target_id)?
            .into_iter()
            .map(|entry| {
                json!({
                    "reviewId": entry.review_id,
                    "headSha": entry.head_sha,
                    "commentIds": entry.comment_ids,
                })
            })
            .collect();
        let comments = crate::review_comments::stream_comments(&conn, target_id)?;
        let sessions = store::sessions_for_stream(&conn, target_id, 100)?;
        let mut pr_sessions = Vec::new();
        for session in sessions {
            if let Some(task) = session.task.as_ref()
                && task.kind() == AgentTaskKind::ReviewPullRequest
                && let Ok(number) = task.pull_request()
            {
                let turns = store::turns_for_session(&conn, session.id)?.len();
                pr_sessions.push(json!({
                    "sessionId": session.id,
                    "pullRequestNumber": number,
                    "provider": session.provider,
                    "state": session.state,
                    "turns": turns,
                    "createdAt": session.created_at,
                    "updatedAt": session.updated_at,
                    "endedAt": session.ended_at,
                }));
            }
        }
        (reviews, posted, comments, pr_sessions)
    };

    let open = comments
        .iter()
        .filter(|comment| comment.status == CommentStatus::Open)
        .count();
    let resolved = comments
        .iter()
        .filter(|comment| comment.status == CommentStatus::Resolved)
        .count();
    let wont_fix = comments
        .iter()
        .filter(|comment| comment.status == CommentStatus::WontFix)
        .count();
    let blocking_open = comments
        .iter()
        .filter(|comment| {
            comment.status == CommentStatus::Open
                && comment.severity == Some(CommentSeverity::Blocking)
        })
        .count();

    Ok(json!({
        "streamId": target_id,
        "localReviewState": local_review_state,
        "localReviewError": local_review_error,
        "reviews": reviews,
        "postedPullRequestReviews": posted,
        "pullRequestReviewSessions": pr_review_sessions,
        "commentsSummary": {
            "total": comments.len(),
            "open": open,
            "resolved": resolved,
            "wontFix": wont_fix,
            "blockingOpen": blocking_open,
        },
    }))
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the optional launch parameters of the start_local_review MCP tool"
)]
fn start_local_review(
    core: &Core,
    caller_session_id: SessionId,
    root_id: StreamId,
    target_stream: Option<StreamId>,
    provider: Option<SessionProvider>,
    model: Option<String>,
    effort: Option<String>,
    approval_level: Option<ApprovalLevel>,
) -> Result<Value, CoreError> {
    let target_id = target_stream.unwrap_or(root_id);
    let provider = match provider {
        Some(provider) => provider,
        None => store::require_session(&*core.lock()?, caller_session_id)?.provider,
    };
    let outcome = core.dispatch(
        Actor::Agent {
            session_id: caller_session_id,
        },
        Action::StartLocalReview {
            stream_id: target_id,
            provider,
            model,
            effort,
            approval_level,
        },
    )?;
    let (review_session_id, reused_session) = local_review_session(outcome)?;
    let latest_review = crate::code_reviews::list(&*core.lock()?, target_id)?
        .into_iter()
        .rev()
        .find(|review| review.session_id == review_session_id);
    let is_re_review = latest_review
        .as_ref()
        .is_some_and(|review| review.previous_review_id.is_some());
    Ok(json!({
        "streamId": target_id,
        "sessionId": review_session_id,
        "reusedSession": reused_session,
        "isReReview": is_re_review,
        "review": latest_review,
    }))
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "This adapter expects a session start or update outcome."
)]
fn local_review_session(outcome: ActionOutcome) -> Result<(SessionId, bool), CoreError> {
    match outcome {
        ActionOutcome::SessionStarted { session, .. } => Ok((session.id, false)),
        ActionOutcome::SessionUpdated { session, .. } => Ok((session.id, true)),
        _ => Err(CoreError::invalid("Unexpected local review result.")),
    }
}

fn re_review_pull_request(
    core: &Core,
    caller_session_id: SessionId,
    target_session_id: SessionId,
) -> Result<Value, CoreError> {
    let outcome = core.dispatch(
        Actor::Agent {
            session_id: caller_session_id,
        },
        Action::ReReviewPullRequest {
            session_id: target_session_id,
        },
    )?;
    let ActionOutcome::SessionUpdated { session, .. } = outcome else {
        return Err(CoreError::invalid(
            "Unexpected pull request re-review result.",
        ));
    };
    let (number, head_sha) = {
        let conn = core.lock()?;
        let pr = crate::pulls::store::for_stream(&conn, session.stream_id)?;
        (
            pr.as_ref().map(|pull| pull.snapshot.number),
            pr.map(|pull| pull.snapshot.head_sha),
        )
    };
    Ok(json!({
        "streamId": session.stream_id,
        "sessionId": session.id,
        "pullRequestNumber": number,
        "headSha": head_sha,
    }))
}
