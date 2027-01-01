//! Domain types shared by actions, queries, and persistence.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ids::{DeviceId, EnvironmentId, LinkId, RepositoryId, SessionId, StreamId, TerminalId};
use crate::time::Timestamp;

pub const UNTITLED_STREAM: &str = "Untitled stream";

/// Declares a fieldless enum stored as text in SQLite and serialized as the same text.
#[macro_export]
macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize, ::ts_rs::TS)]
        #[ts(export)]
        pub enum $name {
            $($(#[$variant_meta])* #[serde(rename = $text)] $variant),+
        }

        impl $name {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ::rusqlite::types::ToSql for $name {
            fn to_sql(&self, assign: ::rusqlite::types::Assign<'_>) -> ::rusqlite::Result<()> {
                assign.assign_transient_text(self.as_str())
            }
        }

        impl ::rusqlite::types::FromSql for $name {
            fn column_result(value: ::rusqlite::types::ValueRef<'_>) -> ::rusqlite::types::FromSqlResult<Self> {
                let text = value.as_str()?;
                Self::parse(text).ok_or_else(|| {
                    ::rusqlite::types::FromSqlError::Other(format!("invalid {}: {text}", stringify!($name)).into())
                })
            }
        }
    };
}
pub use crate::text_enum;

text_enum!(
    /// Who invoked an action.
    ActorKind {
        Human => "human",
        Hook => "hook",
        Sync => "sync",
        /// MergeTray's automation runner, doing what an enabled automation says.
        Automation => "automation",
        /// A coding session asking MergeTray to act on its stream tree.
        Agent => "agent",
        /// A delivery to a trigger from outside, through a source that
        /// presents a secret (HTTP, a link or command).
        External => "external",
        /// A source MergeTray polls (GitHub), delivering a new item to its
        /// trigger.
        Source => "source",
    }
);

text_enum!(
    /// The side of the diff a comment is on: removed lines are old, the rest new.
    CommentSide {
        Old => "old",
        New => "new",
    }
);

/// How GitHub merges a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MergeMethod {
    /// A merge commit.
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    /// In GitHub's order, which is also the order to fall back in.
    pub const ALL: [Self; 3] = [Self::Merge, Self::Squash, Self::Rebase];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Squash => "squash",
            Self::Rebase => "rebase",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|method| method.name() == name)
    }
}

text_enum!(
    /// Whether a stream participates in readiness ordering.
    Attention {
        Active => "active",
        Snoozed => "snoozed",
        Done => "done",
    }
);

text_enum!(
    /// Why a stream sits under its parent. Work is a required part of the
    /// parent's work; a stack link means its PR builds on the parent's PR, a
    /// delivery dependency that doesn't keep the parent's own work open.
    ParentRelation {
        Work => "work",
        Stack => "stack",
    }
);

text_enum!(
    /// What a stream's snooze defers: the stream alone, or its whole branch,
    /// which the streams under it inherit beside any snooze of their own.
    SnoozeScope {
        Stream => "stream",
        Branch => "branch",
    }
);

text_enum!(
    /// Why a stream was closed. Resolved is not necessarily shipped.
    ClosureReason {
        Resolved => "resolved",
        Cancelled => "cancelled",
    }
);

impl ParentRelation {
    const fn work() -> Self {
        Self::Work
    }
}

/// When and by whom a done stream was closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamClosure {
    /// Unknown for streams closed before reasons were recorded.
    pub reason: Option<ClosureReason>,
    pub closed_at: Timestamp,
    pub closed_by: Option<ActorKind>,
}

text_enum!(
    /// How a stream came to exist.
    StreamOrigin {
        User => "user",
        Issue => "issue",
        PullRequestSync => "pull_request_sync",
        /// Started by a run of an automation.
        Automation => "automation",
        /// Singleton hidden system stream backing the workspace-wide Oracle.
        Oracle => "oracle",
    }
);

text_enum!(
    /// What a stream is for. Delivery builds and ships a change; Issue
    /// documents a problem or writes a plan, and its Delivery sub-streams
    /// build it.
    #[derive(Default)]
    StreamKind {
        Issue => "issue",
        #[default]
        Delivery => "delivery",
    }
);

text_enum!(
    /// Whether a link is the stream's origin or merely related.
    LinkRole {
        Origin => "origin",
        Related => "related",
    }
);

/// A GitHub repository, identified by owner and name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, TS)]
#[ts(export)]
pub struct RepoRef {
    pub owner: String,
    pub name: String,
}

impl<'de> Deserialize<'de> for RepoRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct RawRepoRef {
            owner: String,
            name: String,
        }
        let raw = RawRepoRef::deserialize(deserializer)?;
        Self::new(&raw.owner, &raw.name)
            .ok_or_else(|| serde::de::Error::custom("invalid GitHub repository reference"))
    }
}

impl RepoRef {
    /// Validates and builds a repository reference.
    pub fn new(owner: &str, name: &str) -> Option<Self> {
        let valid = |part: &str| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.starts_with('-')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        (valid(owner) && valid(name)).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    /// Case-insensitive key; GitHub treats owner and name case-insensitively.
    pub fn key(&self) -> String {
        format!("{}/{}", self.owner, self.name).to_ascii_lowercase()
    }
}

impl fmt::Display for RepoRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

/// Returned when an operation requires a GitHub remote on a local-only repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoGithubRemoteError;

impl fmt::Display for NoGithubRemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("This local repository has no GitHub remote.")
    }
}

impl std::error::Error for NoGithubRemoteError {}

/// A registered repository: exactly one repository and its local clone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Repository {
    pub id: RepositoryId,
    pub repo: Option<RepoRef>,
    /// The user's existing clone. Registered, never created, by the app.
    pub clone_path: String,
    pub default_branch: String,
    pub created_at: Timestamp,
    pub launch_command: String,
    pub checks_command: String,
    /// Glob patterns for files excluded from repository churn figures.
    #[serde(default)]
    pub excluded_files: Vec<String>,
    /// The merge method last picked for its pull requests.
    #[serde(default)]
    pub merge_method: Option<MergeMethod>,
    /// Why the preview setup found no way to serve it as a web page; empty
    /// until then.
    #[serde(default)]
    pub preview_unavailable: String,
    #[serde(default)]
    pub agent_config_trusted: Option<bool>,
    /// Whether completed local agent reviews are posted to GitHub pull requests.
    #[serde(default)]
    pub post_agent_reviews_to_github: bool,
}

impl Repository {
    pub fn github_repo(&self) -> Result<&RepoRef, NoGithubRemoteError> {
        self.repo.as_ref().ok_or(NoGithubRemoteError)
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.repo {
            Some(repo) => repo.fmt(f),
            None => f.write_str(&self.clone_path),
        }
    }
}

/// A unit of work being pursued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Stream {
    pub id: StreamId,
    /// `None` for a cross-repository parent or a pure idea.
    pub repository_id: Option<RepositoryId>,
    pub parent_id: Option<StreamId>,
    /// Meaningful only with a parent. Missing from records logged earlier.
    #[serde(default = "ParentRelation::work")]
    pub parent_relation: ParentRelation,
    pub title: String,
    pub intent: String,
    pub origin: StreamOrigin,
    pub attention: Attention,
    /// Set while the stream is done. Missing from records logged earlier.
    #[serde(default)]
    pub closure: Option<StreamClosure>,
    pub snoozed_until: Option<Timestamp>,
    /// When it was snoozed; new activity after this wakes it.
    pub snoozed_at: Option<Timestamp>,
    /// Set while snoozed. Missing from records logged earlier.
    #[serde(default)]
    pub snooze_scope: Option<SnoozeScope>,
    /// When it was last explicitly woken; snoozes that began earlier, its own
    /// or inherited, no longer defer it. Missing from records logged earlier.
    #[serde(default)]
    pub woken_at: Option<Timestamp>,
    /// The person's reminder to themselves, until they clear it.
    pub note: Option<StreamNote>,
    /// The person's label for this work, such as Epic or Project. A label
    /// only: unlike `kind`, it changes nothing about how the stream works.
    /// Missing from records logged earlier.
    #[serde(default)]
    pub work_type: Option<String>,
    /// Delivery builds; Issue plans. Missing from records logged earlier,
    /// which were all Delivery.
    #[serde(default)]
    pub kind: StreamKind,
    /// When the stream was pinned to the top of the sidebar, if pinned.
    /// Missing from records logged earlier.
    #[serde(default)]
    pub pinned_at: Option<Timestamp>,
    /// The device that created this stream. `None` for streams created before
    /// device identity was recorded, which belong to the local device.
    #[serde(default)]
    pub device_id: Option<DeviceId>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A short note from the person to themselves, such as why they snoozed a
/// stream. One at a time; cleared when it's no longer needed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamNote {
    pub text: String,
    pub written_at: Timestamp,
}

/// A GitHub issue reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IssueRef {
    pub repo: RepoRef,
    pub number: u32,
}

impl IssueRef {
    /// Stable, case-normalized identifier used to detect already-linked issues.
    pub fn external_id(&self) -> String {
        format!("github:{}#{}", self.repo.key(), self.number)
    }
}

impl fmt::Display for IssueRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.repo, self.number)
    }
}

/// Facts fetched from a GitHub issue, kept verbatim so they stay attributable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IssueSnapshot {
    pub title: String,
    pub body: String,
    pub state: String,
    pub url: String,
    pub author: Option<String>,
    pub labels: Vec<String>,
    /// GitHub's own last-updated time, as reported (ISO 8601).
    pub updated_at: String,
    /// When the issue was opened, as reported (ISO 8601). Missing from
    /// snapshots fetched before it was recorded.
    #[serde(default)]
    pub created_at: Option<String>,
    /// The issue's comments, oldest first. Empty in older snapshots.
    #[serde(default)]
    pub comments: Vec<IssueComment>,
    /// Emoji reactions to the issue itself. Empty in older snapshots.
    #[serde(default)]
    pub reactions: Vec<Reaction>,
    /// When MergeTray fetched these facts.
    pub fetched_at: Timestamp,
}

/// A comment on a GitHub issue, kept verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IssueComment {
    /// GitHub's node id for the comment. Missing from older snapshots.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    pub author: Option<String>,
    pub body: String,
    /// When it was posted, as reported (ISO 8601).
    pub created_at: String,
    /// The signed-in GitHub user wrote it.
    #[serde(default)]
    pub viewer_did_author: bool,
    /// Emoji reactions to it. Empty in older snapshots.
    #[serde(default)]
    pub reactions: Vec<Reaction>,
}

/// One kind of emoji reaction on GitHub and how many people left it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Reaction {
    /// GitHub's name for it, such as `THUMBS_UP`, `HEART`, or `ROCKET`.
    pub content: String,
    pub count: u32,
}

/// What the person has done about one comment on a linked issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommentState {
    pub link_id: LinkId,
    /// GitHub's node id for the comment.
    pub comment_id: String,
    pub viewed_at: Option<Timestamp>,
    pub snoozed: bool,
    /// Snoozed until this time; `None` while snoozed means until a newer comment.
    pub snoozed_until: Option<Timestamp>,
    /// When it was snoozed: comments posted after this wake a snooze until a
    /// newer comment.
    pub snoozed_at: Option<Timestamp>,
    pub done_at: Option<Timestamp>,
}

/// A Linear issue. `id` is Linear's stable id; the `identifier` (like
/// `ENG-123`) changes when the issue moves to another team.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LinearIssueRef {
    pub id: String,
    pub identifier: String,
}

impl LinearIssueRef {
    /// Stable identifier used to detect already-linked issues.
    pub fn external_id(&self) -> String {
        format!("linear:{}", self.id)
    }
}

impl fmt::Display for LinearIssueRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.identifier)
    }
}

/// Facts fetched from a Linear issue, kept verbatim so they stay attributable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LinearIssueSnapshot {
    pub title: String,
    pub description: String,
    /// The workflow state's name, such as "In Progress".
    pub state: String,
    /// Linear's category for the state: `triage`, `backlog`, `unstarted`,
    /// `started`, `completed`, or `canceled`.
    pub state_type: String,
    pub url: String,
    /// The team's name.
    pub team: String,
    pub creator: Option<String>,
    pub assignee: Option<String>,
    pub labels: Vec<String>,
    /// Linear's own last-updated time, as reported (ISO 8601).
    pub updated_at: String,
    /// When MergeTray fetched these facts.
    pub fetched_at: Timestamp,
}

/// An external source linked to a stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum LinkedSource {
    GithubIssue {
        issue: IssueRef,
        snapshot: IssueSnapshot,
    },
    LinearIssue {
        issue: LinearIssueRef,
        snapshot: LinearIssueSnapshot,
    },
}

impl LinkedSource {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::GithubIssue { .. } => "github_issue",
            Self::LinearIssue { .. } => "linear_issue",
        }
    }

    pub fn external_id(&self) -> String {
        match self {
            Self::GithubIssue { issue, .. } => issue.external_id(),
            Self::LinearIssue { issue, .. } => issue.external_id(),
        }
    }

    pub fn url(&self) -> &str {
        match self {
            Self::GithubIssue { snapshot, .. } => &snapshot.url,
            Self::LinearIssue { snapshot, .. } => &snapshot.url,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::GithubIssue { snapshot, .. } => &snapshot.title,
            Self::LinearIssue { snapshot, .. } => &snapshot.title,
        }
    }

    /// The issue's text: a GitHub body or a Linear description.
    pub fn body(&self) -> &str {
        match self {
            Self::GithubIssue { snapshot, .. } => &snapshot.body,
            Self::LinearIssue { snapshot, .. } => &snapshot.description,
        }
    }

    /// The state as the source names it, such as "open" or "In Progress".
    pub fn state(&self) -> &str {
        match self {
            Self::GithubIssue { snapshot, .. } => &snapshot.state,
            Self::LinearIssue { snapshot, .. } => &snapshot.state,
        }
    }

    /// Short human reference, such as `acme/widgets#12` or `ENG-123`.
    pub fn reference(&self) -> String {
        match self {
            Self::GithubIssue { issue, .. } => issue.to_string(),
            Self::LinearIssue { issue, .. } => issue.to_string(),
        }
    }

    pub const fn fetched_at(&self) -> Timestamp {
        match self {
            Self::GithubIssue { snapshot, .. } => snapshot.fetched_at,
            Self::LinearIssue { snapshot, .. } => snapshot.fetched_at,
        }
    }
}

/// A link between a stream and an external source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamLink {
    pub id: LinkId,
    pub stream_id: StreamId,
    pub role: LinkRole,
    pub source: LinkedSource,
    pub created_at: Timestamp,
}

text_enum!(
    /// Whether an environment's worktree is meant to exist.
    EnvironmentState {
        Active => "active",
        Retired => "retired",
    }
);

text_enum!(
    /// Where a stream's files live.
    EnvironmentKind {
        /// A git worktree of its own, in MergeTray's folder, on a branch named for the stream.
        Worktree => "worktree",
        /// The repository's own clone, on whatever branch it has checked out. For
        /// small repositories that don't need a worktree per stream. One stream at a
        /// time.
        LocalCheckout => "local_checkout",
        /// A git worktree made outside MergeTray that already had the stream's
        /// branch checked out (a pull request branch open in another tool, say).
        /// MergeTray works there but never removes it.
        ExistingWorktree => "existing_worktree",
        /// A persistent folder for a stream without a repository.
        Standalone => "standalone",
    }
);

text_enum!(
    /// Why a terminal session ended.
    TerminalEndReason {
        /// The shell exited on its own.
        Exited => "exited",
        /// Someone closed it through the action interface.
        Closed => "closed",
        /// The app quit (or crashed) while it was running.
        AppQuit => "app_quit",
    }
);

/// A stream's working environment: usually one git worktree on a branch named
/// for the stream, or the repository's local checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Environment {
    pub id: EnvironmentId,
    pub stream_id: StreamId,
    pub repository_id: Option<RepositoryId>,
    pub kind: EnvironmentKind,
    pub path: String,
    /// Empty for a standalone folder. Otherwise the stream's branch.
    /// For a local checkout, the branch checked out when
    /// the stream last started work there.
    pub branch: String,
    /// What the branch was created from, such as `origin/main` or a parent stream's branch.
    pub base_ref: String,
    pub base_commit: String,
    pub state: EnvironmentState,
    pub created_at: Timestamp,
    pub retired_at: Option<Timestamp>,
}

/// A terminal session attached to a stream's environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TerminalSession {
    pub id: TerminalId,
    pub stream_id: StreamId,
    pub environment_id: EnvironmentId,
    pub cwd: String,
    /// What runs in it: the shell, or the agent CLI for an agent terminal.
    pub shell: String,
    /// The agent session this terminal runs; `None` for a plain shell.
    pub session_id: Option<SessionId>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub exit_code: Option<i32>,
    pub end_reason: Option<TerminalEndReason>,
}

#[cfg(test)]
mod tests {
    use super::RepoRef;

    #[test]
    fn repo_ref_rejects_dot_segments_leading_dash_and_invalid_deserialized_values() {
        assert!(RepoRef::new("acme", "widgets").is_some());
        assert!(RepoRef::new("acme", ".github").is_some());
        assert!(RepoRef::new("123", "true").is_some());
        for (owner, name) in [
            (".", "widgets"),
            ("..", "widgets"),
            ("acme", "."),
            ("acme", ".."),
            ("-flag", "widgets"),
            ("acme", "-flag"),
            ("", "widgets"),
            ("acme", ""),
            ("acme/sub", "widgets"),
            ("acme", "widgets/sub"),
        ] {
            assert!(
                RepoRef::new(owner, name).is_none(),
                "RepoRef::new({owner:?}, {name:?}) should be rejected"
            );
            let json = serde_json::json!({ "owner": owner, "name": name }).to_string();
            assert!(
                serde_json::from_str::<RepoRef>(&json).is_err(),
                "deserializing {json} should be rejected"
            );
        }
        let valid: RepoRef = serde_json::from_str(r#"{"owner":"acme","name":"widgets"}"#).unwrap();
        assert_eq!(valid, RepoRef::new("acme", "widgets").unwrap());
    }
}
