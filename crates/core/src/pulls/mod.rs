//! Pull requests: artifacts of a stream. Facts come from GitHub as snapshots;
//! differences between snapshots are recorded as events.

mod actions;
pub(crate) mod agent_review;
mod avatars;
mod comment_images;
mod draft;
mod order;
pub(crate) mod parse;
mod schedule;
pub(crate) mod store;

use std::collections::BTreeMap;

pub(crate) use avatars::AvatarCache;
pub(crate) use comment_images::CommentImageCache;
pub(crate) use order::ObservationOrder;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{RepoRef, text_enum};
use crate::error::CoreError;
use crate::ids::{PullRequestId, StreamId};
use crate::time::Timestamp;

/// How long to wait for GitHub to report a push. After that the branch may
/// have been reset before GitHub was asked, so what it reports is believed.
pub(crate) const PUSH_REPORT_LIMIT_MILLIS: i64 = 10 * 60_000;

/// A push to a pull request that GitHub doesn't report yet.
#[derive(Debug, Clone)]
pub(crate) struct PushedHead {
    /// The head GitHub last reported, and any pushed after it before `pushed`.
    pub(crate) superseded: Vec<String>,
    pub(crate) pushed: String,
    pub(crate) pushed_at: Timestamp,
}

impl PushedHead {
    /// GitHub reporting `reported` means it hasn't caught up with this push.
    pub(crate) fn supersedes(&self, reported: &str) -> bool {
        self.superseded.iter().any(|head| head == reported)
    }

    /// Whether to keep waiting while GitHub reports `reported`.
    pub(crate) fn awaited(&self, reported: &str, now: Timestamp) -> bool {
        self.supersedes(reported) && now < self.pushed_at.plus_millis(PUSH_REPORT_LIMIT_MILLIS)
    }
}

pub use actions::SyncReport;
pub(crate) use actions::SyncSchedule;
pub(crate) use draft::{
    PREPARE_PULL_REQUEST_INSTRUCTIONS, prepare_pull_request_schema, pull_request_preparation,
};
pub use draft::{PullRequestDraft, PullRequestPreparation, PullRequestPreparationStatus};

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

/// A recent event from GitHub's pull request timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullRequestTimelineItem {
    #[serde(default)]
    pub kind: TimelineKind,
    /// GitHub's node id, for reviews: their threads point back to it.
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
    pub side: Option<crate::review_comments::CommentSide>,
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

/// The merge methods a repository allows, and the one Merge uses unless you
/// pick another: the last one picked there, or else the first allowed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MergeMethods {
    pub allowed: Vec<MergeMethod>,
    pub preferred: Option<MergeMethod>,
    /// Whether the repository allows auto-merge, which Merge when ready uses.
    pub auto_merge: bool,
}

impl MergeMethods {
    pub(crate) fn new(settings: MergeSettings, remembered: Option<MergeMethod>) -> Self {
        let MergeSettings {
            methods: allowed,
            auto_merge,
        } = settings;
        let preferred = remembered
            .filter(|method| allowed.contains(method))
            .or_else(|| allowed.first().copied());
        Self {
            allowed,
            preferred,
            auto_merge,
        }
    }
}

/// A repository's merge settings, as GitHub reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeSettings {
    /// The merge methods it allows, in GitHub's order.
    pub methods: Vec<MergeMethod>,
    pub auto_merge: bool,
}

/// A pull request's title and description, as someone wrote them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullRequestText<'a> {
    pub title: &'a str,
    pub body: &'a str,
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
    pub(crate) fn apply_file_exclusions(&mut self, patterns: &[String]) -> Result<(), CoreError> {
        let globs = patterns
            .iter()
            .map(|pattern| {
                glob::Pattern::new(pattern).map_err(|error| CoreError::invalid(error.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if u32::try_from(self.files.len()).ok() == Some(self.changed_files) {
            let included = self
                .files
                .iter()
                .filter(|file| !globs.iter().any(|glob| glob.matches(&file.path)));
            let (additions, deletions) = included.fold((0_u32, 0_u32), |(adds, dels), file| {
                (
                    adds.saturating_add(file.additions),
                    dels.saturating_add(file.deletions),
                )
            });
            self.filtered_additions = Some(additions);
            self.filtered_deletions = Some(deletions);
        }
        Ok(())
    }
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

/// A pull request attached to a stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullRequest {
    pub id: PullRequestId,
    pub stream_id: StreamId,
    pub repo: RepoRef,
    pub snapshot: PullRequestSnapshot,
    pub fetched_at: Timestamp,
    pub created_at: Timestamp,
}

/// Something that changed on a pull request between two snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum PullRequestChange {
    Merged,
    MergeQueueRejected {
        reason: String,
    },
    Closed,
    Reopened,
    ReadyForReview,
    ConvertedToDraft,
    ReviewRequested {
        from: String,
    },
    /// A new direct request targeting the signed-in viewer.
    ViewerReviewRequested,
    ViewerMentioned,
    /// A submitted review, new review comment, or changed requested review.
    ReviewUpdated,
    Approved {
        by: String,
    },
    ChangesRequested {
        by: String,
    },
    ChecksFailed {
        checks: Vec<String>,
    },
    ChecksPassed,
    /// Checks finished without changing the aggregate result.
    ChecksSettled,
    ConflictsAppeared,
    ConflictsResolved,
    /// New commits on the branch.
    Pushed,
    /// Comments or other activity not listed above.
    Updated,
}

fn added<'a>(before: &'a [String], after: &'a [String]) -> impl Iterator<Item = &'a String> {
    after.iter().filter(|name| !before.contains(name))
}

fn merge_queue_rejection_reason(item: &PullRequestTimelineItem) -> Option<&str> {
    // A person can dequeue a PR manually. Stack invalidation rebuilds a queue group.
    (item.kind == TimelineKind::RemovedFromMergeQueue
        && item.actor_is_bot
        && item.actor.as_deref() == Some("github-merge-queue"))
    .then_some(item.merge_queue_removal_reason.as_deref())
    .flatten()
    .filter(|reason| !matches!(*reason, "merged" | "stack_invalidated"))
}

fn merge_queue_rejection(
    before: &PullRequestSnapshot,
    after: &PullRequestSnapshot,
) -> Option<PullRequestChange> {
    if after.state != PullRequestState::Open {
        return None;
    }
    let reason = after
        .timeline
        .iter()
        .rev()
        .filter(|removal| !before.timeline.iter().any(|item| item.id == removal.id))
        .find_map(merge_queue_rejection_reason)?;
    Some(PullRequestChange::MergeQueueRejected {
        reason: reason.to_owned(),
    })
}

/// What changed from `before` to `after`, in a stable order.
pub fn diff(before: &PullRequestSnapshot, after: &PullRequestSnapshot) -> Vec<PullRequestChange> {
    use PullRequestChange as C;
    let mut changes = Vec::new();
    match (before.state, after.state) {
        (PullRequestState::Open | PullRequestState::Closed, PullRequestState::Merged) => {
            changes.push(C::Merged);
        }
        (PullRequestState::Open, PullRequestState::Closed) => changes.push(C::Closed),
        (PullRequestState::Closed, PullRequestState::Open) => changes.push(C::Reopened),
        _ => {}
    }
    changes.extend(merge_queue_rejection(before, after));
    match (before.is_draft, after.is_draft) {
        (true, false) => changes.push(C::ReadyForReview),
        (false, true) => changes.push(C::ConvertedToDraft),
        _ => {}
    }
    if !before.viewer_mentioned && after.viewer_mentioned {
        changes.push(C::ViewerMentioned);
    }
    if !before.review_requested_from_viewer && after.review_requested_from_viewer {
        changes.push(C::ViewerReviewRequested);
    }
    changes.extend(
        added(&before.review_requested_from, &after.review_requested_from)
            .map(|from| C::ReviewRequested { from: from.clone() }),
    );
    changes.extend(
        added(&before.approved_by, &after.approved_by).map(|by| C::Approved { by: by.clone() }),
    );
    changes.extend(
        added(&before.changes_requested_by, &after.changes_requested_by)
            .map(|by| C::ChangesRequested { by: by.clone() }),
    );
    match (before.checks.state, after.checks.state) {
        (previous, ChecksState::Failing) if previous != ChecksState::Failing => {
            changes.push(C::ChecksFailed {
                checks: after.checks.failing.clone(),
            });
        }
        (previous, ChecksState::Passing) if previous != ChecksState::Passing => {
            changes.push(C::ChecksPassed);
        }
        _ => {}
    }
    if after.checks.state != ChecksState::Pending
        && !after
            .checks
            .runs
            .iter()
            .any(|run| run.state == ChecksState::Pending)
        && !changes
            .iter()
            .any(|change| matches!(change, C::ChecksFailed { .. } | C::ChecksPassed))
        && after.checks.runs.iter().any(|run| {
            matches!(run.state, ChecksState::Passing | ChecksState::Failing)
                && !before.checks.runs.contains(run)
        })
    {
        changes.push(C::ChecksSettled);
    }
    match (before.mergeable, after.mergeable) {
        (previous, Mergeability::Conflicting) if previous != Mergeability::Conflicting => {
            changes.push(C::ConflictsAppeared);
        }
        (Mergeability::Conflicting, Mergeability::Mergeable) => changes.push(C::ConflictsResolved),
        _ => {}
    }
    if !before.head_sha.is_empty() && before.head_sha != after.head_sha {
        changes.push(C::Pushed);
    }
    if review_changed(before, after) {
        changes.push(C::ReviewUpdated);
    }
    if changes.is_empty()
        && before.updated_at != after.updated_at
        && !only_base_moved(before, after)
    {
        changes.push(C::Updated);
    }
    changes
}

fn review_changed(before: &PullRequestSnapshot, after: &PullRequestSnapshot) -> bool {
    before.commented_by != after.commented_by
        || before.changes_requested_at != after.changes_requested_at
        || before.review_requested_from_viewer != after.review_requested_from_viewer
        || (after.review_requested_from_viewer
            && (before.head_sha != after.head_sha || before.base_branch != after.base_branch))
        || after.review_threads.iter().any(|thread| {
            !before.review_threads.iter().any(|old| {
                old.id == thread.id
                    && old.created_at == thread.created_at
                    && old.comments >= thread.comments
            })
        })
        || (after.review_threads_complete
            && before
                .review_threads
                .iter()
                .filter_map(|thread| thread.id.as_ref())
                .any(|id| {
                    !after
                        .review_threads
                        .iter()
                        .any(|thread| thread.id.as_ref() == Some(id))
                }))
        || after.timeline.iter().any(|item| {
            item.is_review
                && !before
                    .timeline
                    .iter()
                    .any(|old| old.url == item.url && old.occurred_at == item.occurred_at)
        })
}

/// Whether the only differences are ones GitHub makes when the base branch
/// moves or checks/settings churn without settling: it bumps the update time,
/// recomputes mergeability, diff stats, and thread outdatedness, or retargets a
/// stacked PR's base branch. Nobody did anything on the pull request itself, so
/// it isn't activity.
fn only_base_moved(before: &PullRequestSnapshot, after: &PullRequestSnapshot) -> bool {
    let mut after = after.clone();
    after.updated_at.clone_from(&before.updated_at);
    after.mergeable = before.mergeable;
    after.merge_state.clone_from(&before.merge_state);
    after.base_branch.clone_from(&before.base_branch);
    after.additions = before.additions;
    after.deletions = before.deletions;
    after.changed_files = before.changed_files;
    after.files.clone_from(&before.files);
    after.filtered_additions = before.filtered_additions;
    after.filtered_deletions = before.filtered_deletions;
    after.merge_queue_enabled = before.merge_queue_enabled;
    // ChecksFailed, ChecksPassed, and ChecksSettled are handled above;
    // non-settling check changes (e.g. a check starting pending) aren't activity.
    after.checks.clone_from(&before.checks);
    if after.review_threads.len() == before.review_threads.len() {
        for (after_thread, before_thread) in
            after.review_threads.iter_mut().zip(&before.review_threads)
        {
            if after_thread.id == before_thread.id {
                after_thread.outdated = before_thread.outdated;
                after_thread.diff_hunk.clone_from(&before_thread.diff_hunk);
            }
        }
    }
    // Mentions are found by search, not the fetch; once seen they stay.
    after.viewer_mentioned |= before.viewer_mentioned;
    after == *before
}
