//! Error types: [`CoreError`] inside the core, [`ApiError`] across the UI boundary.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::{RepositoryId, StreamId};
use crate::tools::github::SourceError;
use crate::tools::process::ToolError;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("This update version can't be found. Please wait and check for updates again.")]
    UpdateDownloadNotFound,
    #[error("{0}")]
    Invalid(String),
    #[error("Ask a person to {0}.")]
    WorkflowApprovalRequired(&'static str),
    #[error("Ask a person to approve copying this image from outside the worktree.")]
    ContextImageApprovalRequired,
    #[error("{what} {id} does not exist")]
    NotFound { what: &'static str, id: String },
    #[error("{message}")]
    Conflict {
        message: String,
        stream_id: Option<StreamId>,
        repository_id: Option<RepositoryId>,
    },
    #[error(transparent)]
    Tool(#[from] ToolError),
    #[error(transparent)]
    Source(#[from] SourceError),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("could not encode data: {0}")]
    Json(#[from] serde_json::Error),
    #[error("file system error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal state lock was poisoned by an earlier failure")]
    LockPoisoned,
    #[error("terminal error: {0}")]
    Terminal(String),
    #[error(transparent)]
    Codex(#[from] crate::codex::rpc::RpcError),
    #[error(transparent)]
    Claude(#[from] crate::claude::process::ClaudeError),
    #[error(transparent)]
    Pi(#[from] crate::pi::process::PiError),
    #[error(transparent)]
    Antigravity(#[from] crate::sessions::antigravity::AntigravityError),
}

impl CoreError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub(crate) fn not_found(what: &'static str, id: &impl std::fmt::Display) -> Self {
        Self::NotFound {
            what,
            id: id.to_string(),
        }
    }
}

impl From<crate::domain::NoGithubRemoteError> for CoreError {
    fn from(error: crate::domain::NoGithubRemoteError) -> Self {
        Self::Invalid(error.to_string())
    }
}

impl From<crate::codex::CodexError> for CoreError {
    fn from(error: crate::codex::CodexError) -> Self {
        match error {
            crate::codex::CodexError::Rpc(rpc) => Self::Codex(rpc),
            crate::codex::CodexError::Tool(tool) => Self::Tool(tool),
            crate::codex::CodexError::LockPoisoned => Self::LockPoisoned,
        }
    }
}

impl From<crate::claude::ClaudeProtocolError> for CoreError {
    fn from(error: crate::claude::ClaudeProtocolError) -> Self {
        Self::Invalid(error.0)
    }
}

impl From<crate::pi::PiProtocolError> for CoreError {
    fn from(error: crate::pi::PiProtocolError) -> Self {
        match error {
            crate::pi::PiProtocolError::Invalid(message) => Self::Invalid(message),
            crate::pi::PiProtocolError::Io(error) => Self::Io(error),
            crate::pi::PiProtocolError::Json(error) => Self::Json(error),
        }
    }
}

/// Broad category of an [`ApiError`], for the interface to choose a presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ApiErrorKind {
    Invalid,
    NotFound,
    Conflict,
    Tool,
    Source,
    Internal,
}

/// An error as the interface receives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApiError {
    pub kind: ApiErrorKind,
    pub message: String,
    /// Raw diagnostic output (for example `gh` stderr), shown on request.
    pub detail: Option<String>,
    pub existing_stream_id: Option<StreamId>,
    pub existing_repository_id: Option<RepositoryId>,
}

impl ApiError {
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            kind: ApiErrorKind::Internal,
            message: message.into(),
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        }
    }
}

impl From<CoreError> for ApiError {
    fn from(error: CoreError) -> Self {
        let message = error.to_string();
        let base = move |kind| Self {
            kind,
            message,
            detail: None,
            existing_stream_id: None,
            existing_repository_id: None,
        };
        match error {
            CoreError::Invalid(_)
            | CoreError::WorkflowApprovalRequired(_)
            | CoreError::ContextImageApprovalRequired
            | CoreError::UpdateDownloadNotFound => base(ApiErrorKind::Invalid),
            CoreError::NotFound { .. } => base(ApiErrorKind::NotFound),
            CoreError::Conflict {
                stream_id,
                repository_id,
                ..
            } => Self {
                existing_stream_id: stream_id,
                existing_repository_id: repository_id,
                ..base(ApiErrorKind::Conflict)
            },
            CoreError::Tool(_)
            | CoreError::Codex(_)
            | CoreError::Claude(_)
            | CoreError::Pi(_)
            | CoreError::Antigravity(_) => base(ApiErrorKind::Tool),
            CoreError::Source(source) => Self {
                detail: source.detail(),
                ..base(ApiErrorKind::Source)
            },
            CoreError::Database(_)
            | CoreError::Json(_)
            | CoreError::Io(_)
            | CoreError::LockPoisoned
            | CoreError::Terminal(_) => base(ApiErrorKind::Internal),
        }
    }
}
