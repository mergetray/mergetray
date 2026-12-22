//! Independent status facts alongside legacy readiness. Own signals never inherit
//! a descendant's winner. Reading output and resolving an action are separate.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActorKind;
use crate::domain::{Attention, ClosureReason, RepoRef, SnoozeScope, Stream, text_enum};
use crate::ids::SessionId;
use crate::prompts::AgentTaskKind;
use crate::pulls::{
    ChecksSummary, Mergeability, PullRequest, PullRequestSnapshot, PullRequestState, ReviewDecision,
};
use crate::readiness::{
    self, CallToAction, Facts, Readiness, ReadinessCategory, ReadinessTarget, RuleId, StreamRef,
};
use crate::reading::ReadSource;
use crate::sessions::{SessionProvider, SessionState};
use crate::time::Timestamp;
use crate::workflows::attached::RunActivity;

text_enum!(
    /// Whether a stream involves the signed-in person.
    Involvement {
        Yours => "yours",
        Team => "team",
    }
);

text_enum!(
    /// Placement from own signals; lifecycle and deferral remain separate.
    InboxGroup {
        NeedsYou => "needs_you",
        Working => "working",
        Waiting => "waiting",
        Idle => "idle",
    }
);

text_enum!(
    DeliveryPhase {
        LocalWork => "local_work",
        Draft => "draft",
        InReview => "in_review",
        ReadyToMerge => "ready_to_merge",
        Merged => "merged",
        ClosedWithoutMerge => "closed_without_merge",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Responsibility {
    You,
    Reviewers { logins: Vec<String> },
    External { process: String },
}

/// Recomputed unresolved condition, not an assignment or read acknowledgement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PendingAction {
    pub stable_key: String,
    pub category: ReadinessCategory,
    pub rule: RuleId,
    pub priority: u8,
    pub label: String,
    pub target: ReadinessTarget,
    pub responsible: Responsibility,
    /// An active session whose stored task matches this action and PR.
    pub handled_by: Option<SessionId>,
    pub actions: Vec<CallToAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionActivity {
    pub session_id: SessionId,
    pub provider: SessionProvider,
    pub state: SessionState,
    pub purpose: Option<AgentTaskKind>,
    pub pull_request: Option<u32>,
}

/// Compact PR facts. File lists, diffs and timeline stay in detail queries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PullRequestStatus {
    pub repo: RepoRef,
    pub number: u32,
    pub url: String,
    pub author: Option<String>,
    pub viewer_is_author: bool,
    pub state: PullRequestState,
    pub head_branch: String,
    pub base_branch: String,
    pub checks: ChecksSummary,
    pub review_decision: Option<ReviewDecision>,
    pub approved_by: Vec<String>,
    pub changes_requested_by: Vec<String>,
    pub review_requested_from: Vec<String>,
    pub unresolved_threads: u32,
    /// Of those, threads for agent comments already closed here. GitHub
    /// resolves them when the re-review of the fixes is posted.
    pub fixed_threads: u32,
    pub mergeable: Mergeability,
    pub merge_state: String,
    pub can_merge: bool,
    pub auto_merge: bool,
    pub additions: u32,
    pub deletions: u32,
    pub fetched_at: Timestamp,
    /// Derived from repository and observed base/head branches, not containment.
    pub base_pull_request: Option<u32>,
    pub base_pull_request_state: Option<PullRequestState>,
}

text_enum!(
    /// Open until the intended work is resolved or cancelled; snoozing defers
    /// attention without changing it.
    LifecycleState {
        Open => "open",
        Done => "done",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LifecycleStatus {
    pub state: LifecycleState,
    /// Unknown for streams closed before reasons were recorded.
    pub reason: Option<ClosureReason>,
    pub changed_at: Option<Timestamp>,
    pub closed_by: Option<ActorKind>,
}

impl LifecycleStatus {
    pub(crate) fn of(stream: &Stream) -> Self {
        let closure = stream
            .closure
            .as_ref()
            .filter(|_| stream.attention == Attention::Done);
        Self {
            state: if stream.attention == Attention::Done {
                LifecycleState::Done
            } else {
                LifecycleState::Open
            },
            reason: closure.and_then(|c| c.reason),
            changed_at: closure.map(|c| c.closed_at),
            closed_by: closure.and_then(|c| c.closed_by),
        }
    }
}

/// Why closing the stream would be refused right now. The close action
/// rechecks the same conditions when it runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum CompletionBlocker {
    Executing {
        session_id: SessionId,
    },
    AwaitingInput {
        session_id: SessionId,
    },
    /// Required sub-streams, including stacked PRs inside them, still open.
    OpenWork {
        streams: u32,
    },
}

impl CompletionBlocker {
    /// The session that blocks, if a session does.
    pub(crate) const fn session_id(&self) -> Option<SessionId> {
        match self {
            Self::Executing { session_id } | Self::AwaitingInput { session_id } => {
                Some(*session_id)
            }
            Self::OpenWork { .. } => None,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Executing { .. } => "A session is still working. Stop it first.".to_owned(),
            Self::AwaitingInput { .. } => {
                "A session is waiting for your answer. Answer or stop it first.".to_owned()
            }
            Self::OpenWork { streams: 1 } => {
                "1 sub-stream is still open. Finish or cancel it first.".to_owned()
            }
            Self::OpenWork { streams } => {
                format!("{streams} sub-streams are still open. Finish or cancel them first.")
            }
        }
    }
}

/// Checks the shared completion rule. `exempt` is the session asking to close
/// its own stream. Only its execution blocker is exempt, never pending input.
pub(crate) fn completion_blockers(
    sessions: impl IntoIterator<Item = (SessionId, SessionState)>,
    open_work: u32,
    exempt: Option<SessionId>,
) -> Vec<CompletionBlocker> {
    let mut blockers: Vec<_> = sessions
        .into_iter()
        .filter(|(id, state)| {
            Some(*id) != exempt || !matches!(state, SessionState::Starting | SessionState::Working)
        })
        .filter_map(|(session_id, state)| match state {
            SessionState::Starting | SessionState::Working => {
                Some(CompletionBlocker::Executing { session_id })
            }
            SessionState::WaitingForApproval | SessionState::WaitingForInput => {
                Some(CompletionBlocker::AwaitingInput { session_id })
            }
            SessionState::Idle | SessionState::Interrupted | SessionState::Failed => None,
        })
        .collect();
    if open_work > 0 {
        blockers.push(CompletionBlocker::OpenWork { streams: open_work });
    }
    blockers
}

/// When a snooze ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WakeCondition {
    /// At this time, whatever happens meanwhile.
    Time { at: Timestamp },
    /// On new activity (anywhere in the branch, for a branch snooze), or at
    /// `fallback_at` if nothing happens before then.
    Activity { fallback_at: Timestamp },
}

impl WakeCondition {
    pub const fn wakes_at(self) -> Timestamp {
        match self {
            Self::Time { at } => at,
            Self::Activity { fallback_at } => fallback_at,
        }
    }
}

/// One stream's snooze, still holding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Snooze {
    /// The stream that was snoozed: this one, or the ancestor it inherits from.
    /// Waking that stream ends the snooze.
    pub source: StreamRef,
    pub scope: SnoozeScope,
    pub snoozed_at: Timestamp,
    pub wake: WakeCondition,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SnoozeStatus {
    /// What defers this stream now: whichever of its own and inherited
    /// snoozes wakes last. None while it has your attention.
    pub effective: Option<Snooze>,
    /// Its own snooze while it holds. A branch snooze can keep deferring the
    /// streams under it after this stream itself was woken.
    pub own: Option<Snooze>,
    /// Ancestors' branch snoozes that defer it, nearest first.
    pub inherited: Vec<Snooze>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Progress {
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DescendantStatus {
    /// Counts source streams once per signal; the signals can overlap.
    pub needs_you_streams: u32,
    pub actionable_streams: u32,
    pub unread_streams: u32,
    pub working_streams: u32,
    pub waiting_streams: u32,
    pub primary_source: Option<StreamRef>,
    /// Required sub-streams done. Stacked PRs under this stream's own PR are
    /// dependents, not its work; stacks inside a sub-stream are required.
    pub work: Progress,
    /// PRs stacked on this stream's PR, by merged.
    pub stacked_pull_requests: Progress,
    /// Every descendant PR, by merged. Merged is delivery, not done work.
    pub delivery: Progress,
}

/// What's going on in a stream that its sessions and actions don't show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Underway {
    #[default]
    Nothing,
    /// The person is planning it, with no agent working. Its next step can
    /// still be something more specific.
    Planning,
    /// Its attached workflow is running, or about to start its next step.
    Workflow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamStatus {
    pub lifecycle: LifecycleStatus,
    /// Done within the last seven days, using the core clock.
    pub recently_finished: bool,
    /// Empty when the stream can be closed now, or is already done.
    pub completion: Vec<CompletionBlocker>,
    pub involvement: Involvement,
    pub involvement_override: Option<Involvement>,
    /// Inbox placement applies only to Yours; Team has no Inbox group.
    pub group: Option<InboxGroup>,
    /// Places it when nothing else does.
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) underway: Underway,
    /// Still being planned: it's in Planning until someone builds it or a
    /// pull request is attached. Otherwise it's delivery work.
    pub planning: bool,
    /// Personal, unsnoozed work that is open, or done with unread results
    /// from after it closed.
    pub in_inbox: bool,
    /// When the latest unread source happened. Closing settles what came
    /// before, though it stays unread.
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) latest_unread_at: Option<Timestamp>,
    /// Deferral, apart from lifecycle and from every other signal.
    pub snooze: SnoozeStatus,
    pub execution: Vec<SessionActivity>,
    pub unread_sources: Vec<ReadSource>,
    /// Compatibility session IDs derived from exact unread outputs.
    pub unread_sessions: Vec<SessionId>,
    pub pending_actions: Vec<PendingAction>,
    /// None for a conversation with no observed implementation work or PR.
    pub delivery: Option<DeliveryPhase>,
    pub pull_request: Option<PullRequestStatus>,
    pub descendants: DescendantStatus,
}

impl StreamStatus {
    pub(crate) fn in_inbox(&self) -> bool {
        self.involvement == Involvement::Yours
            && self.snooze.effective.is_none()
            && (self.lifecycle.state == LifecycleState::Open || self.unread_since_closing())
    }

    /// An unknown closing time settles nothing.
    fn unread_since_closing(&self) -> bool {
        !self.unread_sources.is_empty()
            && self
                .lifecycle
                .changed_at
                .is_none_or(|closed| self.latest_unread_at.is_some_and(|at| at > closed))
    }

    pub(crate) fn action_priority(&self) -> u16 {
        self.pending_actions
            .iter()
            .filter(|a| a.responsible == Responsibility::You && a.handled_by.is_none())
            .map(|a| a.priority)
            .min()
            .map_or(u16::MAX, u16::from)
    }

    pub(crate) fn only_planning(&self) -> bool {
        self.underway == Underway::Planning
            && self.action_priority() == u16::MAX
            && self.unread_sources.is_empty()
            && self.unread_sessions.is_empty()
    }

    pub(crate) fn set_read_sources(&mut self, sources: Vec<ReadSource>) {
        self.unread_sessions.clear();
        for source in &sources {
            if let ReadSource::SessionOutput { session_id, .. } = source
                && !self.unread_sessions.contains(session_id)
            {
                self.unread_sessions.push(*session_id);
            }
        }
        self.unread_sources = sources;
        self.regroup();
    }

    pub(crate) fn actionable(&self) -> bool {
        self.involvement == Involvement::Yours
            && self
                .pending_actions
                .iter()
                .any(|a| a.responsible == Responsibility::You && a.handled_by.is_none())
    }

    pub(crate) fn awaiting_input(&self) -> bool {
        self.pending_actions.iter().any(|a| {
            matches!(
                a.rule,
                RuleId::ApprovalPending | RuleId::SessionNeedsInput | RuleId::WorktreeBroken
            )
        }) || self.execution.iter().any(|s| {
            matches!(
                s.state,
                SessionState::WaitingForApproval | SessionState::WaitingForInput
            )
        })
    }

    pub(crate) fn working(&self) -> bool {
        self.underway == Underway::Workflow
            || self
                .execution
                .iter()
                .any(|s| matches!(s.state, SessionState::Starting | SessionState::Working))
    }

    pub(crate) fn waiting(&self) -> bool {
        self.pending_actions
            .iter()
            .any(|a| a.responsible != Responsibility::You)
    }

    pub(crate) fn regroup(&mut self) {
        self.in_inbox = self.in_inbox();
        self.group = if self.involvement == Involvement::Team {
            None
        } else {
            Some(if self.awaiting_input() {
                InboxGroup::NeedsYou
            } else if self.working() {
                InboxGroup::Working
            } else if self.actionable()
                || !self.unread_sources.is_empty()
                || !self.unread_sessions.is_empty()
                || (self.underway == Underway::Planning
                    && self.lifecycle.state == LifecycleState::Open)
            {
                InboxGroup::NeedsYou
            } else if self.waiting() {
                InboxGroup::Waiting
            } else {
                InboxGroup::Idle
            })
        };
    }
}

pub(crate) fn phase(pr: &PullRequestSnapshot) -> DeliveryPhase {
    match pr.state {
        PullRequestState::Merged => DeliveryPhase::Merged,
        PullRequestState::Closed => DeliveryPhase::ClosedWithoutMerge,
        PullRequestState::Open if pr.is_draft => DeliveryPhase::Draft,
        PullRequestState::Open
            if readiness::can_merge(pr) && !pr.review_requested_from_a_person() =>
        {
            DeliveryPhase::ReadyToMerge
        }
        PullRequestState::Open => DeliveryPhase::InReview,
    }
}

/// Stack identity comes only from PR observations, including closed bases.
/// A merged base stops blocking only after GitHub establishes eligibility.
pub(crate) fn base_pull_request<'a>(
    pull: &PullRequest,
    pulls: impl Iterator<Item = &'a PullRequest>,
) -> Option<&'a PullRequest> {
    pulls
        .filter(|base| {
            base.id != pull.id
                && base.repo == pull.repo
                && base.snapshot.head_branch == pull.snapshot.base_branch
        })
        .max_by_key(|base| base.created_at)
}

pub(crate) fn base_blocks(base: Option<&PullRequest>) -> bool {
    base.is_some_and(|base| base.snapshot.state != PullRequestState::Merged)
}

pub(crate) fn attach_pull_request(
    status: &mut StreamStatus,
    pull: &PullRequest,
    base: Option<&PullRequest>,
    fixed_threads: u32,
) {
    let pr = &pull.snapshot;
    let can_merge = readiness::can_merge(pr) && !base_blocks(base);
    status.delivery = Some(if phase(pr) == DeliveryPhase::ReadyToMerge && !can_merge {
        DeliveryPhase::InReview
    } else {
        phase(pr)
    });
    if pr.state == PullRequestState::Open && base_blocks(base) {
        status
            .pending_actions
            .retain(|a| !matches!(a.rule, RuleId::PrReadyToMerge | RuleId::PrAutoMerge));
        if let Some(base) = base {
            let closed = base.snapshot.state == PullRequestState::Closed;
            let label = if closed {
                format!(
                    "Resolve base PR #{} closed without merge",
                    base.snapshot.number
                )
            } else {
                format!("Wait for #{} to merge", base.snapshot.number)
            };
            let target = ReadinessTarget::PullRequest {
                number: pr.number,
                url: pr.url.clone(),
                can_merge: false,
                merge_queue_enabled: pr.merge_queue_enabled,
            };
            status.pending_actions.push(PendingAction {
                category: if closed && pr.is_yours() {
                    ReadinessCategory::NeedsYou
                } else {
                    ReadinessCategory::Waiting
                },
                stable_key: format!(
                    "{}:{}:base:{}:{:?}",
                    pr.url, pr.head_sha, base.snapshot.number, base.snapshot.state
                ),
                rule: RuleId::PrBaseNotMerged,
                priority: RuleId::PrBaseNotMerged.priority(),
                label,
                target,
                responsible: if closed && pr.is_yours() {
                    Responsibility::You
                } else {
                    Responsibility::External {
                        process: format!("PR #{}", base.snapshot.number),
                    }
                },
                handled_by: None,
                actions: vec![CallToAction::OpenPullRequest {
                    number: pr.number,
                    url: pr.url.clone(),
                }],
            });
        }
    }
    for pending in &mut status.pending_actions {
        if let ReadinessTarget::PullRequest {
            can_merge: allowed, ..
        } = &mut pending.target
        {
            *allowed = can_merge;
        }
        if !can_merge {
            pending.actions.retain(|button| !matches!(button, CallToAction::RunAction { action, .. } if matches!(action.as_ref(), crate::actions::Action::MergePullRequest { .. })));
        }
    }
    status.pending_actions.sort_by_key(|a| a.priority);
    status.pull_request = Some(PullRequestStatus {
        repo: pull.repo.clone(),
        number: pr.number,
        url: pr.url.clone(),
        author: pr.author.clone(),
        viewer_is_author: pr.viewer_is_author,
        state: pr.state,
        head_branch: pr.head_branch.clone(),
        base_branch: pr.base_branch.clone(),
        checks: pr.checks.clone(),
        review_decision: pr.review_decision,
        approved_by: pr.approved_by.clone(),
        changes_requested_by: pr.changes_requested_by.clone(),
        review_requested_from: pr.review_requested_from.clone(),
        unresolved_threads: pr.unresolved_threads,
        fixed_threads: fixed_threads.min(pr.unresolved_threads),
        mergeable: pr.mergeable,
        merge_state: pr.merge_state.clone(),
        can_merge,
        auto_merge: pr.auto_merge,
        additions: pr.additions,
        deletions: pr.deletions,
        fetched_at: pull.fetched_at,
        base_pull_request: base.map(|p| p.snapshot.number),
        base_pull_request_state: base.map(|p| p.snapshot.state),
    });
    status.regroup();
}

/// All actionable conditions and tracked waits, without legacy winner suppression.
pub(crate) fn project(
    facts: &Facts<'_>,
    catalog: Option<&crate::tasks::TaskCatalog>,
) -> StreamStatus {
    let mut candidates = Vec::new();
    readiness::input_rules(facts, &mut candidates);
    readiness::local_comment_rules(facts, &mut candidates);
    readiness::local_change_rules(facts, &mut candidates);
    readiness::workflow_stopped_rule(facts, &mut candidates);
    candidates.extend(readiness::workflow_results(facts));
    for comment in &facts.awaiting_comments {
        candidates.push(readiness::result(
            ReadinessCategory::NeedsYou,
            "Reply or start a session".to_owned(),
            RuleId::IssueCommentAwaitsYou,
            ReadinessTarget::IssueComment {
                link_id: comment.link_id,
                comment_id: comment.comment_id.clone(),
                number: comment.number,
                url: comment.url.clone(),
            },
        ));
    }
    for pr in facts
        .pull_requests
        .iter()
        .filter(|pr| pr.state == PullRequestState::Open)
    {
        facts.github_review_sync_rule(pr, &mut candidates);
        pr_candidates(pr, facts.fixed_review_threads, &mut candidates);
    }
    let pending_actions = candidates
        .into_iter()
        .map(|candidate| pending(facts, candidate, catalog))
        .collect();
    let mut status = StreamStatus {
        // Closure details and completion blockers are filled in from the
        // stream record and its tree by the summary query.
        lifecycle: LifecycleStatus {
            state: if facts.attention == Attention::Done {
                LifecycleState::Done
            } else {
                LifecycleState::Open
            },
            reason: None,
            changed_at: None,
            closed_by: None,
        },
        recently_finished: false,
        completion: Vec::new(),
        involvement: Involvement::Yours,
        involvement_override: None,
        group: Some(InboxGroup::Idle),
        planning: facts.planning != readiness::Planning::No,
        underway: if matches!(facts.attached_run, Some(RunActivity::Busy(_))) {
            Underway::Workflow
        } else if readiness::is_planning(facts) {
            Underway::Planning
        } else {
            Underway::Nothing
        },
        in_inbox: false,
        latest_unread_at: None,
        execution: facts
            .sessions
            .iter()
            .map(|s| SessionActivity {
                session_id: s.id,
                provider: s.provider,
                state: s.state,
                purpose: s.task.as_ref().map(crate::prompts::AgentTask::kind),
                pull_request: s.task.as_ref().and_then(|t| t.pull_request().ok()),
            })
            .collect(),
        snooze: SnoozeStatus::default(),
        unread_sources: Vec::new(),
        unread_sessions: facts
            .sessions
            .iter()
            .filter(|s| s.has_result && !s.reviewed)
            .map(|s| s.id)
            .collect(),
        pending_actions,
        delivery: facts.pull_requests.first().map(|pr| phase(pr)).or_else(|| {
            (facts.sessions.iter().any(|s| s.changed_files)
                || facts.local_changes.as_ref().is_some_and(|code| {
                    code.as_ref()
                        .is_ok_and(|code| code.has_commits || code.dirty)
                }))
            .then_some(DeliveryPhase::LocalWork)
        }),
        pull_request: None,
        descendants: DescendantStatus::default(),
    };
    status.pending_actions.sort_by_key(|a| a.priority);
    status.regroup();
    status
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These matches override defaults for selected readiness rules."
)]
fn pr_candidates(pr: &PullRequestSnapshot, fixed: u32, out: &mut Vec<Readiness>) {
    let mut candidates = Vec::new();
    readiness::pull_request_rules_fixed_here(pr, fixed, &mut candidates);
    let has_review = pr.approved_by_a_person()
        || !pr.changes_requested_by.is_empty()
        || pr.review_decision == Some(ReviewDecision::ChangesRequested);
    candidates.retain(|c| match c.rule {
        RuleId::PrReadyToMerge | RuleId::PrAutoMerge | RuleId::PrNotYours => false,
        RuleId::PrReviewNotRequested => {
            !pr.is_draft
                && !has_review
                && pr.checks.state != crate::pulls::ChecksState::Pending
                && !readiness::can_merge(pr)
        }
        _ => true,
    });
    for candidate in &mut candidates {
        if candidate.rule == RuleId::PrReviewNotRequested {
            candidate.category = ReadinessCategory::NeedsYou;
            candidate.next_action = format!("Request review on #{}", pr.number);
        }
    }
    if pr.is_yours()
        && readiness::can_merge(pr)
        && (pr.auto_merge || !pr.review_requested_from_a_person())
    {
        candidates.push(readiness::result(
            if pr.auto_merge {
                ReadinessCategory::Waiting
            } else {
                ReadinessCategory::NeedsYou
            },
            if pr.auto_merge {
                format!("Wait for auto-merge of #{}", pr.number)
            } else {
                format!("Merge #{}", pr.number)
            },
            if pr.auto_merge {
                RuleId::PrAutoMerge
            } else {
                RuleId::PrReadyToMerge
            },
            ReadinessTarget::PullRequest {
                number: pr.number,
                url: pr.url.clone(),
                can_merge: true,
                merge_queue_enabled: pr.merge_queue_enabled,
            },
        ));
    } else if !readiness::can_merge(pr) && candidates.is_empty() {
        candidates.push(readiness::result(
            ReadinessCategory::Waiting,
            format!("Wait for merge eligibility on #{}", pr.number),
            RuleId::PrMergeBlocked,
            ReadinessTarget::PullRequest {
                number: pr.number,
                url: pr.url.clone(),
                can_merge: false,
                merge_queue_enabled: pr.merge_queue_enabled,
            },
        ));
    }
    out.extend(candidates);
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These matches override defaults for selected readiness rules."
)]
fn pending(
    facts: &Facts<'_>,
    candidate: Readiness,
    catalog: Option<&crate::tasks::TaskCatalog>,
) -> PendingAction {
    let pr = if let ReadinessTarget::PullRequest { number, .. } = candidate.target {
        facts
            .pull_requests
            .iter()
            .copied()
            .find(|pr| pr.number == number)
    } else {
        None
    };
    let responsible = match candidate.rule {
        RuleId::PrAwaitingReview | RuleId::PrAwaitingReReview => Responsibility::Reviewers {
            logins: pr.map_or_default(|pr| {
                if candidate.rule == RuleId::PrAwaitingReReview {
                    pr.changes_requested_by.clone()
                } else {
                    pr.review_requested_from.clone()
                }
            }),
        },
        _ if candidate.category == ReadinessCategory::Waiting => Responsibility::External {
            process: candidate.next_action.clone(),
        },
        _ => Responsibility::You,
    };
    let purpose = match candidate.rule {
        RuleId::LocalCommentsOpen => Some(AgentTaskKind::AddressComments),
        RuleId::PrChecksFailing => Some(AgentTaskKind::FixFailingChecks),
        RuleId::PrConflicts => Some(AgentTaskKind::ResolveMergeConflicts),
        RuleId::PrChangesRequested | RuleId::PrReviewCommentsOpen => {
            Some(AgentTaskKind::AddressReview)
        }
        RuleId::PrReviewRequestedFromYou | RuleId::PrChangedSinceYourReview => {
            Some(AgentTaskKind::ReviewPullRequest)
        }
        _ => None,
    };
    let handled_by = facts
        .sessions
        .iter()
        .find(|s| {
            s.state.is_active()
                && s.task.as_ref().is_some_and(|task| {
                    Some(task.kind()) == purpose
                        && (candidate.rule == RuleId::LocalCommentsOpen
                            || pr.is_some_and(|pr| task.pull_request().ok() == Some(pr.number)))
                })
        })
        .map(|s| s.id);
    let session = if let ReadinessTarget::Session { session_id, .. } = candidate.target {
        facts.sessions.iter().find(|s| s.id == session_id)
    } else {
        None
    };
    let version = match (candidate.rule, pr) {
        (RuleId::PrChangesRequested | RuleId::PrAwaitingReReview, Some(pr)) => serde_json::json!([
            pr.changes_requested_at,
            pr.changes_requested_on,
            pr.review_threads
                .iter()
                .filter(|t| !t.resolved)
                .map(|t| (&t.id, &t.created_at))
                .collect::<Vec<_>>()
        ]),
        (RuleId::PrReviewCommentsOpen, Some(pr)) => serde_json::json!([
            pr.unresolved_threads,
            pr.review_threads
                .iter()
                .filter(|t| !t.resolved)
                .map(|t| (&t.id, &t.created_at))
                .collect::<Vec<_>>()
        ]),
        (RuleId::PrChangedSinceYourReview, Some(pr)) => {
            serde_json::json!(pr.viewer_reviewed_commit)
        }
        (RuleId::PrAwaitingReview, Some(pr)) => serde_json::json!(pr.review_requested_from),
        (RuleId::PrMergeQueueRejected, Some(pr)) => serde_json::json!(
            pr.merge_queue_rejection()
                .map(|item| (&item.id, &item.merge_queue_removal_reason))
        ),
        _ => serde_json::Value::Null,
    };
    let stable_key = serde_json::json!({"stream": facts.stream_id, "rule": candidate.rule, "target": candidate.target,
        "head": pr.map(|p| &p.head_sha), "turn": session.and_then(|s| s.current_turn_id.as_ref()),
        "requests": session.map(|s| &s.pending_approval_ids), "version": version}).to_string();
    PendingAction {
        category: candidate.category,
        stable_key,
        rule: candidate.rule,
        priority: candidate.rule.priority(),
        label: candidate.next_action,
        actions: readiness::calls_to_action(facts, candidate.rule, &candidate.target, catalog),
        target: candidate.target,
        responsible,
        handled_by,
    }
}

pub(crate) const fn group_rank(group: Option<InboxGroup>) -> u8 {
    match group {
        Some(InboxGroup::NeedsYou) => 0,
        Some(InboxGroup::Working) => 1,
        Some(InboxGroup::Waiting) => 2,
        Some(InboxGroup::Idle) => 3,
        None => 4,
    }
}

/// Stored involvement inputs loaded in bulk for summary queries.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct InvolvementFacts {
    pub manual: Option<Involvement>,
    pub engaged: bool,
}

const ENGAGED_SQL: &str = "CASE
    WHEN origin = 'pull_request_sync' AND involvement_override IS NULL THEN (
        involvement_engaged
        OR intent != '' OR note IS NOT NULL
        OR EXISTS (SELECT 1 FROM environments WHERE stream_id = streams.id)
        OR EXISTS (SELECT 1 FROM sessions WHERE stream_id = streams.id)
        OR EXISTS (SELECT 1 FROM stream_links WHERE stream_id = streams.id)
        OR EXISTS (SELECT 1 FROM events WHERE stream_id = streams.id AND
           kind IN ('note_written', 'source_linked', 'environment_created', 'session_started', 'stream_edited')
            AND (kind != 'stream_edited' OR EXISTS
                (SELECT 1 FROM json_each(payload_json, '$.fields') WHERE value = 'intent')))
    )
    ELSE 0
END";

/// Loads involvement override and prior-engagement facts for every stream, or
/// only `scope`, in one query.
pub(crate) fn involvement_facts_by_stream(
    conn: &rusqlite::Connection,
    scope: Option<&[crate::ids::StreamId]>,
) -> Result<
    std::collections::HashMap<crate::ids::StreamId, InvolvementFacts>,
    crate::error::CoreError,
> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "WHERE id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT id, involvement_override, {ENGAGED_SQL} FROM streams {filter}"
    ))?;
    let mut facts = std::collections::HashMap::new();
    for row in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((
            row.get::<_, crate::ids::StreamId>(0)?,
            InvolvementFacts {
                manual: row.get(1)?,
                engaged: row.get(2)?,
            },
        ))
    })? {
        let (stream_id, fact) = row?;
        let _previous = facts.insert(stream_id, fact);
    }
    Ok(facts)
}

/// Resolves current involvement from preloaded stored facts and PR observations.
pub(crate) fn resolve_involvement(
    stream: &Stream,
    pr: Option<&PullRequestSnapshot>,
    facts: InvolvementFacts,
) -> (Involvement, Option<Involvement>) {
    let automatic = if stream.origin != crate::domain::StreamOrigin::PullRequestSync
        || facts.engaged
        || pr.is_some_and(|pr| {
            pr.viewer_is_author
                || pr.review_requested_from_viewer
                || pr.viewer_review.is_some()
                || pr.viewer_mentioned
        }) {
        Involvement::Yours
    } else {
        Involvement::Team
    };
    (facts.manual.unwrap_or(automatic), facts.manual)
}

/// Current involvement plus durable evidence of prior engagement. Reading a
/// stream alone is deliberately absent: browsing is not taking ownership.
pub(crate) fn involvement(
    conn: &rusqlite::Connection,
    stream: &Stream,
    pr: Option<&PullRequestSnapshot>,
) -> Result<(Involvement, Option<Involvement>), crate::error::CoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT involvement_override, {ENGAGED_SQL} FROM streams WHERE id = ?1"
    ))?;
    let facts = statement.query_row([stream.id], |row| {
        Ok(InvolvementFacts {
            manual: row.get(0)?,
            engaged: row.get(1)?,
        })
    })?;
    Ok(resolve_involvement(stream, pr, facts))
}
