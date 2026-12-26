//! GitHub-facing pull request data types shared between tools and core.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{CommentSide, MergeMethod, text_enum};

text_enum!(
    PullRequestState {
        Open => "open",
        Merged => "merged",
        Closed => "closed",
    }
);

text_enum!(
    ReviewDecision {
        Approved => "approved",
        ChangesRequested => "changes_requested",
        ReviewRequired => "review_required",
    }
);

text_enum!(
    /// A person's latest review on a pull request.
    ReviewState {
        Approved => "approved",
        ChangesRequested => "changes_requested",
        Commented => "commented",
    }
);

text_enum!(
    Mergeability {
        Mergeable => "mergeable",
        Conflicting => "conflicting",
        Unknown => "unknown",
    }
);

text_enum!(
    /// The overall state of a pull request's checks.
    ChecksState {
        /// No checks reported.
        None => "none",
        Pending => "pending",
        Failing => "failing",
        Passing => "passing",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChecksSummary {
    pub state: ChecksState,
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
    /// Names of failing checks, for display.
    pub failing: Vec<String>,
    /// Each check once, by name, with where to see it run.
    #[serde(default)]
    pub runs: Vec<CheckRun>,
}

/// One check on a pull request's head commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheckRun {
    pub name: String,
    pub state: ChecksState,
    /// The run's page (a CI job, a deployment preview), when GitHub gives one.
    pub url: Option<String>,
}

text_enum!(
    /// What a timeline item is, so it can be drawn like GitHub draws it.
    #[derive(Default)]
    TimelineKind {
        Comment => "comment",
        Review => "review",
        Commit => "commit",
        Merged => "merged",
        RemovedFromMergeQueue => "removed_from_merge_queue",
        Closed => "closed",
        Reopened => "reopened",
        ReadyForReview => "ready_for_review",
        ConvertedToDraft => "converted_to_draft",
        ReviewRequested => "review_requested",
        Deployed => "deployed",
        /// Recorded before kinds were kept.
        #[default]
        Other => "other",
    }
);

/// Whether the signed-in user may edit a description or comment on GitHub,
/// as GitHub reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditAccess {
    pub allowed: bool,
    /// Why not, in plain words, when GitHub says.
    pub reason: Option<String>,
}

impl EditAccess {
    /// From GitHub's `viewerCanUpdate` and `viewerCannotUpdateReasons`.
    pub fn from_github(allowed: bool, reasons: &[&str]) -> Self {
        let reason = (!allowed).then(|| {
            reasons
                .first()
                .map_or("GitHub doesn't let you edit it.", |reason| match *reason {
                    "ARCHIVED" => "The repository is archived.",
                    "INSUFFICIENT_ACCESS" => "You need write access to the repository to edit it.",
                    "LOCKED" => "The conversation is locked.",
                    "LOGIN_REQUIRED" => "Sign in to GitHub to edit it.",
                    "MAINTENANCE" => "GitHub is down for maintenance.",
                    "VERIFIED_EMAIL_REQUIRED" => "Verify your email address on GitHub to edit it.",
                    _ => "GitHub doesn't let you edit it.",
                })
                .to_owned()
        });
        Self { allowed, reason }
    }
}

/// A recent event from GitHub's pull request timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullRequestTimelineItem {
    #[serde(default)]
    pub kind: TimelineKind,
    /// GitHub's node id, for comments and reviews (review threads point back to it).
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub is_review: bool,
    pub text: String,
    pub occurred_at: String,
    pub url: Option<String>,
    /// Who did it: a login, or a commit author's name.
    #[serde(default)]
    pub actor: Option<String>,
    /// The actor is an app, such as a deploy or review bot.
    #[serde(default)]
    pub actor_is_bot: bool,
    /// A comment's or review's text, as Markdown.
    #[serde(default)]
    pub body: String,
    /// When a comment was last edited, as reported.
    #[serde(default)]
    pub edited_at: Option<String>,
    #[serde(default)]
    pub review_state: Option<ReviewState>,
    /// A commit's short sha, or the merge commit's.
    #[serde(default)]
    pub sha: Option<String>,
    /// Where a deployment went.
    #[serde(default)]
    pub environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub merge_queue_removal_reason: Option<String>,
    /// For a comment or review: whether the signed-in user wrote it. Unknown
    /// in snapshots recorded before it was fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub viewer_did_author: Option<bool>,
    /// Whether the signed-in user can edit its text on GitHub. Unknown in
    /// snapshots recorded before it was fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub viewer_edit: Option<EditAccess>,
}

text_enum!(
    DeploymentState {
        Building => "building",
        Active => "active",
        Failed => "failed",
        /// Replaced by a newer deployment, or taken down.
        Inactive => "inactive",
    }
);

/// A GitHub deployment of one of the pull request's latest commits, from any app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Deployment {
    pub environment: String,
    pub state: DeploymentState,
    pub url: Option<String>,
    /// The commit deployed.
    pub sha: String,
    pub creator: Option<String>,
    /// When its state last changed, as reported.
    pub updated_at: String,
}

/// One comment inside a GitHub pull request review thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewThreadComment {
    pub id: String,
    pub author: Option<String>,
    #[serde(default)]
    pub author_is_bot: bool,
    pub body: String,
    pub url: Option<String>,
    /// When it was written, as reported (ISO 8601).
    pub created_at: String,
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Whether the signed-in user wrote it. Unknown in snapshots recorded
    /// before it was fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub viewer_did_author: Option<bool>,
    /// Whether the signed-in user can edit its text on GitHub. Unknown in
    /// snapshots recorded before it was fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub viewer_edit: Option<EditAccess>,
}

/// A review thread on a pull request: an inline comment and its replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReviewThread {
    /// GitHub's node id, to resolve it with.
    #[serde(default)]
    pub id: Option<String>,
    pub resolved: bool,
    /// The code it's on has changed since.
    pub outdated: bool,
    pub path: Option<String>,
    pub line: Option<u32>,
    /// Which side of the diff the comment is on (`old` for LEFT, `new` for RIGHT).
    #[serde(default)]
    pub side: Option<CommentSide>,
    /// Who started it, and what they said.
    pub author: Option<String>,
    pub body: String,
    pub url: Option<String>,
    /// When it was started, as reported (ISO 8601).
    pub created_at: String,
    /// How many comments it has, replies included.
    pub comments: u32,
    /// Every submitted comment in this thread, oldest first.
    #[serde(default)]
    pub thread_comments: Vec<ReviewThreadComment>,
    /// Every page of `thread_comments` was fetched, so a comment missing
    /// from it was deleted on GitHub.
    #[serde(default)]
    pub comments_complete: bool,
    /// The review it was posted with, by GitHub node id.
    #[serde(default)]
    pub review_id: Option<String>,
    /// The last three lines of the diff it's on, ending at its line.
    #[serde(default)]
    pub diff_hunk: String,
}

/// A repository's merge settings, as GitHub reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSettings {
    /// The merge methods it allows, in GitHub's order.
    pub methods: Vec<MergeMethod>,
    pub auto_merge: bool,
}

/// An owned pull request title and description, as fetched from GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedPullRequestText {
    pub title: String,
    pub body: String,
}

/// A pull request found for a branch, with its current state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FoundPullRequest {
    pub number: u32,
    pub state: PullRequestState,
}

/// Minimal state of one review thread returned by a lightweight pull request probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeThreadState {
    pub id: String,
    pub resolved: bool,
    pub outdated: bool,
    pub comments: u32,
}

/// Lightweight facts for an open pull request used to decide whether a full
/// fetch is needed or the stored snapshot can be patched in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors independent yes/no facts GitHub reports; not a state machine"
)]
pub struct PullRequestProbe {
    pub updated_at: String,
    pub state: PullRequestState,
    pub is_draft: bool,
    pub head_sha: String,
    pub base_branch: String,
    pub mergeable: Mergeability,
    pub merge_state: String,
    pub in_merge_queue: bool,
    pub merge_queue_enabled: bool,
    pub review_decision: Option<ReviewDecision>,
    pub auto_merge: bool,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: u32,
    pub review_requested_from: Vec<String>,
    pub review_requested_from_bots: Vec<String>,
    pub review_requested_from_viewer: bool,
    pub checks: ChecksSummary,
    pub review_threads_total_count: u32,
    pub review_threads: Vec<ProbeThreadState>,
    pub last_queue_removal_id: Option<String>,
    pub deployments: Vec<Deployment>,
}

/// What MergeTray knows about a pull request, as fetched. Contains no fetch
/// time, so two snapshots are equal exactly when nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors independent yes/no facts GitHub reports; not a state machine"
)]
pub struct PullRequestSnapshot {
    pub number: u32,
    pub title: String,
    /// The description, as Markdown. Empty in snapshots recorded before it was fetched.
    #[serde(default)]
    pub body: String,
    pub url: String,
    pub state: PullRequestState,
    pub is_draft: bool,
    pub head_branch: String,
    /// The head commit. Empty in snapshots recorded before it was fetched.
    #[serde(default)]
    pub head_sha: String,
    pub base_branch: String,
    pub author: Option<String>,
    /// Whether the signed-in GitHub user opened it.
    pub viewer_is_author: bool,
    /// Whether the signed-in user can edit its description on GitHub. Unknown in
    /// snapshots recorded before it was fetched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub viewer_edit: Option<EditAccess>,
    /// Direct mention found by GitHub search; once observed, stays true.
    #[serde(default)]
    pub viewer_mentioned: bool,
    /// Whether review is requested directly from the signed-in GitHub user.
    /// Team requests are displayed but do not create personal involvement.
    pub review_requested_from_viewer: bool,
    /// The signed-in user's latest review, if they reviewed it.
    #[serde(default)]
    pub viewer_review: Option<ReviewState>,
    /// The commit that review was made on; new commits since then mean the
    /// review is out of date.
    #[serde(default)]
    pub viewer_reviewed_commit: Option<String>,
    pub review_decision: Option<ReviewDecision>,
    pub approved_by: Vec<String>,
    /// Authors of submitted COMMENTED reviews other than the viewer, including apps.
    #[serde(default)]
    pub commented_by: Vec<String>,
    /// For each reviewer still requesting changes, the commit their request
    /// was made on. GitHub keeps asking for changes until they review again,
    /// so this tells a pushed fix from an unaddressed request.
    #[serde(default)]
    pub changes_requested_on: Vec<String>,
    /// Submission times of the outstanding change requests, as reported by GitHub.
    #[serde(default)]
    pub changes_requested_at: Vec<String>,
    pub changes_requested_by: Vec<String>,
    pub review_requested_from: Vec<String>,
    /// Those of `review_requested_from` that are apps (such as code review
    /// agents), not people.
    #[serde(default)]
    pub review_requested_from_bots: Vec<String>,
    /// Reviewers that are apps (such as code review bots), not people.
    #[serde(default)]
    pub bot_reviewers: Vec<String>,
    /// Review threads nobody has resolved yet.
    #[serde(default)]
    pub unresolved_threads: u32,
    /// Every review thread, in GitHub's order. Empty in older snapshots.
    #[serde(default)]
    pub review_threads: Vec<ReviewThread>,
    /// Whether the fetch reached the last page of review threads.
    #[serde(default)]
    #[ts(skip)]
    pub review_threads_complete: bool,
    pub checks: ChecksSummary,
    pub mergeable: Mergeability,
    /// GitHub's merge state, such as `clean`, `blocked`, or `behind`.
    pub merge_state: String,
    pub auto_merge: bool,
    #[serde(default)]
    pub in_merge_queue: bool,
    /// Whether the pull request's base branch has a merge queue enabled.
    #[serde(default)]
    pub merge_queue_enabled: bool,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: u32,
    #[serde(default)]
    pub files: Vec<PullRequestFile>,
    /// Counts after the repository's file exclusions, when every changed file was fetched.
    #[serde(default)]
    pub filtered_additions: Option<u32>,
    #[serde(default)]
    pub filtered_deletions: Option<u32>,
    /// GitHub's own timestamps, as reported (ISO 8601).
    pub updated_at: String,
    pub merged_at: Option<String>,
    pub closed_at: Option<String>,
    #[serde(default)]
    pub timeline: Vec<PullRequestTimelineItem>,
    /// Deployments of the latest commits, newest commit first.
    #[serde(default)]
    pub deployments: Vec<Deployment>,
    /// Avatar addresses of the people and apps it mentions, by login, as
    /// GitHub reported them. Fetch one with `Core::pull_request_avatar`.
    #[serde(default)]
    pub avatars: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullRequestFile {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
}

/// An open pull request as a repository listing shows it: enough to find new
/// ones and notice changes cheaply. Checks aren't included; listing them for a
/// busy repository is too much for one GitHub request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedPullRequest {
    pub number: u32,
    pub head_branch: String,
    pub head_sha: String,
    pub base_branch: String,
    pub is_draft: bool,
    /// GitHub's last-updated time, which moves with pushes, reviews, and comments.
    pub updated_at: String,
}

impl ListedPullRequest {
    /// Whether a recorded snapshot already reflects everything this listing shows.
    pub fn matches(&self, snapshot: &PullRequestSnapshot) -> bool {
        snapshot.state == PullRequestState::Open
            && snapshot.head_sha == self.head_sha
            && snapshot.updated_at == self.updated_at
            && snapshot.is_draft == self.is_draft
    }
}

/// The signed-in GitHub user, for deciding what's theirs and what's asked of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Viewer {
    pub login: String,
}

impl PullRequestSnapshot {
    /// Whether the signed-in user wrote it. Their own pull requests ask for
    /// fixes and merging; others' ask only for reviews.
    pub const fn is_yours(&self) -> bool {
        self.viewer_is_author
    }

    /// Whether a person (not a bot) approved it, or GitHub's review rules say it's approved.
    pub fn approved_by_a_person(&self) -> bool {
        self.review_decision == Some(ReviewDecision::Approved)
            || self.approved_by.iter().any(|login| {
                !self
                    .bot_reviewers
                    .iter()
                    .any(|bot| bot.eq_ignore_ascii_case(login))
            })
    }

    /// A person (or a team) is still asked to review it. Requested reviewers
    /// are classified by GitHub's request actor type, independently of
    /// authors of previous reviews. GitHub drops a request once that reviewer
    /// (or a member of that team) reviews, so while one is open, earlier
    /// approvals, the agent's, and GitHub's eligibility don't settle it: your
    /// pull request waits on them.
    pub fn review_requested_from_a_person(&self) -> bool {
        self.review_requested_from.iter().any(|login| {
            !self
                .review_requested_from_bots
                .iter()
                .any(|bot| bot.eq_ignore_ascii_case(login))
        })
    }

    /// A person has taken the review over. On your pull request, someone else is
    /// asked to review or has reviewed. On someone else's, you approved or
    /// requested changes; your comments don't count, since agent reviews post as you.
    pub fn human_review_in_progress(&self) -> bool {
        if !self.is_yours() {
            return matches!(
                self.viewer_review,
                Some(ReviewState::Approved | ReviewState::ChangesRequested)
            );
        }
        self.review_requested_from_a_person()
            || self.approved_by_a_person()
            || self
                .changes_requested_by
                .iter()
                .chain(&self.commented_by)
                .any(|login| {
                    !self
                        .bot_reviewers
                        .iter()
                        .any(|bot| bot.eq_ignore_ascii_case(login))
                })
    }

    /// Commits were pushed after every outstanding change request: it's the
    /// reviewers' turn, not the author's.
    pub fn pushed_since_changes_requested(&self) -> bool {
        !self.head_sha.is_empty()
            && !self.changes_requested_on.is_empty()
            && self.changes_requested_on.len() == self.changes_requested_by.len()
            && self
                .changes_requested_on
                .iter()
                .all(|commit| *commit != self.head_sha)
    }

    /// The signed-in user asked for changes and commits arrived since.
    pub fn changed_since_your_review(&self) -> bool {
        self.viewer_review == Some(ReviewState::ChangesRequested)
            && !self.head_sha.is_empty()
            && self
                .viewer_reviewed_commit
                .as_deref()
                .is_some_and(|commit| commit != self.head_sha)
    }

    /// If the pull request is open, out of draft, not currently queued or set
    /// to auto-merge, and the most recent commit or merge-queue removal on its
    /// timeline is a bot rejection, returns that timeline item.
    pub fn merge_queue_rejection(&self) -> Option<&PullRequestTimelineItem> {
        if self.state != PullRequestState::Open
            || self.in_merge_queue
            || self.auto_merge
            || self.is_draft
        {
            return None;
        }
        for item in self.timeline.iter().rev() {
            match item.kind {
                TimelineKind::Commit => return None,
                TimelineKind::RemovedFromMergeQueue => {
                    return merge_queue_rejection_reason(item).map(|_| item);
                }
                TimelineKind::Comment
                | TimelineKind::Review
                | TimelineKind::Merged
                | TimelineKind::Closed
                | TimelineKind::Reopened
                | TimelineKind::ReadyForReview
                | TimelineKind::ConvertedToDraft
                | TimelineKind::ReviewRequested
                | TimelineKind::Deployed
                | TimelineKind::Other => {}
            }
        }
        None
    }
}

pub fn merge_queue_rejection_reason(item: &PullRequestTimelineItem) -> Option<&str> {
    // A person can dequeue a PR manually. Stack invalidation rebuilds a queue group.
    (item.kind == TimelineKind::RemovedFromMergeQueue
        && item.actor_is_bot
        && item.actor.as_deref() == Some("github-merge-queue"))
    .then_some(item.merge_queue_removal_reason.as_deref())
    .flatten()
    .filter(|reason| !matches!(*reason, "merged" | "stack_invalidated"))
}
