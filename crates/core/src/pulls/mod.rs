//! Pull requests: artifacts of a stream. Facts come from GitHub as snapshots;
//! differences between snapshots are recorded as events.

mod actions;
pub(crate) mod agent_review;
mod avatars;
mod comment_images;
mod draft;
mod order;
mod schedule;
pub(crate) mod store;
mod tasks;

pub(crate) use crate::tools::github::parse;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::RepoRef;
use crate::error::CoreError;
use crate::ids::{PullRequestId, StreamId};
use crate::time::Timestamp;

/// How long to wait for GitHub to report a push. After that the branch may
/// have been reset before GitHub was asked, so what it reports is believed.
pub(crate) const PUSH_REPORT_LIMIT_MILLIS: i64 = 10 * 60_000;

/// How long after a push to wait for GitHub to queue its checks. After that
/// the push plainly doesn't run any.
pub(crate) const CHECKS_START_LIMIT_MILLIS: i64 = 3 * 60_000;

/// A push to a pull request that GitHub doesn't report yet.
#[derive(Debug, Clone)]
pub(crate) struct PushedHead {
    /// The head GitHub last reported, and any pushed after it before `pushed`.
    pub(crate) superseded: Vec<String>,
    pub(crate) pushed: String,
    pub(crate) pushed_at: Timestamp,
    /// The head it replaced had checks, so this one should get them too.
    pub(crate) expects_checks: bool,
    /// Waits this push holds that ended by then have been announced.
    pub(crate) announced: Timestamp,
}

impl PushedHead {
    /// The push of `pushed` made at `now` while GitHub reported `reported`
    /// with `reported_checks`, after the `earlier` push still remembered.
    /// GitHub may still report any head pushed before it that it hadn't
    /// caught up with. If GitHub reports checks for `reported`, the push
    /// should get them too.
    pub(crate) fn after(
        earlier: Option<Self>,
        reported: String,
        reported_checks: &ChecksSummary,
        pushed: String,
        now: Timestamp,
    ) -> Self {
        let mut expects_checks = has_checks(reported_checks);
        let mut superseded = match earlier {
            Some(earlier) if earlier.awaited(&reported, now) => {
                expects_checks |= earlier.expects_checks;
                let mut heads = earlier.superseded;
                heads.push(earlier.pushed);
                heads
            }
            // Pushed again before the last push's checks were queued.
            Some(earlier) if earlier.awaiting_checks(&reported, reported_checks, now) => {
                expects_checks = true;
                vec![reported]
            }
            _ => vec![reported],
        };
        superseded.retain(|head| *head != pushed);
        Self {
            superseded,
            pushed,
            pushed_at: now,
            expects_checks,
            announced: now,
        }
    }

    /// When the waits this push holds end: for GitHub to report it, and for
    /// its checks to be queued.
    fn deadlines(&self) -> impl Iterator<Item = Timestamp> {
        [
            (!self.superseded.is_empty())
                .then(|| self.pushed_at.plus_millis(PUSH_REPORT_LIMIT_MILLIS)),
            self.expects_checks
                .then(|| self.pushed_at.plus_millis(CHECKS_START_LIMIT_MILLIS)),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether one of its waits ended after the last announcement and by
    /// `now`. Nothing else changes when it does, so views need telling.
    pub(crate) fn wait_ended(&self, now: Timestamp) -> bool {
        self.deadlines()
            .any(|deadline| self.announced < deadline && deadline <= now)
    }

    /// Whether every wait it holds is over, so it can be forgotten.
    pub(crate) fn spent(&self, now: Timestamp) -> bool {
        self.deadlines().all(|deadline| deadline <= now)
    }

    /// GitHub reporting `reported` means it hasn't caught up with this push.
    pub(crate) fn supersedes(&self, reported: &str) -> bool {
        self.superseded.iter().any(|head| head == reported)
    }

    /// Whether to keep waiting while GitHub reports `reported`.
    pub(crate) fn awaited(&self, reported: &str, now: Timestamp) -> bool {
        self.supersedes(reported) && now < self.pushed_at.plus_millis(PUSH_REPORT_LIMIT_MILLIS)
    }

    /// Whether GitHub reports this push (`reported`) but hasn't queued the
    /// checks it should run yet.
    pub(crate) fn awaiting_checks(
        &self,
        reported: &str,
        checks: &ChecksSummary,
        now: Timestamp,
    ) -> bool {
        self.expects_checks
            && reported == self.pushed
            && !has_checks(checks)
            && now < self.pushed_at.plus_millis(CHECKS_START_LIMIT_MILLIS)
    }
}

/// Whether GitHub reports any check for a head.
pub(crate) fn has_checks(checks: &ChecksSummary) -> bool {
    checks.state != ChecksState::None || !checks.runs.is_empty()
}

pub(crate) use avatars::AvatarCache;
pub(crate) use comment_images::CommentImageCache;
pub(crate) use order::ObservationOrder;

pub use crate::domain::MergeMethod;
pub use actions::SyncReport;
pub(crate) use actions::SyncSchedule;
pub(crate) use draft::{
    PREPARE_PULL_REQUEST_INSTRUCTIONS, prepare_pull_request_schema, pull_request_preparation,
};
pub use draft::{PullRequestDraft, PullRequestPreparation, PullRequestPreparationStatus};
pub use mergetray_types::pulls::{
    CheckRun, ChecksState, ChecksSummary, Deployment, DeploymentState, EditAccess,
    FoundPullRequest, ListedPullRequest, MergeSettings, Mergeability, OwnedPullRequestText,
    ProbeThreadState, PullRequestFile, PullRequestProbe, PullRequestSnapshot, PullRequestState,
    PullRequestTimelineItem, ReviewDecision, ReviewState, ReviewThread, ReviewThreadComment,
    TimelineKind, Viewer,
};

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

/// A pull request's title and description, as someone wrote them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullRequestText<'a> {
    pub title: &'a str,
    pub body: &'a str,
}

pub(crate) fn apply_file_exclusions(
    snapshot: &mut PullRequestSnapshot,
    patterns: &[String],
) -> Result<(), CoreError> {
    let globs = patterns
        .iter()
        .map(|pattern| {
            glob::Pattern::new(pattern).map_err(|error| CoreError::invalid(error.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if u32::try_from(snapshot.files.len()).ok() == Some(snapshot.changed_files) {
        let included = snapshot
            .files
            .iter()
            .filter(|file| !globs.iter().any(|glob| glob.matches(&file.path)));
        let (additions, deletions) = included.fold((0_u32, 0_u32), |(adds, dels), file| {
            (
                adds.saturating_add(file.additions),
                dels.saturating_add(file.deletions),
            )
        });
        snapshot.filtered_additions = Some(additions);
        snapshot.filtered_deletions = Some(deletions);
    }
    Ok(())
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
        .find_map(mergetray_types::pulls::merge_queue_rejection_reason)?;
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_push_awaits_its_checks_only_where_checks_ran_before() {
        let pushed_at = Timestamp::from_millis(1_000);
        let push = |expects_checks| PushedHead {
            superseded: vec!["old".to_owned()],
            pushed: "new".to_owned(),
            pushed_at,
            expects_checks,
            announced: pushed_at,
        };
        let none = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let soon = pushed_at.plus_millis(1_000);
        assert!(push(true).awaiting_checks("new", &none, soon));
        // No checks on the head it replaced: the repository may have no CI.
        assert!(!push(false).awaiting_checks("new", &none, soon));
        // Not forever.
        let late = pushed_at.plus_millis(CHECKS_START_LIMIT_MILLIS);
        assert!(!push(true).awaiting_checks("new", &none, late));
        // Once a check shows up, it's waiting on that check instead.
        let queued = ChecksSummary {
            state: ChecksState::Pending,
            pending: 1,
            runs: vec![CheckRun {
                name: "test".to_owned(),
                state: ChecksState::Pending,
                url: None,
            }],
            ..none.clone()
        };
        assert!(!push(true).awaiting_checks("new", &queued, soon));
        let listed = ChecksSummary {
            runs: queued.runs.clone(),
            ..none.clone()
        };
        assert!(!push(true).awaiting_checks("new", &listed, soon));
        // GitHub reports some other head: the old one, or a reset branch.
        assert!(!push(true).awaiting_checks("old", &none, soon));
        assert!(!push(true).awaiting_checks("other", &none, soon));
    }

    #[test]
    fn a_push_announces_each_wait_ending_once_then_is_forgotten() {
        let pushed_at = Timestamp::from_millis(1_000);
        let push = |superseded: &[&str], expects_checks| PushedHead {
            superseded: superseded.iter().map(|head| (*head).to_owned()).collect(),
            pushed: "new".to_owned(),
            pushed_at,
            expects_checks,
            announced: pushed_at,
        };
        let none = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let checks_limit = pushed_at.plus_millis(CHECKS_START_LIMIT_MILLIS);
        let report_limit = pushed_at.plus_millis(PUSH_REPORT_LIMIT_MILLIS);
        // As sync does: announce an ended wait, then forget a spent push.
        let tick = |push: &mut PushedHead, now| {
            let ended = push.wait_ended(now);
            if ended {
                push.announced = now;
            }
            ended
        };

        // GitHub never reports the push: it waits the full ten minutes.
        let mut unreported = push(&["old"], false);
        assert!(!tick(&mut unreported, checks_limit));
        assert!(!unreported.spent(report_limit.plus_millis(-1)));
        assert!(unreported.awaited("old", report_limit.plus_millis(-1)));
        assert!(tick(&mut unreported, report_limit));
        assert_eq!(unreported.announced, report_limit);
        assert!(unreported.spent(report_limit));
        assert!(!unreported.awaited("old", report_limit));

        // Both waits: each is announced once, as it ends, before it's spent.
        let mut both = push(&["old"], true);
        let soon = pushed_at.plus_millis(1_000);
        assert!(!tick(&mut both, soon));
        assert!(tick(&mut both, checks_limit));
        assert_eq!(both.announced, checks_limit);
        assert!(!both.spent(checks_limit));
        assert!(!tick(&mut both, checks_limit.plus_millis(1_000)));
        assert_eq!(both.announced, checks_limit);
        assert!(tick(&mut both, report_limit));
        assert_eq!(both.announced, report_limit);
        assert!(both.spent(report_limit));
        assert!(!tick(&mut both, report_limit.plus_millis(1_000)));
        // Forgetting it changes nothing: it no longer holds anything back.
        assert!(!both.awaited("old", report_limit));
        assert!(!both.awaiting_checks("new", &none, report_limit));

        // A push holding no wait is spent right away and never announced.
        let mut nothing = push(&[], false);
        assert!(nothing.spent(pushed_at));
        assert!(!tick(&mut nothing, report_limit));
        assert!(!nothing.awaited("old", pushed_at));
        assert!(!nothing.awaiting_checks("new", &none, pushed_at));
    }

    #[test]
    fn a_push_expects_checks_only_while_the_last_one_still_might_get_them() {
        let pushed_at = Timestamp::from_millis(1_000);
        let earlier = |expects_checks| PushedHead {
            superseded: vec!["old".to_owned()],
            pushed: "new".to_owned(),
            pushed_at,
            expects_checks,
            announced: pushed_at,
        };
        let none = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let queued = ChecksSummary {
            state: ChecksState::Pending,
            pending: 1,
            runs: vec![CheckRun {
                name: "test".to_owned(),
                state: ChecksState::Pending,
                url: None,
            }],
            ..none.clone()
        };
        let again = |earlier: Option<PushedHead>, checks: &ChecksSummary, now| {
            PushedHead::after(earlier, "new".to_owned(), checks, "newer".to_owned(), now)
        };
        let soon = pushed_at.plus_millis(1_000);
        let late = pushed_at.plus_millis(CHECKS_START_LIMIT_MILLIS);

        // Pushed again before the last push's checks were queued.
        let push = again(Some(earlier(true)), &none, soon);
        assert!(push.expects_checks);
        assert_eq!(push.superseded, vec!["new".to_owned()]);
        assert_eq!(push.pushed_at, soon);
        // After the limit, nothing showed up: none are coming.
        assert!(!again(Some(earlier(true)), &none, late).expects_checks);
        // The last push never expected any.
        assert!(!again(Some(earlier(false)), &none, soon).expects_checks);
        assert!(!again(None, &none, soon).expects_checks);
        // GitHub reports checks for the head being replaced.
        assert!(again(None, &queued, late).expects_checks);
        assert!(again(Some(earlier(false)), &queued, soon).expects_checks);

        // GitHub hasn't caught up with the last push: this one supersedes both.
        let behind = PushedHead::after(
            Some(earlier(true)),
            "old".to_owned(),
            &none,
            "newer".to_owned(),
            soon,
        );
        assert!(behind.expects_checks);
        assert_eq!(behind.superseded, vec!["old".to_owned(), "new".to_owned()]);
    }

    fn snapshot_with_files(changed_files: u32, files: Vec<PullRequestFile>) -> PullRequestSnapshot {
        PullRequestSnapshot {
            number: 12,
            title: "Fix checkout".to_owned(),
            body: String::new(),
            url: "https://github.com/acme/widgets/pull/12".to_owned(),
            state: PullRequestState::Open,
            is_draft: false,
            head_branch: "mergetray/fix".to_owned(),
            head_sha: "c3".to_owned(),
            base_branch: "main".to_owned(),
            author: Some("Alice".to_owned()),
            viewer_is_author: false,
            viewer_edit: None,
            viewer_mentioned: false,
            review_requested_from_viewer: false,
            viewer_review: None,
            viewer_reviewed_commit: None,
            review_decision: None,
            approved_by: Vec::new(),
            commented_by: Vec::new(),
            changes_requested_on: Vec::new(),
            changes_requested_at: Vec::new(),
            changes_requested_by: Vec::new(),
            review_requested_from: Vec::new(),
            review_requested_from_bots: Vec::new(),
            bot_reviewers: Vec::new(),
            unresolved_threads: 0,
            review_threads: Vec::new(),
            review_threads_complete: true,
            checks: ChecksSummary {
                state: ChecksState::None,
                passed: 0,
                failed: 0,
                pending: 0,
                failing: Vec::new(),
                runs: Vec::new(),
            },
            mergeable: Mergeability::Mergeable,
            merge_state: "clean".to_owned(),
            auto_merge: false,
            in_merge_queue: false,
            merge_queue_enabled: false,
            additions: 10,
            deletions: 2,
            changed_files,
            files,
            filtered_additions: None,
            filtered_deletions: None,
            updated_at: "2026-09-24T10:00:00Z".to_owned(),
            merged_at: None,
            closed_at: None,
            timeline: Vec::new(),
            deployments: Vec::new(),
            avatars: BTreeMap::new(),
        }
    }

    #[test]
    fn file_filters_only_report_complete_churn() {
        let all_files = vec![
            PullRequestFile {
                path: "src/a.rs".to_owned(),
                additions: 5,
                deletions: 1,
            },
            PullRequestFile {
                path: "tests/a.rs".to_owned(),
                additions: 3,
                deletions: 1,
            },
            PullRequestFile {
                path: "src/b.rs".to_owned(),
                additions: 2,
                deletions: 0,
            },
        ];
        let mut complete = snapshot_with_files(3, all_files.clone());
        apply_file_exclusions(&mut complete, &["tests/**".to_owned()]).unwrap();
        assert_eq!(
            (complete.filtered_additions, complete.filtered_deletions),
            (Some(7), Some(1))
        );

        let mut incomplete = snapshot_with_files(3, all_files[..2].to_vec());
        apply_file_exclusions(&mut incomplete, &["tests/**".to_owned()]).unwrap();
        assert_eq!(incomplete.filtered_additions, None);

        let mut unavailable = snapshot_with_files(3, Vec::new());
        apply_file_exclusions(&mut unavailable, &["tests/**".to_owned()]).unwrap();
        assert_eq!(unavailable.filtered_additions, None);
    }
}
