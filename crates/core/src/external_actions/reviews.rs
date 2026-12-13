//! Review tools are scoped by the authenticated session, never a supplied stream.
use serde::Deserialize;
use serde_json::Value;

use crate::Core;
use crate::actions::{Action, Actor};
use crate::error::CoreError;
use crate::ids::{ReviewCommentId, SessionId, StreamId};
use crate::review_comments::{CommentSeverity, CommentSide};

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ListReviewComments {},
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
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    let action = match request {
        Request::ReadReviewDiff { comparison, path } => {
            return Ok(serde_json::to_value(core.read_review_diff(
                session_id,
                comparison,
                path.as_deref(),
            )?)?);
        }
        Request::ListReviewComments {} => {
            return Ok(serde_json::to_value(
                crate::review_comments::stream_comments(&*core.lock()?, stream_id)?,
            )?);
        }
        Request::AddReviewComment {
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
        Request::UpdateReviewComment {
            comment_id,
            status: Some(status),
            reply,
        } => Action::UpdateReviewComment {
            comment_id,
            status,
            reply,
        },
        Request::UpdateReviewComment {
            comment_id,
            status: None,
            reply,
        } => Action::ReplyToReviewComment {
            comment_id,
            body: reply.ok_or_else(|| CoreError::invalid("Write a reply or set a status."))?,
        },
        Request::ReportReviewCoverage { paths, complete } => Action::ReportReviewCoverage {
            session_id,
            paths,
            complete,
        },
    };
    Ok(serde_json::to_value(
        core.dispatch(Actor::Agent { session_id }, action)?,
    )?)
}
