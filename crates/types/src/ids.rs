//! Strongly typed identifiers. All ids are UUIDv7 so they sort by creation time.

use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[serde(transparent)]
        #[ts(export, type = "string")]
        pub struct $name(Uuid);

        impl $name {
            /// Creates a new, time-ordered identifier.
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            pub fn parse(value: &str) -> Result<Self, uuid::Error> {
                Uuid::parse_str(value).map(Self)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }

        impl ToSql for $name {
            fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
                let mut buf = Uuid::encode_buffer();
                assign.assign_transient_text(self.0.hyphenated().encode_lower(&mut buf))
            }
        }

        impl FromSql for $name {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                let text = value.as_str()?;
                Self::parse(text).map_err(|error| FromSqlError::Other(Box::new(error)))
            }
        }
    };
}

id_type!(
    /// Identifies a MergeTray installation (one device / database).
    DeviceId
);
id_type!(
    /// Identifies a registered repository (one repository).
    RepositoryId
);
id_type!(
    /// Identifies a stream.
    StreamId
);
id_type!(
    /// Identifies a link from a stream to an external source.
    LinkId
);
id_type!(
    /// Identifies one invocation of the action interface.
    ActionId
);
id_type!(
    /// Identifies a recorded event.
    EventId
);
id_type!(
    /// Identifies a stream's working environment (one git worktree).
    EnvironmentId
);
id_type!(
    /// Identifies a terminal session.
    TerminalId
);
id_type!(
    /// Identifies an agent session.
    SessionId
);
id_type!(
    /// Identifies a request from an agent that needs a person's decision.
    ApprovalId
);
id_type!(
    /// Identifies a pull request attached to a stream.
    PullRequestId
);

id_type!(TaskDefinitionId);
id_type!(
    /// Identifies a workflow.
    WorkflowId
);

id_type!(WorkflowRunId);
id_type!(
    /// Identifies a stream's run of its attached workflow.
    StreamRunId
);
id_type!(
    /// Identifies a node that several workflows can use.
    SharedNodeId
);

id_type!(
    /// Identifies a trigger: what an automation runs on when something
    /// happens somewhere else.
    TriggerId
);

id_type!(
    /// Identifies one source of a trigger: a way its events arrive.
    TriggerSourceId
);

id_type!(ReviewCommentId);
id_type!(CodeReviewId);
id_type!(ReviewReplyId);
id_type!(ContextProposalId);
id_type!(ContextCommentId);
id_type!(
    /// Identifies one of a repository's servers: a command that serves a web page.
    ServerId
);
id_type!(
    /// Identifies a sketch: a free design board of a repository's.
    SketchId
);
id_type!(
    /// Identifies a Dingus skin: a look for Dingus a person made or imported.
    DingusSkinId
);
