//! Readiness: which streams need you, and what to do next. Deterministic rules
//! over facts assembled by core queries from current state, effective attention,
//! and fresh environment checks; no I/O or model involved here.
//!
//! Every matching rule proposes a result. Category urgency and explicit rule
//! priority decide the winner. Shown readiness belongs to the stream itself.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::{Action, AttentionChange};
use crate::domain::{Attention, text_enum};
use crate::environments::EnvironmentHealth;
use crate::ids::{SessionId, StreamId};
use crate::prompts::AgentTask;
use crate::pulls::{
    ChecksState, Mergeability, PullRequestSnapshot, PullRequestState, ReviewDecision, ReviewState,
};
use crate::sessions::{SessionProvider, SessionState};
use crate::workflows::attached::RunActivity;

text_enum!(
    /// How urgently a stream needs a person, most urgent first.
    ReadinessCategory {
        /// Something is waiting on you: an approval, a review, a merge.
        NeedsYou => "needs_you",
        /// An agent is working on it.
        Working => "working",
        /// Waiting on someone or something else: reviewers, checks.
        Waiting => "waiting",
        /// Nothing in motion.
        Quiet => "quiet",
        Done => "done",
    }
);

impl ReadinessCategory {
    const fn rank(self) -> u8 {
        match self {
            Self::NeedsYou => 0,
            Self::Working => 1,
            Self::Waiting => 2,
            Self::Quiet => 3,
            Self::Done => 4,
        }
    }
}

text_enum!(
    /// What a Waiting stream waits on, for grouping Waiting streams. In the
    /// order the inbox lists them.
    WaitingOn {
        /// Reviewers you asked, people or bots, to review or re-review.
        Review => "review",
        /// Checks running, or a push waiting for checks to start.
        Checks => "checks",
        /// In the merge queue, or set to auto-merge.
        Merge => "merge",
        /// A stacked pull request's base hasn't merged.
        BasePullRequest => "base_pull_request",
        /// An open sub-stream, like an Issue's build.
        SubStreams => "sub_streams",
        /// A session watching other work.
        Events => "events",
        /// Someone else's pull request you reviewed: its author is next.
        Author => "author",
        /// GitHub hasn't caught up with a push or decided merge eligibility.
        GitHub => "github",
    }
);

text_enum!(
    /// The readiness rule that decided a stream's next action. Buttons
    /// (`calls_to_action`) and, later, automations key off these.
    RuleId {
        /// Historical rule IDs retained for saved definitions; never emitted.
        #[serde(alias = "monitor_finding")]
        AutomationFinding => "automation_finding",
        WorkflowResult => "workflow_result",
        #[serde(alias = "monitor_active")]
        AutomationUnresolved => "automation_unresolved",
        /// The stream is done.
        Done => "done",
        /// The stream is snoozed.
        Snoozed => "snoozed",
        /// An agent is waiting for you to approve something.
        ApprovalPending => "approval_pending",
        /// An agent is asking you something.
        SessionNeedsInput => "session_needs_input",
        /// Someone commented on a linked issue and you haven't answered.
        IssueCommentAwaitsYou => "issue_comment_awaits_you",
        /// Someone commented on the stream's open pull request and you
        /// haven't answered or dismissed it.
        PrCommentAwaitsYou => "pr_comment_awaits_you",
        /// The stream's worktree is missing or unrecognized.
        WorktreeBroken => "worktree_broken",
        /// Your pull request has merge conflicts.
        PrConflicts => "pr_conflicts",
        /// Checks are failing on your pull request.
        PrChecksFailing => "pr_checks_failing",
        /// Someone requested changes on your pull request.
        PrChangesRequested => "pr_changes_requested",
        /// Your pull request has open review comments.
        PrReviewCommentsOpen => "pr_review_comments_open",
        PrReviewSyncPending => "pr_review_sync_pending",
        /// Your pull request is a draft.
        PrDraft => "pr_draft",
        /// The worktree has changes your pull request doesn't: uncommitted,
        /// or commits not pushed.
        PrPushNeeded => "pr_push_needed",
        /// No agent has reviewed your pull request's head: never, or not
        /// since the last push.
        PrAgentReviewNeeded => "pr_agent_review_needed",
        /// No checks have started on your pull request and merging is blocked.
        PrChecksNotStarted => "pr_checks_not_started",
        /// Checks are running on your pull request.
        PrChecksPending => "pr_checks_pending",
        /// You pushed fixes; reviewers haven't looked again yet.
        PrAwaitingReReview => "pr_awaiting_re_review",
        /// Your approved pull request will merge on its own.
        PrAutoMerge => "pr_auto_merge",
        /// GitHub has queued the pull request for merging.
        PrMergeQueued => "pr_merge_queued",
        /// GitHub removed your pull request from the merge queue.
        PrMergeQueueRejected => "pr_merge_queue_rejected",
        /// Your pull request is approved and its checks pass.
        PrReadyToMerge => "pr_ready_to_merge",
        /// Your pull request is waiting for someone you asked to review it.
        PrAwaitingReview => "pr_awaiting_review",
        /// Nobody has been asked to review your pull request.
        PrReviewNotRequested => "pr_review_not_requested",
        /// Someone asked you to review their pull request.
        PrReviewRequestedFromYou => "pr_review_requested_from_you",
        /// Their pull request changed since you reviewed it.
        PrChangedSinceYourReview => "pr_changed_since_your_review",
        /// You requested changes on their pull request.
        PrWaitingForChanges => "pr_waiting_for_changes",
        /// You approved their pull request.
        PrYouApproved => "pr_you_approved",
        /// Someone else's pull request that doesn't need you.
        PrNotYours => "pr_not_yours",
        /// GitHub has not established merge eligibility.
        PrMergeBlocked => "pr_merge_blocked",
        /// The observed base PR has not merged.
        PrBaseNotMerged => "pr_base_not_merged",
        /// An agent is working.
        SessionWorking => "session_working",
        /// The latest session failed.
        SessionFailed => "session_failed",
        /// The latest session was an agent review of an open pull request, and it failed.
        AgentReviewFailed => "agent_review_failed",
        /// An agent finished and nobody has looked at the result.
        SessionFinished => "session_finished",
        /// An agent reviewed a pull request and nobody has read the review.
        AgentReviewFinished => "agent_review_finished",
        /// Reviewed changes with no pull request yet.
        SessionReviewedChanges => "session_reviewed_changes",
        /// The latest session was interrupted.
        SessionInterrupted => "session_interrupted",
        /// The stream's pull request merged.
        PrMerged => "pr_merged",
        /// The stream's pull request closed without merging.
        PrClosed => "pr_closed",
        /// The stream's attached workflow is running a step, or about to.
        WorkflowWorking => "workflow_working",
        /// The stream's attached workflow stopped and says why.
        WorkflowStopped => "workflow_stopped",
        /// The stream is still being planned, and nothing else is next.
        Planning => "planning",
        /// An Issue whose Delivery sub-stream is open: it waits on that build.
        IssueBuilding => "issue_building",
        /// An idle agent waits for other work it's watching.
        SessionWatching => "session_watching",
        /// The stream has neither a title of its own nor an intent.
        NoIntent => "no_intent",
        /// Retired with Hold, and never produced. Kept so saved workflows
        /// that name it still load.
        ReadyToBuild => "ready_to_build",
        /// The stream has no sessions yet.
        NoSessions => "no_sessions",
        /// No rule matched.
        Nothing => "nothing",
        PrReadyToCreate => "pr_ready_to_create",
        /// Local changes since the last completed review: review them again.
        LocalReReviewAvailable => "local_re_review_available",
        /// The agent reviewed an earlier head of your pull request: review the
        /// pushed fixes again.
        PrAgentReReviewNeeded => "pr_agent_re_review_needed",
        /// No longer produced: Create PR commits what's left. Kept for recorded ids.
        LocalChangesUncommitted => "local_changes_uncommitted",
        LocalReviewAvailable => "local_review_available",
        LocalCommentsOpen => "local_comments_open",
        PrReviewAvailable => "pr_review_available",
        PrReReviewAvailable => "pr_re_review_available",
        PrBranchUpdateAvailable => "pr_branch_update_available",
        /// Reviewed changes in a repository with no GitHub remote: commit them.
        LocalReadyToCommit => "local_ready_to_commit",
        /// Reviewed commits in a repository with no GitHub remote: keep
        /// building, or merge them into the main branch.
        LocalReadyToMerge => "local_ready_to_merge",
        /// A person merged the stream into the main branch locally.
        LocalMerged => "local_merged",
        /// Retired: unread output no longer decides readiness. Kept so saved
        /// workflows that name it still load.
        UnreadUpdates => "unread_updates",
    }
);

impl RuleId {
    /// What the stream waits on when this rule puts it in Waiting. Every
    /// rule is listed, so a new Waiting rule has to choose.
    pub(crate) const fn waiting_on(self) -> Option<WaitingOn> {
        match self {
            Self::PrAwaitingReview | Self::PrAwaitingReReview => Some(WaitingOn::Review),
            Self::PrChecksPending => Some(WaitingOn::Checks),
            Self::PrMergeQueued | Self::PrAutoMerge => Some(WaitingOn::Merge),
            Self::PrBaseNotMerged => Some(WaitingOn::BasePullRequest),
            Self::IssueBuilding => Some(WaitingOn::SubStreams),
            Self::SessionWatching => Some(WaitingOn::Events),
            Self::PrWaitingForChanges | Self::PrYouApproved => Some(WaitingOn::Author),
            Self::PrMergeBlocked => Some(WaitingOn::GitHub),
            Self::AutomationFinding
            | Self::WorkflowResult
            | Self::AutomationUnresolved
            | Self::Done
            | Self::Snoozed
            | Self::ApprovalPending
            | Self::SessionNeedsInput
            | Self::IssueCommentAwaitsYou
            | Self::PrCommentAwaitsYou
            | Self::WorktreeBroken
            | Self::PrConflicts
            | Self::PrChecksFailing
            | Self::PrChangesRequested
            | Self::PrReviewCommentsOpen
            | Self::PrReviewSyncPending
            | Self::PrDraft
            | Self::PrPushNeeded
            | Self::PrAgentReviewNeeded
            | Self::PrChecksNotStarted
            | Self::PrMergeQueueRejected
            | Self::PrReadyToMerge
            | Self::PrReviewNotRequested
            | Self::PrReviewRequestedFromYou
            | Self::PrChangedSinceYourReview
            | Self::PrNotYours
            | Self::SessionWorking
            | Self::SessionFailed
            | Self::AgentReviewFailed
            | Self::SessionFinished
            | Self::AgentReviewFinished
            | Self::SessionReviewedChanges
            | Self::SessionInterrupted
            | Self::PrMerged
            | Self::PrClosed
            | Self::WorkflowWorking
            | Self::WorkflowStopped
            | Self::Planning
            | Self::NoIntent
            | Self::ReadyToBuild
            | Self::NoSessions
            | Self::Nothing
            | Self::PrReadyToCreate
            | Self::LocalReReviewAvailable
            | Self::PrAgentReReviewNeeded
            | Self::LocalChangesUncommitted
            | Self::LocalReviewAvailable
            | Self::LocalCommentsOpen
            | Self::PrReviewAvailable
            | Self::PrReReviewAvailable
            | Self::PrBranchUpdateAvailable
            | Self::LocalReadyToCommit
            | Self::LocalReadyToMerge
            | Self::LocalMerged
            | Self::UnreadUpdates => None,
        }
    }

    /// Lower values win within a category. Independent of rule evaluation order.
    pub(crate) const fn priority(self) -> u8 {
        match self {
            Self::AutomationFinding | Self::WorkflowResult => 0,
            Self::Done => 1,
            Self::Snoozed => 2,
            Self::ApprovalPending => 3,
            Self::SessionNeedsInput => 5,
            Self::WorktreeBroken => 6,
            Self::IssueCommentAwaitsYou | Self::PrCommentAwaitsYou | Self::WorkflowStopped => 7,
            Self::PrConflicts => 8,
            // The pull request page's next move, in priority order.
            Self::PrDraft | Self::PrReviewSyncPending => 9,
            Self::PrPushNeeded => 10,
            Self::PrReviewCommentsOpen | Self::LocalCommentsOpen => 11,
            Self::PrChangesRequested => 12,
            Self::PrChecksFailing => 13,
            Self::PrMergeQueueRejected => 14,
            // A failed or unhandled agent review beats asking for another; agent
            // review ranks above Merge and Request review so automatic agent
            // review starts.
            Self::AgentReviewFailed | Self::AgentReviewFinished => 15,
            Self::PrAgentReviewNeeded | Self::PrAgentReReviewNeeded => 16,
            Self::PrChecksNotStarted | Self::PrChecksPending => 17,
            Self::PrAwaitingReReview => 18,
            Self::PrAutoMerge | Self::PrMergeQueued => 19,
            Self::PrReadyToMerge => 20,
            Self::PrAwaitingReview => 21,
            Self::PrReviewNotRequested => 22,
            Self::PrReviewRequestedFromYou => 23,
            Self::PrChangedSinceYourReview => 24,
            Self::PrWaitingForChanges => 25,
            Self::PrYouApproved => 26,
            // Waiting on its build sub-stream: that row shows its progress.
            Self::PrNotYours | Self::IssueBuilding => 27,
            Self::SessionWorking | Self::SessionWatching => 28,
            Self::WorkflowWorking => 29,
            Self::SessionFailed => 30,
            // The next lifecycle step outranks reviewing what an agent finished:
            // its result waits until someone handles it.
            Self::PrReadyToCreate
            | Self::LocalReadyToCommit
            | Self::LocalReadyToMerge
            | Self::LocalChangesUncommitted
            | Self::LocalReviewAvailable
            | Self::LocalReReviewAvailable
            | Self::SessionReviewedChanges => 31,
            Self::SessionFinished => 32,
            Self::SessionInterrupted | Self::Planning | Self::ReadyToBuild => 33,
            Self::AutomationUnresolved => 34,
            Self::UnreadUpdates => 35,
            Self::PrMerged | Self::LocalMerged => 36,
            Self::PrClosed => 37,
            Self::NoIntent => 38,
            Self::NoSessions => 39,
            Self::Nothing => 40,
            Self::PrMergeBlocked => 41,
            Self::PrBaseNotMerged => 42,
            Self::PrReviewAvailable | Self::PrReReviewAvailable | Self::PrBranchUpdateAvailable => {
                43
            }
        }
    }
}

/// Read-only evidence for the displayed recommendation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadinessExplanation {
    pub facts: Vec<String>,
    pub candidates: Vec<ReadinessCandidate>,
    /// Own winner first, then active descendants in tree order.
    pub rollup: Vec<ReadinessCandidate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadinessCandidate {
    pub category: ReadinessCategory,
    pub category_priority: u8,
    pub rule: RuleId,
    pub rule_priority: u8,
    pub next_action: String,
    pub target: ReadinessTarget,
    pub from_stream: Option<StreamRef>,
    pub suppressed: bool,
}

impl Readiness {
    /// The Next Up calls to action alone, in order.
    pub fn buttons(&self) -> Vec<CallToAction> {
        self.actions
            .iter()
            .map(|step| step.action.clone())
            .collect()
    }

    pub(crate) fn candidate(&self, suppressed: bool) -> ReadinessCandidate {
        ReadinessCandidate {
            category: self.category,
            category_priority: self.category.rank(),
            rule: self.rule,
            rule_priority: self.rule.priority(),
            next_action: self.next_action.clone(),
            target: self.target.clone(),
            from_stream: self.from_stream.clone(),
            suppressed,
        }
    }
}

/// Where the next action happens, so the interface can take you there.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ReadinessTarget {
    WorkflowRun {
        workflow_id: crate::ids::WorkflowId,
        run_id: crate::ids::WorkflowRunId,
    },
    Session {
        session_id: SessionId,
        /// The pull request the session reviewed, for an agent's review.
        #[serde(default)]
        review_of: Option<u32>,
        /// That pull request's GitHub page.
        #[serde(default)]
        review_url: Option<String>,
    },
    Sessions,
    /// A pull request, with its GitHub page so the next action can link to it.
    PullRequest {
        number: u32,
        url: String,
        /// GitHub would merge it now: open, not a draft, nothing blocking.
        #[serde(default)]
        can_merge: bool,
        /// The pull request's base branch has a merge queue enabled.
        #[serde(default)]
        merge_queue_enabled: bool,
    },
    PullRequests,
    /// A comment on the stream's pull request, with its page so you can answer it.
    PullRequestComment {
        number: u32,
        comment_id: String,
        url: String,
    },
    /// A comment on a linked GitHub issue, with its page so you can answer it.
    IssueComment {
        link_id: crate::ids::LinkId,
        comment_id: String,
        number: u32,
        url: String,
    },
    Worktree,
    Intent,
    Nothing,
}

/// A stream that a rolled-up readiness came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamRef {
    pub id: StreamId,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Readiness {
    pub explanation: ReadinessExplanation,
    pub category: ReadinessCategory,
    /// The next useful action, in plain words.
    pub next_action: String,
    /// The rule that decided this, for explaining it.
    pub rule: RuleId,
    pub target: ReadinessTarget,
    /// Set when this came from a descendant rather than the stream itself.
    pub from_stream: Option<StreamRef>,
    /// The Next Up buttons offered for it, most useful first.
    pub actions: Vec<NextStep>,
}

/// A Next Up button: one call to action and how the stream header offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NextStep {
    pub action: CallToAction,
    /// The recommended next step, drawn solid. Only ever the first step.
    pub primary: bool,
    /// Why it can't be taken yet. Shown disabled, with this as its hint.
    pub unavailable: Option<String>,
    /// What taking it now would leave behind, to confirm first.
    pub caution: Option<String>,
    /// It does what the rule asks for, rather than something else you could do
    /// meanwhile. Only the core needs it, to choose the header's leading button.
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) does_step: bool,
}

const fn step(action: CallToAction) -> NextStep {
    NextStep {
        action,
        primary: false,
        unavailable: None,
        caution: None,
        does_step: false,
    }
}

/// The work in the worktree that merging the pull request wouldn't include.
pub(crate) const fn local_work_left_behind(code: LocalChangesFact) -> Option<&'static str> {
    match (code.dirty, code.unpushed) {
        (true, true) => Some("uncommitted changes and commits not pushed"),
        (true, false) => Some("uncommitted changes"),
        (false, true) => Some("commits, not pushed yet"),
        (false, false) => None,
    }
}

/// Something to do about a next action, offered as a button on the Next card.
/// Actions apply to the stream the next action is about (`from_stream` when
/// it came from a descendant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum CallToAction {
    /// An executable core action with its target already resolved.
    /// Session provider and terminal size may be chosen at launch.
    RunAction { name: String, action: Box<Action> },
    /// Open the Pull Request tab to prepare a pull request.
    PreparePullRequest,
    /// Open the pull request on GitHub.
    OpenPullRequest { number: u32, url: String },
    /// Open the session.
    OpenSession { session_id: SessionId },
    /// Open another stream, such as the delivery an Issue is building in.
    OpenStream { name: String, stream_id: StreamId },
    OpenWorkflowRun {
        workflow_id: crate::ids::WorkflowId,
        run_id: crate::ids::WorkflowRunId,
    },
    /// Start a new session.
    StartSession,
    /// Open a comment on a linked GitHub issue to answer it there.
    OpenIssueComment { number: u32, url: String },
    /// Choose people to ask for a review of the pull request.
    RequestReview { number: u32 },
    /// Choose uncommitted files to commit.
    Commit,
    /// Commit every uncommitted file, then merge into `into`, the main branch
    /// of a repository with no GitHub remote.
    CommitAndMerge { into: String },
    /// Commit what's here and push it to the stream's open pull request.
    UpdatePullRequest,
    /// Go to where the step is done, when no button can do it.
    OpenPlace { name: String, place: StreamPlace },
}

text_enum!(
    /// A place in a stream that a button can open.
    StreamPlace {
        Code => "code",
        Workflow => "workflow",
        Activity => "activity",
        /// The worktree's details, with ways to repair it.
        Worktree => "worktree",
    }
);

impl CallToAction {
    /// What its button says in the stream header.
    pub(crate) fn label(&self) -> String {
        match self {
            Self::RunAction { name, .. }
            | Self::OpenStream { name, .. }
            | Self::OpenPlace { name, .. } => name.clone(),
            Self::PreparePullRequest => "Create PR".to_owned(),
            Self::OpenPullRequest { number, .. } => format!("Open #{number} on GitHub"),
            Self::OpenSession { .. } => "Open session".to_owned(),
            Self::OpenWorkflowRun { .. } => "Review result".to_owned(),
            Self::StartSession => "Start a session".to_owned(),
            Self::OpenIssueComment { .. } => "Reply on GitHub".to_owned(),
            Self::RequestReview { .. } => "Request review".to_owned(),
            Self::Commit => "Commit".to_owned(),
            Self::CommitAndMerge { into } => format!("Commit and merge into {into}"),
            Self::UpdatePullRequest => "Update PR".to_owned(),
        }
    }
}

/// The buttons for a next action about a pull request.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These matches customize selected readiness rules and otherwise use the shared actions."
)]
fn pull_request_actions(
    stream_id: StreamId,
    rule: RuleId,
    target: &ReadinessTarget,
) -> Vec<CallToAction> {
    let ReadinessTarget::PullRequest {
        number,
        url,
        can_merge,
        merge_queue_enabled,
    } = target
    else {
        return Vec::new();
    };
    let open = CallToAction::OpenPullRequest {
        number: *number,
        url: url.clone(),
    };
    let merge = can_merge.then(|| {
        run(
            if *merge_queue_enabled {
                "Merge when ready"
            } else {
                "Merge"
            },
            Action::MergePullRequest {
                stream_id,
                method: None,
                leave_local_work: false,
                when_ready: false,
            },
        )
    });
    match rule {
        RuleId::PrReviewNotRequested | RuleId::PrAwaitingReview | RuleId::PrAgentReviewNeeded => [
            Some(CallToAction::RequestReview { number: *number }),
            merge,
            Some(open),
        ]
        .into_iter()
        .flatten()
        .collect(),
        RuleId::PrReadyToMerge => merge.into_iter().chain([open]).collect(),
        RuleId::PrDraft => vec![
            run(
                "Ready for review",
                Action::MarkPullRequestReady { stream_id },
            ),
            open,
        ],
        RuleId::PrMerged => vec![
            run(
                "Archive",
                Action::SetAttention {
                    stream_id,
                    change: AttentionChange::Done,
                },
            ),
            open,
        ],
        RuleId::PrReviewCommentsOpen => vec![
            run(
                "Dismiss all comments",
                Action::DismissReviewThreads { stream_id },
            ),
            open,
        ],
        _ => vec![open],
    }
}

/// A button that dispatches its core action.
fn run(name: &str, action: Action) -> CallToAction {
    CallToAction::RunAction {
        name: name.to_owned(),
        action: Box::new(action),
    }
}

/// Buttons for saved person-started workflows. Readiness remains the condition;
/// workflow graphs own every agent operation.
pub(crate) fn workflow_actions(
    stream_id: StreamId,
    repository_id: Option<crate::ids::RepositoryId>,
    rule: RuleId,
    workflows: &[crate::workflows::Workflow],
    provider: SessionProvider,
) -> Vec<CallToAction> {
    workflows.iter().filter(|workflow| {
        workflow.state == crate::workflows::WorkflowState::Enabled
            && workflow.definition.matches_repository(repository_id)
            && matches!(crate::workflows::runs::source(workflow), Some(crate::workflows::WorkflowTriggerSource::PersonStarted { rule: candidate }) if *candidate == rule)
    }).map(|workflow| run(&workflow.definition.name, Action::StartWorkflowInStream { stream_id, workflow_id: workflow.definition.id, provider, comment_ids: None })).collect()
}

/// A failed agent review leaves the pull request unreviewed: offer a person or
/// another agent to take it over.
fn failed_review_actions(
    facts: &Facts<'_>,
    session_id: SessionId,
    number: u32,
    url: &str,
) -> Vec<CallToAction> {
    let mut actions = vec![
        CallToAction::OpenSession { session_id },
        CallToAction::OpenPullRequest {
            number,
            url: url.to_owned(),
        },
    ];
    if facts
        .pull_requests
        .iter()
        .any(|pr| pr.number == number && pr.is_yours())
    {
        actions.insert(1, CallToAction::RequestReview { number });
    }
    actions
}

fn workflow_run_actions(
    facts: &Facts<'_>,
    workflow_id: crate::ids::WorkflowId,
    run_id: crate::ids::WorkflowRunId,
) -> Vec<CallToAction> {
    let mut actions = vec![CallToAction::OpenWorkflowRun {
        workflow_id,
        run_id,
    }];
    let review = facts
        .workflow_results
        .iter()
        .find(|fact| fact.run_id == run_id)
        .and_then(|fact| fact.review.as_ref());
    if let Some((_, choices, step_index)) = review {
        actions.extend(choices.iter().map(|choice| {
            run(
                &choice.label,
                Action::AnswerWorkflowReview {
                    run_id,
                    step_index: *step_index,
                    choice_id: choice.id.clone(),
                },
            )
        }));
    }
    actions.push(run(
        if review.is_some() {
            "Dismiss review"
        } else {
            "Dismiss result"
        },
        Action::ReviewWorkflowRun { run_id },
    ));
    actions
}

/// The actions a rule's next action offers: the one place that says "in this
/// state, the next step is usually that". Every rule gets the same buttons for
/// the same kind of thing, and each button that changes something is one
/// `Action`, so an automation can later take the same step.
pub(crate) fn calls_to_action(
    facts: &Facts<'_>,
    rule: RuleId,
    target: &ReadinessTarget,
    catalog: Option<&crate::tasks::TaskCatalog>,
) -> Vec<CallToAction> {
    use CallToAction::{OpenSession, StartSession};
    let stream_id = facts.stream_id;
    let actions = match target {
        ReadinessTarget::PullRequest { .. } if rule == RuleId::PrReviewSyncPending => {
            vec![post_review_replies(facts)]
        }
        ReadinessTarget::PullRequests if rule == RuleId::PrReadyToCreate => {
            vec![CallToAction::PreparePullRequest]
        }
        ReadinessTarget::PullRequest { .. } => pull_request_actions(stream_id, rule, target),
        ReadinessTarget::Session {
            review_of: Some(number),
            review_url,
            session_id,
        } if rule == RuleId::AgentReviewFinished => {
            let mut actions = vec![OpenSession {
                session_id: *session_id,
            }];
            if let Some(url) = review_url {
                actions.push(CallToAction::OpenPullRequest {
                    number: *number,
                    url: url.clone(),
                });
            }
            actions.push(mark_reviewed(*session_id));
            actions
        }
        ReadinessTarget::Session {
            review_of: Some(number),
            review_url: Some(url),
            session_id,
        } if rule == RuleId::AgentReviewFailed => {
            failed_review_actions(facts, *session_id, *number, url)
        }
        ReadinessTarget::Session {
            session_id,
            review_of,
            ..
        } => {
            let open = OpenSession {
                session_id: *session_id,
            };
            if rule == RuleId::SessionWorking {
                // An agent's review is worth watching; other work speaks when it stops.
                review_of.map(|_| open).into_iter().collect()
            } else if rule == RuleId::SessionFinished {
                // Seeing the answer doesn't handle it: a follow-up, a pull
                // request, or marking it reviewed does.
                vec![open, mark_reviewed(*session_id)]
            } else {
                vec![open]
            }
        }
        ReadinessTarget::WorkflowRun {
            workflow_id,
            run_id,
        } => workflow_run_actions(facts, *workflow_id, *run_id),
        ReadinessTarget::Sessions if rule == RuleId::NoSessions => vec![StartSession],
        ReadinessTarget::IssueComment { .. } => {
            issue_comment_actions(stream_id, target, facts.default_agent)
        }
        ReadinessTarget::PullRequestComment { .. } => {
            pull_request_comment_actions(stream_id, target)
        }
        ReadinessTarget::Sessions
        | ReadinessTarget::PullRequests
        | ReadinessTarget::Worktree
        | ReadinessTarget::Intent
        | ReadinessTarget::Nothing => Vec::new(),
    };
    if let Some(catalog) = catalog {
        let workflows = workflow_actions(
            stream_id,
            facts.repository_id,
            rule,
            &catalog.workflows,
            facts.default_agent,
        );
        let mut existing = actions.into_iter();
        let first = existing.next();
        if matches!(
            first,
            Some(OpenSession { .. } | CallToAction::RequestReview { .. })
        ) {
            return first.into_iter().chain(workflows).chain(existing).collect();
        }
        return workflows.into_iter().chain(first).chain(existing).collect();
    }
    actions
}

/// Records that a person handled the session's latest answer.
fn mark_reviewed(session_id: SessionId) -> CallToAction {
    run("Mark reviewed", Action::MarkSessionReviewed { session_id })
}

fn post_review_replies(facts: &Facts<'_>) -> CallToAction {
    let label = facts.waiting_to_post.label().unwrap_or_default();
    run(
        &format!(
            "{label}{}",
            if facts.waiting_to_post.replies > 0 {
                " to GitHub"
            } else {
                " on GitHub"
            }
        ),
        Action::SyncReviewCommentsToGithub {
            stream_id: facts.stream_id,
            comment_ids: Vec::new(),
        },
    )
}

/// Answer a waiting pull request comment on GitHub, or dismiss it.
fn pull_request_comment_actions(
    stream_id: StreamId,
    target: &ReadinessTarget,
) -> Vec<CallToAction> {
    let ReadinessTarget::PullRequestComment {
        number,
        comment_id,
        url,
    } = target
    else {
        return Vec::new();
    };
    vec![
        CallToAction::OpenIssueComment {
            number: *number,
            url: url.clone(),
        },
        run(
            "Dismiss",
            Action::SetPullRequestCommentState {
                stream_id,
                number: *number,
                comment_id: comment_id.clone(),
                dismissed: true,
            },
        ),
    ]
}

/// Answer a waiting issue comment on GitHub, start the work it asks for, or
/// mark it handled.
fn issue_comment_actions(
    stream_id: StreamId,
    target: &ReadinessTarget,
    provider: SessionProvider,
) -> Vec<CallToAction> {
    let ReadinessTarget::IssueComment {
        link_id,
        comment_id,
        number,
        url,
    } = target
    else {
        return Vec::new();
    };
    vec![
        CallToAction::OpenIssueComment {
            number: *number,
            url: url.clone(),
        },
        run(
            "Start a session",
            Action::RespondToIssueComment {
                stream_id,
                link_id: *link_id,
                comment_id: comment_id.clone(),
                provider: Some(provider),
                approval_level: None,
            },
        ),
        run(
            "Mark done",
            Action::SetCommentState {
                stream_id,
                link_id: *link_id,
                comment_id: comment_id.clone(),
                change: crate::actions::CommentChange::Done,
            },
        ),
    ]
}

/// Evaluate recorded facts with the person's saved task mapping. Both inputs are pure data.
pub(crate) fn evaluate_with_tasks(
    facts: &Facts<'_>,
    catalog: &crate::tasks::TaskCatalog,
) -> Readiness {
    let mut readiness = evaluate_rules(facts);
    readiness.actions = next_steps(facts, &readiness, Some(catalog));
    readiness
}

/// Start building from the stream's context. The provider is chosen at launch.
fn build_it(facts: &Facts<'_>) -> CallToAction {
    let stream_id = facts.stream_id;
    run(
        "Build it",
        Action::StartStreamWork {
            approval_level: None,
            stream_id,
            provider: facts.default_agent,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        },
    )
}

/// Build it, once there's something to build from.
fn build_step(facts: &Facts<'_>) -> NextStep {
    NextStep {
        unavailable: (facts.intent.is_empty() && !facts.has_title)
            .then(|| "Add context first".to_owned()),
        ..step(build_it(facts))
    }
}

/// Build it. Planning itself goes on in the session composer, so there's no
/// button for it. An Issue never builds itself: a Delivery sub-stream does.
fn planning_steps(facts: &Facts<'_>) -> Vec<NextStep> {
    if facts.planning == Planning::Issue {
        return issue_steps(facts);
    }
    lead([build_step(facts)], true)
}

/// Build it now builds the plan in a new Delivery sub-stream, or Open build
/// opens the one already under way rather than starting another.
fn issue_steps(facts: &Facts<'_>) -> Vec<NextStep> {
    if let Some(work) = IssueWork::of(facts) {
        return lead([step(work.open())], true);
    }
    let build = NextStep {
        unavailable: (facts.intent.is_empty() && !facts.has_title)
            .then(|| "Add context first".to_owned()),
        ..step(start_delivery(facts.stream_id, facts.default_agent))
    };
    lead([build], true)
}

/// Open work under an Issue, which it waits on and opens instead of
/// building again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IssueWork {
    /// A Delivery sub-stream of its own is building it.
    Build(StreamId),
    /// Some other sub-stream, at any depth, is open.
    SubStreams(StreamId),
}

impl IssueWork {
    /// Its own build first, then anything else open under it.
    pub(crate) fn from_parts(
        open_delivery: Option<StreamId>,
        open_sub_stream: Option<StreamId>,
    ) -> Option<Self> {
        open_delivery
            .map(Self::Build)
            .or_else(|| open_sub_stream.map(Self::SubStreams))
    }

    fn of(facts: &Facts<'_>) -> Option<Self> {
        Self::from_parts(facts.open_delivery, facts.open_sub_stream)
    }

    fn waiting_on(self) -> &'static str {
        match self {
            Self::Build(_) => "Waiting on its build sub-stream",
            Self::SubStreams(_) => "Waiting on its sub-streams",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Build(_) => "Open build",
            Self::SubStreams(_) => "Open sub-stream",
        }
    }

    pub(crate) fn open(self) -> CallToAction {
        match self {
            Self::Build(stream_id) => open_build(stream_id),
            Self::SubStreams(stream_id) => CallToAction::OpenStream {
                name: self.label().to_owned(),
                stream_id,
            },
        }
    }
}

/// Opens the Delivery sub-stream an Issue is building in.
pub(crate) fn open_build(stream_id: StreamId) -> CallToAction {
    CallToAction::OpenStream {
        name: "Open build".to_owned(),
        stream_id,
    }
}

/// Builds an Issue's plan in a new Delivery sub-stream.
pub(crate) fn start_delivery(issue: StreamId, provider: SessionProvider) -> CallToAction {
    run(
        "Build it now",
        Action::StartDelivery {
            approval_level: None,
            stream_id: issue,
            provider,
            model: None,
            effort: None,
        },
    )
}

/// Commit, offered while there is something to commit.
fn commit_step(facts: &Facts<'_>) -> NextStep {
    let dirty = facts
        .local_changes
        .as_ref()
        .is_some_and(|code| code.as_ref().is_ok_and(|code| code.dirty));
    NextStep {
        unavailable: (!dirty).then(|| "No uncommitted changes".to_owned()),
        ..step(CallToAction::Commit)
    }
}

/// Without a GitHub remote, uncommitted changes can be committed and merged
/// into the main branch in one go.
fn commit_and_merge_step(facts: &Facts<'_>) -> Option<NextStep> {
    let dirty = facts
        .local_changes
        .as_ref()
        .is_some_and(|code| code.as_ref().is_ok_and(|code| code.dirty));
    dirty.then(|| {
        step(CallToAction::CommitAndMerge {
            into: facts.default_branch.to_owned(),
        })
    })
}

/// Merging into the main branch locally, after a confirmation, and archiving
/// once it's merged.
fn local_merge_steps(facts: &Facts<'_>, rule: RuleId) -> Vec<NextStep> {
    if rule == RuleId::LocalMerged {
        return vec![step(run(
            "Archive",
            Action::SetAttention {
                stream_id: facts.stream_id,
                change: AttentionChange::Done,
            },
        ))];
    }
    lead(
        [NextStep {
            caution: Some(format!(
                "This merges the stream's branch into {} in the main checkout. MergeTray can't undo it.",
                facts.default_branch
            )),
            ..step(run(
                &format!("Merge into {}", facts.default_branch),
                Action::MergeIntoBase {
                    stream_id: facts.stream_id,
                },
            ))
        }],
        true,
    )
}

/// Why GitHub won't merge the pull request yet, in plain words.
fn merge_blocker(pr: &PullRequestSnapshot) -> Option<String> {
    let reason = if can_merge(pr) {
        return None;
    } else if pr.is_draft {
        "It's a draft"
    } else if pr.mergeable == Mergeability::Conflicting {
        "It has merge conflicts"
    } else if pr.checks.state == ChecksState::Pending {
        "Checks are running"
    } else if pr.checks.state == ChecksState::Failing {
        "Checks are failing"
    } else if pr.review_decision == Some(ReviewDecision::ChangesRequested) {
        "Changes were requested"
    } else if pr.review_decision == Some(ReviewDecision::ReviewRequired) {
        "It needs an approving review"
    } else if checks_not_started(pr) {
        "Checks haven't run yet"
    } else {
        "GitHub can't merge it yet"
    };
    Some(reason.to_owned())
}

/// Name agent buttons with what they'll address: "Address comments (3)".
fn counted(actions: Vec<CallToAction>, count: u32) -> Vec<CallToAction> {
    actions
        .into_iter()
        .map(|action| match action {
            CallToAction::RunAction { name, action } => CallToAction::RunAction {
                name: format!("{name} ({count})"),
                action,
            },
            other @ (CallToAction::PreparePullRequest
            | CallToAction::OpenPullRequest { .. }
            | CallToAction::OpenSession { .. }
            | CallToAction::OpenWorkflowRun { .. }
            | CallToAction::StartSession
            | CallToAction::OpenIssueComment { .. }
            | CallToAction::RequestReview { .. }
            | CallToAction::Commit
            | CallToAction::CommitAndMerge { .. }
            | CallToAction::UpdatePullRequest
            | CallToAction::OpenPlace { .. }
            | CallToAction::OpenStream { .. }) => other,
        })
        .collect()
}

/// The first step leads when `primary`, so it does what the rule asks for; the
/// rest are alternatives.
fn lead(steps: impl IntoIterator<Item = NextStep>, primary: bool) -> Vec<NextStep> {
    let mut steps: Vec<_> = steps.into_iter().collect();
    if let Some(first) = steps.first_mut() {
        first.primary = primary;
        first.does_step |= primary;
    }
    steps
}

/// The Merge button, with what stops it or what it would leave behind.
fn merge_step(facts: &Facts<'_>, pr: &PullRequestSnapshot, left_behind: Option<&str>) -> NextStep {
    // While checks run, Merge asks GitHub to merge once they pass.
    let base_blocker = facts
        .base_pull_request
        .filter(|(_, state)| *state != PullRequestState::Merged)
        .map(|(number, state)| {
            if state == PullRequestState::Closed {
                format!("Base PR #{number} closed without merge")
            } else {
                format!("Wait for #{number} to merge")
            }
        });
    let waiting_for_github = facts.waiting_for_github();
    let when_ready = base_blocker.is_none() && !waiting_for_github && can_merge_when_ready(pr);
    // Merging lands GitHub's head, without the work here.
    let unavailable = if left_behind.is_some() {
        Some("Push your changes first".to_owned())
    } else if waiting_for_github {
        Some("GitHub doesn't show your push yet".to_owned())
    } else if let Some(reason) = base_blocker {
        Some(reason)
    } else if when_ready {
        pr.auto_merge.then(|| "Auto-merge is on".to_owned())
    } else {
        merge_blocker(pr)
    };
    NextStep {
        unavailable,
        caution: left_behind.map(|left| format!("#{} doesn't have your {left}.", pr.number)),
        ..step(run(
            if when_ready || pr.merge_queue_enabled {
                "Merge when ready"
            } else {
                "Merge"
            },
            Action::MergePullRequest {
                stream_id: facts.stream_id,
                method: None,
                leave_local_work: false,
                when_ready,
            },
        ))
    }
}

/// Your open pull request's steps: what the rule asks for, then asking people
/// to review it and merging it, which stays visible while GitHub can't.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These matches customize selected readiness rules and otherwise use the shared actions."
)]
/// `review`: Agent review buttons offered after the leading step.
fn pull_request_steps(
    facts: &Facts<'_>,
    readiness: &Readiness,
    pr: &PullRequestSnapshot,
    agents: Vec<CallToAction>,
    review: Vec<CallToAction>,
) -> Vec<NextStep> {
    let stream_id = facts.stream_id;
    let left_behind = facts
        .local_changes
        .as_ref()
        .and_then(|code| code.as_ref().ok())
        .copied()
        .and_then(local_work_left_behind);
    let merge = merge_step(facts, pr, left_behind);
    let review = review.into_iter().map(step);
    match readiness.rule {
        RuleId::PrReviewSyncPending => lead([step(post_review_replies(facts))], true),
        RuleId::PrDraft => {
            let mut steps = lead(
                [step(run(
                    "Ready for review",
                    Action::MarkPullRequestReady { stream_id },
                ))],
                true,
            );
            steps.extend(review);
            steps
        }
        RuleId::PrReadyToMerge => {
            let mut steps = lead([merge], true);
            steps.extend(review);
            steps
        }
        RuleId::PrAutoMerge | RuleId::PrMergeQueued => Vec::new(),
        rule => {
            let local = left_behind.map(|_| step(CallToAction::UpdatePullRequest));
            let (first, local) = match rule {
                RuleId::PrPushNeeded => (local.into_iter().collect(), None),
                RuleId::PrReviewCommentsOpen => (
                    counted(agents, open_threads(pr, facts.fixed_review_threads))
                        .into_iter()
                        .map(step)
                        .collect(),
                    local,
                ),
                // Waiting on them, asking them to look again is the step.
                RuleId::PrAwaitingReReview => (
                    re_review_requests(stream_id, pr)
                        .into_iter()
                        .map(|request| NextStep {
                            does_step: true,
                            ..step(request)
                        })
                        .chain(agents.into_iter().map(step))
                        .collect(),
                    local,
                ),
                // Never primary, but still the step.
                RuleId::PrAgentReviewNeeded => (
                    agents
                        .into_iter()
                        .map(|agent| NextStep {
                            does_step: true,
                            ..step(agent)
                        })
                        .collect(),
                    local,
                ),
                _ => (agents.into_iter().map(step).collect::<Vec<_>>(), local),
            };
            let primary = !first.is_empty()
                && readiness.category == ReadinessCategory::NeedsYou
                && rule != RuleId::PrAgentReviewNeeded;
            let mut steps = lead(first, primary);
            steps.extend(review);
            steps.extend(local);
            steps.push(NextStep {
                does_step: rule == RuleId::PrReviewNotRequested,
                ..step(CallToAction::RequestReview { number: pr.number })
            });
            steps.push(merge);
            steps
        }
    }
}

/// Asking whoever requested changes to look again: people through GitHub's
/// re-request, apps with the comment they answer to. Someone already asked
/// isn't asked again: GitHub lists a person as requested, and an app's ask is
/// a comment newer than the last push and its change request. Each comment
/// would start another review run.
fn re_review_requests(stream_id: StreamId, pr: &PullRequestSnapshot) -> Vec<CallToAction> {
    let (bots, people): (Vec<&String>, Vec<&String>) = pr
        .changes_requested_by
        .iter()
        .filter(|login| {
            !pr.review_requested_from
                .iter()
                .any(|requested| requested.eq_ignore_ascii_case(login))
        })
        .partition(|login| {
            pr.bot_reviewers
                .iter()
                .any(|bot| bot.eq_ignore_ascii_case(login))
        });
    let bots = bots.into_iter().filter(|bot| !re_review_asked_of(pr, bot));
    let people = (!people.is_empty()).then(|| {
        run(
            "Request re-review",
            Action::RequestReview {
                stream_id,
                number: pr.number,
                reviewers: people.into_iter().cloned().collect(),
            },
        )
    });
    people
        .into_iter()
        .chain(bots.map(|bot| {
            run(
                &format!("Ask {bot} to re-review"),
                Action::CommentOnPullRequest {
                    stream_id,
                    body: format!("@{bot} review"),
                },
            )
        }))
        .collect()
}

/// A `@<bot> review` comment came after the last pushed commit and after
/// `bot`'s change request.
fn re_review_asked_of(pr: &PullRequestSnapshot, bot: &str) -> bool {
    let ask = format!("@{bot} review");
    let since = pr
        .timeline
        .iter()
        .filter(|item| item.kind == crate::pulls::TimelineKind::Commit)
        .map(|item| item.occurred_at.as_str())
        .chain(
            pr.changes_requested_by
                .iter()
                .zip(&pr.changes_requested_at)
                .filter(|(by, _)| by.eq_ignore_ascii_case(bot))
                .map(|(_, at)| at.as_str()),
        )
        .filter_map(iso_millis)
        .max();
    pr.timeline.iter().any(|item| {
        item.kind == crate::pulls::TimelineKind::Comment
            && item.body.trim().eq_ignore_ascii_case(&ask)
            && iso_millis(&item.occurred_at).is_some_and(|at| since.is_none_or(|since| at > since))
    })
}

/// The stream header's Next Up buttons for the winning rule, across the stream
/// lifecycle from Build it through Merge. Agent buttons still come from enabled
/// person-started workflows; this decides their place among the others.
fn next_steps(
    facts: &Facts<'_>,
    readiness: &Readiness,
    catalog: Option<&crate::tasks::TaskCatalog>,
) -> Vec<NextStep> {
    let mut steps = rule_steps(facts, readiness, catalog);
    // Build it stays throughout Planning, beside whatever else is next. An
    // agent that's working finishes or stops first.
    let offered = matches!(
        readiness.rule,
        RuleId::NoIntent
            | RuleId::NoSessions
            | RuleId::Planning
            | RuleId::IssueBuilding
            | RuleId::SessionWatching
            | RuleId::ReadyToBuild
            | RuleId::Done
            | RuleId::Snoozed
            | RuleId::WorktreeBroken
    );
    if facts.planning == Planning::Open
        && !offered
        && readiness.from_stream.is_none()
        && !facts
            .sessions
            .iter()
            .any(|session| session.state.is_active())
    {
        steps.push(build_step(facts));
    }
    if let Some(RunActivity::ManualBuild {
        run_id,
        visit,
        review,
        ..
    }) = &facts.attached_run
        && readiness.from_stream.is_none()
        && !matches!(
            readiness.rule,
            RuleId::Done | RuleId::Snoozed | RuleId::WorktreeBroken
        )
        && !facts
            .sessions
            .iter()
            .any(|session| session.state.is_active())
    {
        // Without a GitHub remote, new work since a review is back at Build:
        // its review leads again too.
        let promote_primary = matches!(
            readiness.rule,
            RuleId::LocalReviewAvailable
                | RuleId::SessionFinished
                | RuleId::SessionReviewedChanges
                | RuleId::Nothing
        ) || (facts.local_only
            && readiness.rule == RuleId::LocalReReviewAvailable);
        if promote_primary {
            for existing in &mut steps {
                existing.primary = false;
            }
        }
        let (name, action) = crate::workflows::attached::ready_for_review(
            (*run_id, *visit),
            *review,
            facts.local_only,
            facts.default_agent,
        );
        let ready = NextStep {
            primary: promote_primary,
            ..step(CallToAction::RunAction {
                name,
                action: Box::new(action),
            })
        };
        if promote_primary {
            steps.insert(0, ready);
        } else {
            steps.push(ready);
        }
    }
    steps
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "These matches customize selected readiness rules and otherwise use the shared actions."
)]
fn rule_steps(
    facts: &Facts<'_>,
    readiness: &Readiness,
    catalog: Option<&crate::tasks::TaskCatalog>,
) -> Vec<NextStep> {
    let stream_id = facts.stream_id;
    let rule = readiness.rule;
    let agents = || {
        catalog.map_or_else(Vec::new, |catalog| {
            workflow_actions(
                stream_id,
                facts.repository_id,
                rule,
                &catalog.workflows,
                facts.default_agent,
            )
        })
    };
    let open_pull_request = facts
        .pull_requests
        .iter()
        .any(|pr| pr.state == PullRequestState::Open);
    let pr = match readiness.target {
        ReadinessTarget::PullRequest { number, .. } if readiness.from_stream.is_none() => {
            facts.pull_requests.iter().copied().find(|pr| {
                pr.number == number && pr.state == PullRequestState::Open && pr.is_yours()
            })
        }
        ReadinessTarget::WorkflowRun { .. }
        | ReadinessTarget::Session { .. }
        | ReadinessTarget::Sessions
        | ReadinessTarget::PullRequest { .. }
        | ReadinessTarget::PullRequests
        | ReadinessTarget::IssueComment { .. }
        | ReadinessTarget::PullRequestComment { .. }
        | ReadinessTarget::Worktree
        | ReadinessTarget::Intent
        | ReadinessTarget::Nothing => None,
    };
    match rule {
        RuleId::NoIntent => Vec::new(),
        RuleId::NoSessions | RuleId::Planning | RuleId::IssueBuilding | RuleId::ReadyToBuild => {
            planning_steps(facts)
        }
        RuleId::LocalReviewAvailable
        | RuleId::LocalReReviewAvailable
        | RuleId::LocalCommentsOpen
            if !open_pull_request =>
        {
            let agents = if rule == RuleId::LocalCommentsOpen {
                counted(agents(), facts.open_local_comments)
            } else {
                agents()
            };
            let primary = !agents.is_empty();
            let mut steps = lead(agents.into_iter().map(step), primary);
            steps.push(commit_step(facts));
            if facts.local_only {
                steps.extend(commit_and_merge_step(facts));
            } else {
                steps.push(step(CallToAction::PreparePullRequest));
            }
            steps
        }
        RuleId::LocalReadyToCommit => lead([commit_step(facts)], true),
        RuleId::LocalReadyToMerge | RuleId::LocalMerged => local_merge_steps(facts, readiness.rule),
        RuleId::PrReadyToCreate => lead(
            [step(CallToAction::PreparePullRequest), commit_step(facts)],
            true,
        ),
        _ => {
            if let Some(pr) = pr {
                // Your pull request no agent has reviewed can get one beside
                // whatever leads, however it was opened.
                let review = if facts.agent_review.is_none() && rule != RuleId::PrAgentReviewNeeded
                {
                    catalog.map_or_else(Vec::new, |catalog| {
                        workflow_actions(
                            stream_id,
                            facts.repository_id,
                            RuleId::PrAgentReviewNeeded,
                            &catalog.workflows,
                            facts.default_agent,
                        )
                    })
                } else {
                    Vec::new()
                };
                return pull_request_steps(facts, readiness, pr, agents(), review);
            }
            // A pull request's next action already links to it in its label.
            let links = matches!(readiness.target, ReadinessTarget::PullRequest { .. });
            // Every way to handle a comment or a workflow's result does the step.
            let does_step = matches!(
                readiness.target,
                ReadinessTarget::IssueComment { .. }
                    | ReadinessTarget::PullRequestComment { .. }
                    | ReadinessTarget::WorkflowRun { .. }
            );
            let actions = calls_to_action(facts, rule, &readiness.target, catalog)
                .into_iter()
                .filter(|action| !(links && matches!(action, CallToAction::OpenPullRequest { .. })))
                .map(|action| NextStep {
                    does_step,
                    ..step(action)
                });
            lead(actions, readiness.category == ReadinessCategory::NeedsYou)
        }
    }
}

/// The buttons for a step that needs you when the stream's workflow has no
/// action for it: readiness's own, or else the place to do it. Never empty.
pub(crate) fn step_buttons(readiness: &Readiness) -> Vec<NextStep> {
    let own: Vec<_> = readiness
        .actions
        .iter()
        .filter(|offered| offered.does_step)
        .cloned()
        .collect();
    if own.is_empty() {
        vec![step(where_to_do_it(readiness))]
    } else {
        own
    }
}

fn open_place(name: &str, place: StreamPlace) -> CallToAction {
    CallToAction::OpenPlace {
        name: name.to_owned(),
        place,
    }
}

/// Where a step is done when no button does it. Every rule is listed, with no
/// catch-all, so a new one can't be added without deciding this.
fn where_to_do_it(readiness: &Readiness) -> CallToAction {
    let code = || open_place("Open Code", StreamPlace::Code);
    let workflow = || open_place("Open Workflow", StreamPlace::Workflow);
    match readiness.rule {
        // Its threads, comments and changes are in Code.
        RuleId::PrChangesRequested
        | RuleId::PrReviewCommentsOpen
        | RuleId::PrReviewSyncPending
        | RuleId::PrPushNeeded
        | RuleId::PrReadyToCreate
        | RuleId::LocalReadyToCommit
        | RuleId::LocalReadyToMerge
        | RuleId::LocalMerged
        | RuleId::LocalReviewAvailable
        | RuleId::LocalReReviewAvailable
        | RuleId::LocalChangesUncommitted
        | RuleId::LocalCommentsOpen => code(),
        RuleId::WorktreeBroken => open_place("Open worktree", StreamPlace::Worktree),
        // GitHub has the conflict editor, check logs, queue and review form.
        RuleId::PrConflicts
        | RuleId::PrChecksFailing
        | RuleId::PrDraft
        | RuleId::PrChecksNotStarted
        | RuleId::PrChecksPending
        | RuleId::PrAwaitingReReview
        | RuleId::PrAutoMerge
        | RuleId::PrMergeQueued
        | RuleId::PrMergeQueueRejected
        | RuleId::PrReadyToMerge
        | RuleId::PrAwaitingReview
        | RuleId::PrReviewNotRequested
        | RuleId::PrReviewRequestedFromYou
        | RuleId::PrChangedSinceYourReview
        | RuleId::PrWaitingForChanges
        | RuleId::PrYouApproved
        | RuleId::PrNotYours
        | RuleId::PrMergeBlocked
        | RuleId::PrBaseNotMerged
        | RuleId::PrMerged
        | RuleId::PrClosed
        | RuleId::PrReviewAvailable
        | RuleId::PrReReviewAvailable
        | RuleId::PrBranchUpdateAvailable => {
            if let ReadinessTarget::PullRequest { number, url, .. } = &readiness.target {
                CallToAction::OpenPullRequest {
                    number: *number,
                    url: url.clone(),
                }
            } else {
                workflow()
            }
        }
        RuleId::ApprovalPending
        | RuleId::SessionNeedsInput
        | RuleId::SessionWorking
        | RuleId::SessionFailed
        | RuleId::AgentReviewFailed
        | RuleId::SessionFinished
        | RuleId::AgentReviewFinished
        | RuleId::SessionReviewedChanges
        | RuleId::SessionInterrupted => {
            if let ReadinessTarget::Session { session_id, .. } = readiness.target {
                CallToAction::OpenSession { session_id }
            } else {
                workflow()
            }
        }
        RuleId::IssueCommentAwaitsYou | RuleId::PrCommentAwaitsYou => {
            open_place("Open Activity", StreamPlace::Activity)
        }
        // Another workflow, or a different step of this one, can do these.
        RuleId::PrAgentReviewNeeded
        | RuleId::PrAgentReReviewNeeded
        | RuleId::WorkflowStopped
        // The rest never need you, or always offer their own step.
        | RuleId::WorkflowWorking
        | RuleId::WorkflowResult
        | RuleId::AutomationFinding
        | RuleId::AutomationUnresolved
        | RuleId::Done
        | RuleId::Snoozed
        | RuleId::Planning
        | RuleId::IssueBuilding
        | RuleId::SessionWatching
        | RuleId::NoIntent
        | RuleId::ReadyToBuild
        | RuleId::NoSessions
        | RuleId::UnreadUpdates
        | RuleId::Nothing => workflow(),
    }
}

/// How many active descendants are in each urgent category.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReadinessCounts {
    pub needs_you: u32,
    pub working: u32,
    pub waiting: u32,
}

impl ReadinessCounts {
    pub(crate) fn add(&mut self, category: ReadinessCategory) {
        match category {
            ReadinessCategory::NeedsYou => self.needs_you += 1,
            ReadinessCategory::Working => self.working += 1,
            ReadinessCategory::Waiting => self.waiting += 1,
            ReadinessCategory::Quiet | ReadinessCategory::Done => {}
        }
    }
}

#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent fact about the session"
)]
pub(crate) struct SessionFact {
    pub task: Option<AgentTask>,
    pub current_turn_id: Option<String>,
    pub pending_approval_ids: Vec<crate::ids::ApprovalId>,
    pub id: SessionId,
    pub provider: SessionProvider,
    pub state: SessionState,
    pub pending_approvals: u32,
    /// At least one turn has finished, so there's a result to look at.
    pub has_result: bool,
    /// A person marked the latest finished turn as reviewed.
    pub reviewed: bool,
    /// The session changed files at some point.
    pub changed_files: bool,
    /// The pull request it reviewed, when started for a pull-request review task.
    pub reviews: Option<u32>,
    /// What it's doing now, in a few words, from its latest transcript item
    /// (only read while it works).
    pub doing: Option<String>,
    /// It waits for events, and MergeTray wakes it.
    pub watching: bool,
}

/// The pull request a session reviews, when started for a pull-request review task.
pub(crate) fn reviewed_pull_request(task: Option<&AgentTask>) -> Option<u32> {
    match task? {
        AgentTask::ReviewPullRequest { number }
        | AgentTask::Definition {
            number,
            purpose: crate::prompts::AgentTaskKind::ReviewPullRequest,
            ..
        } => Some(*number),
        AgentTask::AddressComments { .. }
        | AgentTask::LocalReview { .. }
        | AgentTask::PreparePullRequest { .. }
        | AgentTask::AutomationTask { .. }
        | AgentTask::Definition { .. }
        | AgentTask::MergeBaseBranch { .. }
        | AgentTask::RebaseBranch { .. }
        | AgentTask::ResolveMergeConflicts { .. }
        | AgentTask::AddressReview { .. }
        | AgentTask::FixFailingChecks { .. } => None,
    }
}

/// Fresh code facts for the stream currently being viewed. Lists do not run Git.
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent facts about the worktree and its pull request."
)]
pub(crate) struct LocalChangesFact {
    pub has_commits: bool,
    pub dirty: bool,
    pub review: LocalReviewState,
    /// With an open pull request: the worktree's head isn't the one pushed.
    pub unpushed: bool,
    /// GitHub still reports the pull request as it was before the last push,
    /// so its checks, approvals and merge state are about an older commit.
    pub waiting_for_github: bool,
    /// GitHub reports the last push but hasn't queued its checks yet, though
    /// the head before it had some.
    pub waiting_for_checks: bool,
}

/// The agent's latest review posted to the stream's pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentReviewFact {
    /// The head it reviewed. A push past it asks for a re-review.
    pub head_sha: String,
    pub approved: bool,
}

/// What the stream knows about its own pull request besides GitHub's
/// snapshot. Rules that need it stay quiet without it.
#[derive(Debug, Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent facts about the worktree and its pull request."
)]
pub(crate) struct PullRequestWork<'a> {
    /// Uncommitted changes in the worktree.
    pub dirty: bool,
    /// Commits the pull request doesn't have.
    pub unpushed: bool,
    /// GitHub's snapshot is from before the last push.
    pub waiting_for_github: bool,
    /// GitHub has the last push, but not yet the checks it should run.
    pub waiting_for_checks: bool,
    /// The latest local review against the worktree as it is now.
    pub local_review: Option<LocalReviewState>,
    pub agent_review: Option<&'a AgentReviewFact>,
    /// Open threads for agent findings closed here, which the re-review resolves.
    pub rereview_threads: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LocalReviewState {
    Missing,
    Running,
    Current,
    Outdated,
    Incomplete,
    Failed,
}

/// Whether a stream is being planned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Planning {
    No,
    Open,
    /// An Issue stream, which always plans and never builds.
    Issue,
}

/// Everything the rules look at for one stream.
#[derive(Debug, Clone)]
pub(crate) struct Facts<'a> {
    pub default_agent: SessionProvider,
    pub local_changes: Option<Result<LocalChangesFact, String>>,
    pub workflow_results: Vec<WorkflowResultFact>,
    /// What the stream's attached workflow is doing, unless it's waiting at a
    /// step that's normally a person's.
    pub attached_run: Option<RunActivity>,
    pub stream_id: StreamId,
    pub attention: Attention,
    pub repository_id: Option<crate::ids::RepositoryId>,
    pub has_repository: bool,
    /// The stream's repository has no GitHub remote, so its work is
    /// committed and merged locally instead of through a pull request.
    pub local_only: bool,
    /// The repository's main branch, which local work merges into.
    pub default_branch: &'a str,
    /// The main branch a person merged the stream into locally. Like a
    /// merged pull request, that finishes its work.
    pub merged_locally: Option<&'a str>,
    /// Whether the stream has a title of its own, not "Untitled stream".
    /// A title is enough context to start building.
    pub has_title: bool,
    /// The stream's Workflow is at Planning, so starting from the intent
    /// plans instead of building.
    pub planning: Planning,
    pub intent: &'a str,
    pub environment: Option<EnvironmentHealth>,
    /// Newest first. Ended sessions are left out: nothing more to do in them.
    pub sessions: Vec<SessionFact>,
    pub pull_requests: Vec<&'a PullRequestSnapshot>,
    /// Comments on linked issues still waiting for the person, oldest first.
    pub awaiting_comments: Vec<AwaitingComment>,
    /// Required sub-streams still open; closing waits for them.
    pub open_work: u32,
    /// An Issue's newest Delivery sub-stream, neither snoozed nor done.
    pub open_delivery: Option<StreamId>,
    /// An Issue's open sub-stream at any depth, neither snoozed nor done:
    /// its newest open Delivery, else its nearest open sub-stream.
    pub open_sub_stream: Option<StreamId>,
    pub open_local_comments: u32,
    /// Open threads on the stream's pull request for agent comments closed
    /// here: posting the re-review of the fixes resolves them.
    pub fixed_review_threads: u32,
    /// The ones for agent findings, which posting the re-review resolves.
    /// GitHub threads closed here are resolved by syncing instead.
    pub rereview_threads: u32,
    /// What's written here for GitHub's review threads and not posted.
    pub waiting_to_post: WaitingToPost,
    pub agent_review: Option<AgentReviewFact>,
    /// The observed base PR for the primary pull request, if stacked.
    pub base_pull_request: Option<(u32, PullRequestState)>,
    /// Comments on the stream's open pull requests still waiting for the
    /// person, oldest first.
    pub awaiting_pr_comments: Vec<AwaitingPrComment>,
}

/// A candidate produced by the unified readiness/status engine.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub readiness: Readiness,
    pub suppressed: bool,
    pub priority: u8,
}

impl Candidate {
    const fn active(readiness: Readiness) -> Self {
        let priority = readiness.rule.priority();
        Self {
            readiness,
            suppressed: false,
            priority,
        }
    }

    const fn with_suppression(readiness: Readiness, suppressed: bool) -> Self {
        let priority = readiness.rule.priority();
        Self {
            readiness,
            suppressed,
            priority,
        }
    }
}

/// Replies and resolutions made here that GitHub's review threads don't have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WaitingToPost {
    pub replies: u32,
    /// Threads closed here and still open there. A won't-fix counts once it
    /// has a reason.
    pub resolutions: u32,
}

impl WaitingToPost {
    /// What posting does; replies' threads are resolved along with them.
    fn label(self) -> Option<String> {
        if self.replies > 0 {
            Some(format!("Post {}", plural(self.replies, "reply", "replies")))
        } else if self.resolutions > 0 {
            Some(format!(
                "Resolve {}",
                plural(self.resolutions, "thread", "threads")
            ))
        } else {
            None
        }
    }
}

impl Facts<'_> {
    /// Rules for one of the stream's open pull requests, with what it knows.
    fn pull_request_rules(&self, pr: &PullRequestSnapshot, out: &mut Vec<Readiness>) {
        let work = self.pull_request_work();
        let has_local_work = work.dirty || work.unpushed;
        if pr.is_yours() && work.waiting_for_github && !has_local_work {
            self.github_review_sync_rule(pr, out);
            out.push(result(
                ReadinessCategory::Waiting,
                format!("Wait for GitHub to show your push to #{}", pr.number),
                RuleId::PrMergeBlocked,
                ReadinessTarget::PullRequest {
                    number: pr.number,
                    url: pr.url.clone(),
                    can_merge: false,
                    merge_queue_enabled: pr.merge_queue_enabled,
                },
            ));
            return;
        }
        let base = self
            .pull_requests
            .first()
            .is_some_and(|first| first.number == pr.number)
            .then_some(self.base_pull_request)
            .flatten();
        // GitHub hears that comments are fixed once it has the fixes, and
        // Update PR posts the replies with them.
        if !(pr.is_yours() && has_local_work) {
            self.github_review_sync_rule(pr, out);
        }
        pull_request_rules_with(pr, Some(work), self.fixed_review_threads, base, out);
    }

    /// Whether GitHub's snapshot of the pull request is from before the last
    /// push here.
    pub(crate) fn waiting_for_github(&self) -> bool {
        self.pull_request_work().waiting_for_github
    }

    pub(crate) fn github_review_sync_rule(
        &self,
        pr: &PullRequestSnapshot,
        out: &mut Vec<Readiness>,
    ) {
        if let Some(label) = self.waiting_to_post.label() {
            out.push(result(
                ReadinessCategory::NeedsYou,
                format!("{label} on #{}", pr.number),
                RuleId::PrReviewSyncPending,
                ReadinessTarget::PullRequest {
                    number: pr.number,
                    url: pr.url.clone(),
                    can_merge: false,
                    merge_queue_enabled: pr.merge_queue_enabled,
                },
            ));
        }
    }

    fn pull_request_work(&self) -> PullRequestWork<'_> {
        let code = self
            .local_changes
            .as_ref()
            .and_then(|code| code.as_ref().ok());
        PullRequestWork {
            dirty: code.is_some_and(|code| code.dirty),
            unpushed: code.is_some_and(|code| code.unpushed),
            waiting_for_github: code.is_some_and(|code| code.waiting_for_github),
            waiting_for_checks: code.is_some_and(|code| code.waiting_for_checks),
            local_review: code.map(|code| code.review),
            agent_review: self.agent_review.as_ref(),
            rereview_threads: self.rereview_threads,
        }
    }
}

/// A comment someone else left on a linked GitHub issue after it was linked,
/// that the person hasn't answered, marked done, or snoozed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwaitingComment {
    pub link_id: crate::ids::LinkId,
    pub comment_id: String,
    pub number: u32,
    pub author: String,
    pub url: String,
}

/// A comment someone else left on the stream's open pull request that the
/// person hasn't answered or dismissed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AwaitingPrComment {
    pub number: u32,
    pub comment_id: String,
    pub author: String,
    pub url: String,
}

/// Something written on a pull request, for deciding what's been answered.
struct Written<'a> {
    at: i64,
    id: Option<&'a str>,
    author: Option<&'a str>,
    url: Option<&'a str>,
    /// `None` when the snapshot predates knowing who wrote it.
    yours: Option<bool>,
    bot: bool,
    /// It asks for an answer: a timeline comment, a review that only
    /// comments and says something, or a reply in a thread no other rule
    /// covers.
    asks: bool,
}

fn written(pr: &PullRequestSnapshot) -> Vec<Written<'_>> {
    use crate::pulls::TimelineKind;
    let mut out = Vec::new();
    for item in &pr.timeline {
        let asks = match item.kind {
            TimelineKind::Comment => true,
            TimelineKind::Review => {
                item.review_state == Some(ReviewState::Commented) && !item.body.trim().is_empty()
            }
            TimelineKind::Commit
            | TimelineKind::Merged
            | TimelineKind::RemovedFromMergeQueue
            | TimelineKind::Closed
            | TimelineKind::Reopened
            | TimelineKind::ReadyForReview
            | TimelineKind::ConvertedToDraft
            | TimelineKind::ReviewRequested
            | TimelineKind::Deployed
            | TimelineKind::Other => continue,
        };
        if let Some(at) = iso_millis(&item.occurred_at) {
            out.push(Written {
                at,
                id: item.id.as_deref(),
                author: item.actor.as_deref(),
                url: item.url.as_deref(),
                yours: item.viewer_did_author,
                bot: item.actor_is_bot,
                asks,
            });
        }
    }
    for thread in &pr.review_threads {
        // Open threads on your pull request ask for their own answer.
        let covered = pr.is_yours() && !thread.resolved;
        for (index, comment) in thread.thread_comments.iter().enumerate() {
            if let Some(at) = iso_millis(&comment.created_at) {
                out.push(Written {
                    at,
                    id: Some(comment.id.as_str()),
                    author: comment.author.as_deref(),
                    url: comment.url.as_deref(),
                    yours: comment.viewer_did_author,
                    bot: comment.author_is_bot,
                    asks: index > 0 && !covered,
                });
            }
        }
    }
    out
}

/// Comments on an open pull request still waiting for the person: written by
/// someone else (not an app) after the pull request was attached, with no
/// later comment, review or reply of theirs, no session started after it, and
/// not dismissed. On someone else's pull request, only what came after the
/// person took part. Viewing never answers one.
pub(crate) fn awaiting_pr_comments(
    pr: &PullRequestSnapshot,
    attached: crate::time::Timestamp,
    dismissed: &[String],
    work_started: Option<crate::time::Timestamp>,
) -> Vec<AwaitingPrComment> {
    if pr.state != PullRequestState::Open {
        return Vec::new();
    }
    let all = written(pr);
    let mut waiting: Vec<_> = all
        .iter()
        .filter(|item| {
            item.asks
                && item.yours == Some(false)
                && !item.bot
                && item.at > attached.as_millis()
                && work_started.is_none_or(|started| started.as_millis() <= item.at)
                && item.id.is_some_and(|id| !dismissed.iter().any(|d| d == id))
                && !all
                    .iter()
                    .any(|other| other.yours == Some(true) && other.at > item.at)
                && (pr.is_yours()
                    || all
                        .iter()
                        .any(|other| other.yours == Some(true) && other.at < item.at))
        })
        .collect();
    waiting.sort_by_key(|item| item.at);
    waiting
        .into_iter()
        .filter_map(|item| {
            Some(AwaitingPrComment {
                number: pr.number,
                comment_id: item.id?.to_owned(),
                author: item.author.unwrap_or("ghost").to_owned(),
                url: item.url.unwrap_or(&pr.url).to_owned(),
            })
        })
        .collect()
}

/// You commented, reviewed or replied after every outstanding change request:
/// it's the reviewers' turn.
fn replied_since_changes_requested(pr: &PullRequestSnapshot) -> bool {
    let Some(requested) = pr
        .changes_requested_at
        .iter()
        .map(|at| iso_millis(at))
        .collect::<Option<Vec<_>>>()
        .and_then(|times| times.into_iter().max())
    else {
        return false;
    };
    written(pr)
        .iter()
        .any(|item| item.yours == Some(true) && item.at > requested)
}

fn iso_millis(iso: &str) -> Option<i64> {
    iso.parse::<jiff::Timestamp>()
        .ok()
        .map(jiff::Timestamp::as_millisecond)
}

/// The comments on `link` still waiting for the person: posted by someone else
/// after the issue was linked, with no reply of theirs after it, no work
/// started after it in the stream or its sub-streams, not marked done, and
/// not snoozed (a snooze until a newer comment wakes when one comes).
pub(crate) fn awaiting_comments(
    link: &crate::domain::StreamLink,
    states: &[crate::domain::CommentState],
    now: crate::time::Timestamp,
    work_started: Option<crate::time::Timestamp>,
) -> Vec<AwaitingComment> {
    let crate::domain::LinkedSource::GithubIssue { issue, snapshot } = &link.source else {
        return Vec::new();
    };
    let linked = link.created_at.as_millis();
    let comments: Vec<_> = snapshot
        .comments
        .iter()
        .filter_map(|comment| iso_millis(&comment.created_at).map(|at| (at, comment)))
        .collect();
    comments
        .iter()
        .filter_map(|&(at, comment)| {
            let id = comment.id.as_ref()?;
            if comment.viewer_did_author || at <= linked {
                return None;
            }
            // Starting work after it, a session or a sub-stream, answers it too.
            if work_started.is_some_and(|started| started.as_millis() > at) {
                return None;
            }
            if comments
                .iter()
                .any(|&(later, other)| later > at && other.viewer_did_author)
            {
                return None;
            }
            let state = states
                .iter()
                .find(|state| state.link_id == link.id && &state.comment_id == id);
            if let Some(state) = state {
                if state.done_at.is_some() {
                    return None;
                }
                // "Until a newer comment" wakes on a comment posted after
                // both this comment and the snooze.
                let asleep = state.snoozed
                    && if let Some(until) = state.snoozed_until {
                        until.as_millis() > now.as_millis()
                    } else {
                        let since = state
                            .snoozed_at
                            .map_or(at, |snoozed| snoozed.as_millis().max(at));
                        !comments
                            .iter()
                            .any(|&(later, other)| later > since && !other.viewer_did_author)
                    };
                if asleep {
                    return None;
                }
            }
            Some(AwaitingComment {
                link_id: link.id,
                comment_id: id.clone(),
                number: issue.number,
                author: comment.author.clone().unwrap_or_else(|| "ghost".to_owned()),
                url: comment.url.clone().unwrap_or_else(|| snapshot.url.clone()),
            })
        })
        .collect()
}

pub(crate) fn result(
    category: ReadinessCategory,
    next_action: String,
    rule: RuleId,
    target: ReadinessTarget,
) -> Readiness {
    Readiness {
        explanation: ReadinessExplanation::default(),
        category,
        next_action,
        actions: Vec::new(),
        rule,
        target,
        from_stream: None,
    }
}

/// Rules for one open pull request, most urgent first.
pub(crate) fn pull_request_rules(pr: &PullRequestSnapshot, out: &mut Vec<Readiness>) {
    pull_request_rules_with(pr, None, 0, None, out);
}

/// Rules for one open pull request, with what the stream knows about it.
fn pull_request_rules_with(
    pr: &PullRequestSnapshot,
    work: Option<PullRequestWork<'_>>,
    fixed: u32,
    base: Option<(u32, PullRequestState)>,
    out: &mut Vec<Readiness>,
) {
    if pr.is_yours() {
        your_pull_request_rules(pr, work, fixed, base, out);
    } else {
        their_pull_request_rules(pr, out);
    }
}

/// Whether GitHub would merge the pull request right now: it's open, not a
/// draft, and its merge state isn't blocked, behind, dirty, or unknown.
pub(crate) fn can_merge(pr: &PullRequestSnapshot) -> bool {
    pr.state == PullRequestState::Open
        && !pr.is_draft
        && !pr.in_merge_queue
        && !pr.head_sha.is_empty()
        && pr.mergeable == Mergeability::Mergeable
        && !matches!(
            pr.review_decision,
            Some(ReviewDecision::ReviewRequired | ReviewDecision::ChangesRequested)
        )
        && matches!(pr.checks.state, ChecksState::Passing | ChecksState::None)
        && matches!(pr.merge_state.as_str(), "clean" | "has_hooks" | "unstable")
}

/// Whether GitHub's auto-merge can take it from here: open, out of draft,
/// free of conflicts, and only waiting on checks that are still running.
pub(crate) fn can_merge_when_ready(pr: &PullRequestSnapshot) -> bool {
    pr.state == PullRequestState::Open
        && !pr.is_draft
        && !pr.in_merge_queue
        && !pr.head_sha.is_empty()
        && pr.mergeable != Mergeability::Conflicting
        && pr.checks.state == ChecksState::Pending
}

/// Merging is blocked on GitHub even though mergeability is known, no review
/// threads or reviews are blocking, and no checks have reported yet.
fn checks_not_started(pr: &PullRequestSnapshot) -> bool {
    pr.state == PullRequestState::Open
        && !pr.is_draft
        && !pr.in_merge_queue
        && pr.mergeable == Mergeability::Mergeable
        && pr.checks.state == ChecksState::None
        && pr.merge_state == "blocked"
        && pr.unresolved_threads == 0
        && !matches!(
            pr.review_decision,
            Some(ReviewDecision::ReviewRequired | ReviewDecision::ChangesRequested)
        )
}

/// Your own pull request: fix what blocks it, then merge it.
/// `fixed`: open threads for agent comments already closed here.
fn your_pull_request_rules(
    pr: &PullRequestSnapshot,
    work: Option<PullRequestWork<'_>>,
    fixed: u32,
    base: Option<(u32, PullRequestState)>,
    out: &mut Vec<Readiness>,
) {
    use ReadinessCategory::{NeedsYou, Waiting};
    let n = pr.number;
    let base_blocks = base.is_some_and(|(_, state)| state != PullRequestState::Merged);
    let waiting_for_github = work.is_some_and(|work| work.waiting_for_github);
    let waiting_for_checks = work.is_some_and(|work| work.waiting_for_checks);
    let has_local_work = work.is_some_and(|work| work.dirty || work.unpushed);
    // Merging lands GitHub's head, without the work here.
    let mergeable_now = can_merge(pr)
        && !base_blocks
        && !waiting_for_github
        && !waiting_for_checks
        && !has_local_work;
    let target = ReadinessTarget::PullRequest {
        number: n,
        url: pr.url.clone(),
        can_merge: mergeable_now,
        merge_queue_enabled: pr.merge_queue_enabled,
    };
    let changes_requested = !pr.changes_requested_by.is_empty()
        || pr.review_decision == Some(ReviewDecision::ChangesRequested);
    let approved = !changes_requested && pr.approved_by_a_person();
    let agent_review = work.and_then(|work| work.agent_review);
    // An approval doesn't cover fixes made here since.
    let agent_approved = !changes_requested
        && !local_fixes(pr, work)
        && agent_review.is_some_and(|review| review.approved && review.head_sha == pr.head_sha);
    let start_len = out.len();
    let mut push = |category, action: String, rule: RuleId| {
        out.push(result(category, action, rule, target.clone()));
    };

    if pr.mergeable == Mergeability::Conflicting {
        push(
            NeedsYou,
            format!("Resolve merge conflicts on #{n}"),
            RuleId::PrConflicts,
        );
    }
    if pr.checks.state == ChecksState::Failing {
        push(
            NeedsYou,
            format!("A check failed on #{n}"),
            RuleId::PrChecksFailing,
        );
    }
    // Once fixes are pushed and review threads are resolved, it's the reviewers' turn.
    // Replying to the request hands it back too.
    let changes_pushed = changes_requested
        && (pr.pushed_since_changes_requested() || replied_since_changes_requested(pr))
        && pr.unresolved_threads == 0;
    let open_threads = open_threads(pr, fixed);
    if open_threads > 0 && !changes_requested && !local_fixes(pr, work) {
        let count = open_threads;
        push(
            NeedsYou,
            format!(
                "Address {count} review {} on #{n}",
                if count == 1 { "comment" } else { "comments" }
            ),
            RuleId::PrReviewCommentsOpen,
        );
    }
    // Fixes made here answer the request: pushing them is the step.
    if changes_requested && !changes_pushed && !has_local_work {
        push(
            NeedsYou,
            format!("Address requested changes on #{n}"),
            RuleId::PrChangesRequested,
        );
    }
    for (label, rule) in your_pull_request_moves(pr, work, fixed, approved, changes_requested) {
        push(NeedsYou, label, rule);
    }
    if pr.in_merge_queue {
        push(
            Waiting,
            format!("#{n} is in the merge queue"),
            RuleId::PrMergeQueued,
        );
        return;
    }
    your_pr_review_and_merge_rules(
        pr,
        target,
        base,
        PrReviewFlags {
            base_blocks,
            mergeable_now,
            approved,
            agent_approved,
            changes_requested,
            changes_pushed,
            waiting_for_checks,
        },
        start_len,
        out,
    );
}

#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Precomputed PR state flags passed from your_pull_request_rules."
)]
struct PrReviewFlags {
    base_blocks: bool,
    mergeable_now: bool,
    approved: bool,
    agent_approved: bool,
    changes_requested: bool,
    changes_pushed: bool,
    /// Just pushed, and its checks aren't queued yet.
    waiting_for_checks: bool,
}

fn your_pr_review_and_merge_rules(
    pr: &PullRequestSnapshot,
    target: ReadinessTarget,
    base: Option<(u32, PullRequestState)>,
    flags: PrReviewFlags,
    start_len: usize,
    out: &mut Vec<Readiness>,
) {
    use ReadinessCategory::{NeedsYou, Waiting};
    let n = pr.number;
    let checks_pending = pr.checks.state == ChecksState::Pending || flags.waiting_for_checks;
    if pr.checks.state == ChecksState::Pending {
        out.push(result(
            Waiting,
            format!("Checks running on #{n}"),
            RuleId::PrChecksPending,
            target.clone(),
        ));
    } else if flags.waiting_for_checks {
        out.push(result(
            Waiting,
            format!("Waiting for checks to start on #{n}"),
            RuleId::PrChecksPending,
            target.clone(),
        ));
    }
    let needs_checks_started =
        !flags.changes_requested && !flags.base_blocks && !checks_pending && checks_not_started(pr);
    if needs_checks_started {
        out.push(result(
            NeedsYou,
            format!("Start checks on #{n}"),
            RuleId::PrChecksNotStarted,
            target.clone(),
        ));
    }
    if flags.changes_pushed {
        out.push(result(
            Waiting,
            format!(
                "Wait for {} to re-review #{n}",
                reviewers(&pr.changes_requested_by, &pr.bot_reviewers)
            ),
            RuleId::PrAwaitingReReview,
            target.clone(),
        ));
    }
    if let Some((base_number, base_state)) =
        base.filter(|(_, state)| *state != PullRequestState::Merged)
    {
        let closed = base_state == PullRequestState::Closed;
        out.push(result(
            if closed { NeedsYou } else { Waiting },
            if closed {
                format!("Resolve base PR #{base_number} closed without merge")
            } else {
                format!("Wait for #{base_number} to merge")
            },
            RuleId::PrBaseNotMerged,
            target.clone(),
        ));
    }
    if !flags.changes_pushed
        && let Some((category, label, rule)) = ready_to_merge(
            pr,
            flags.mergeable_now,
            flags.approved,
            flags.agent_approved,
        )
    {
        out.push(result(category, label, rule, target.clone()));
    }
    if !pr.review_requested_from.is_empty() {
        out.push(result(
            Waiting,
            format!(
                "Wait for {} to review #{n}",
                reviewers(&pr.review_requested_from, &pr.review_requested_from_bots)
            ),
            RuleId::PrAwaitingReview,
            target.clone(),
        ));
    } else if !pr.is_draft
        && !flags.approved
        && !flags.changes_requested
        && !checks_pending
        && !needs_checks_started
        && !can_merge(pr)
    {
        out.push(result(
            NeedsYou,
            format!("Request review on #{n}"),
            RuleId::PrReviewNotRequested,
            target.clone(),
        ));
    }
    if !flags.mergeable_now && !flags.base_blocks && out.len() == start_len {
        out.push(result(
            Waiting,
            format!("Wait for merge eligibility on #{n}"),
            RuleId::PrMergeBlocked,
            target,
        ));
    }
}

fn merge_queue_rejection_label(pr: &PullRequestSnapshot) -> Option<String> {
    let rejection = pr.merge_queue_rejection()?;
    let n = pr.number;
    Some(
        rejection
            .merge_queue_removal_reason
            .as_deref()
            .filter(|reason| !reason.is_empty())
            .map_or_else(
                || format!("#{n} was removed from the merge queue"),
                |reason| {
                    format!(
                        "#{n} was removed from the merge queue ({})",
                        reason.replace('_', " ")
                    )
                },
            ),
    )
}

/// Eligible to merge on GitHub, with no pending reviewers: merge it, or wait
/// for auto-merge.
fn ready_to_merge(
    pr: &PullRequestSnapshot,
    mergeable_now: bool,
    approved: bool,
    agent_approved: bool,
) -> Option<(ReadinessCategory, String, RuleId)> {
    let n = pr.number;
    if !mergeable_now || (!pr.review_requested_from.is_empty() && !pr.auto_merge) {
        return None;
    }
    Some(if pr.auto_merge {
        (
            ReadinessCategory::Waiting,
            format!("Wait for auto-merge of #{n}"),
            RuleId::PrAutoMerge,
        )
    } else if approved {
        (
            ReadinessCategory::NeedsYou,
            format!("#{n} · approved, checks passing"),
            RuleId::PrReadyToMerge,
        )
    } else if agent_approved {
        (
            ReadinessCategory::NeedsYou,
            format!("#{n} · agent approved, checks passing"),
            RuleId::PrReadyToMerge,
        )
    } else {
        (
            ReadinessCategory::NeedsYou,
            format!("Merge #{n}"),
            RuleId::PrReadyToMerge,
        )
    })
}

/// What your pull request asks of you from the stream's side: check the
/// draft, push what's here, and get an agent's review of the head. The
/// agent's review counts while the head it reviewed is the head; a person's
/// verdict (`approved` or `changes_requested`) settles it too. Fixes for
/// requested changes are pushed as they are: the reviewer re-reviews them.
fn your_pull_request_moves(
    pr: &PullRequestSnapshot,
    work: Option<PullRequestWork<'_>>,
    fixed: u32,
    approved: bool,
    changes_requested: bool,
) -> Vec<(String, RuleId)> {
    let reviewed = approved || changes_requested;
    let n = pr.number;
    let mut moves = Vec::new();
    if pr.is_draft && pr.checks.state != ChecksState::Failing {
        moves.push((
            format!("Check the draft of #{n}, then mark it ready"),
            RuleId::PrDraft,
        ));
    }
    if let Some(label) = merge_queue_rejection_label(pr) {
        moves.push((label, RuleId::PrMergeQueueRejected));
    }
    let Some(work) = work else {
        return moves;
    };
    if !changes_requested && local_fixes(pr, Some(work)) {
        moves.push((
            format!("Re-review your fixes to #{n} with the agent"),
            RuleId::PrAgentReReviewNeeded,
        ));
        return moves;
    }
    let open = open_threads(pr, fixed);
    let fixed = fixed.min(pr.unresolved_threads);
    if work.dirty || work.unpushed {
        moves.push((
            if fixed > 0 {
                format!(
                    "Push the fixes for {} to #{n}",
                    plural(fixed, "comment", "comments")
                )
            } else {
                format!("Update #{n} with your changes")
            },
            RuleId::PrPushNeeded,
        ));
    } else if work.rereview_threads > 0 && !pr.is_draft && open == 0 {
        // Its threads close when a re-review of the pushed fixes is posted.
        moves.push((
            format!(
                "Re-review #{n} to resolve {} on GitHub",
                plural(
                    work.rereview_threads.min(fixed),
                    "fixed comment",
                    "fixed comments"
                )
            ),
            RuleId::PrAgentReReviewNeeded,
        ));
        return moves;
    }
    if pr.is_draft || reviewed || open > 0 || !pr.review_requested_from.is_empty() {
        return moves;
    }
    // A push GitHub shows before its checks are queued is still waiting on them.
    let checks_pending = pr.checks.state == ChecksState::Pending || work.waiting_for_checks;
    match work.agent_review {
        // The first review waits for checks; fixes are re-reviewed at once.
        None if !checks_pending => moves.push((
            format!("Get an agent review on #{n}"),
            RuleId::PrAgentReviewNeeded,
        )),
        Some(review) if review.head_sha != pr.head_sha => moves.push((
            format!("Re-review #{n} with the agent"),
            RuleId::PrAgentReReviewNeeded,
        )),
        _ => {}
    }
    moves
}

/// GitHub's open threads still to address: those not for agent comments
/// already closed here (`fixed`).
fn open_threads(pr: &PullRequestSnapshot, fixed: u32) -> u32 {
    pr.unresolved_threads.saturating_sub(fixed)
}

fn plural(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Fixes made here since the agent reviewed the pull request get reviewed
/// before they go up: its review of the head doesn't cover them, and the
/// re-review is what settles its open threads.
fn local_fixes(pr: &PullRequestSnapshot, work: Option<PullRequestWork<'_>>) -> bool {
    work.is_some_and(|work| {
        !pr.is_draft
            && work.agent_review.is_some()
            && (work.dirty || work.unpushed)
            && work.local_review == Some(LocalReviewState::Outdated)
    })
}

/// Who a review waits on, in plain words: "ana", "ana and cy", "ana and 2
/// others". Apps (`bots`) are marked as agents.
fn reviewers(logins: &[String], bots: &[String]) -> String {
    let name = |login: &String| {
        if bots.iter().any(|bot| bot.eq_ignore_ascii_case(login)) {
            format!("{login} (agent)")
        } else {
            login.clone()
        }
    };
    match logins {
        [] => "reviewers".to_owned(),
        [one] => name(one),
        [first, second] => format!("{} and {}", name(first), name(second)),
        [first, rest @ ..] => format!("{} and {} others", name(first), rest.len()),
    }
}

/// Someone else's pull request: it needs you only for a review.
fn their_pull_request_rules(pr: &PullRequestSnapshot, out: &mut Vec<Readiness>) {
    use ReadinessCategory::{NeedsYou, Quiet, Waiting};
    let n = pr.number;
    let target = ReadinessTarget::PullRequest {
        number: n,
        url: pr.url.clone(),
        can_merge: false,
        merge_queue_enabled: pr.merge_queue_enabled,
    };
    // Whose it is explains the next action ("why isn't it asking me to merge?").
    let by = pr
        .author
        .as_deref()
        .map_or_else(String::new, |author| format!(" (by {author})"));
    let mut push = |category, action: String, rule: RuleId| {
        out.push(result(
            category,
            format!("{action}{by}"),
            rule,
            target.clone(),
        ));
    };
    if pr.review_requested_from_viewer {
        push(
            NeedsYou,
            format!("Review #{n}"),
            RuleId::PrReviewRequestedFromYou,
        );
    }
    if pr.changed_since_your_review() {
        push(
            NeedsYou,
            format!("Re-review #{n}"),
            RuleId::PrChangedSinceYourReview,
        );
    }
    match pr.viewer_review {
        Some(ReviewState::ChangesRequested) => push(
            Waiting,
            format!("Wait for changes on #{n}"),
            RuleId::PrWaitingForChanges,
        ),
        Some(ReviewState::Approved) => push(
            Waiting,
            format!("Wait for #{n} to merge"),
            RuleId::PrYouApproved,
        ),
        Some(ReviewState::Commented) | None => {}
    }
    push(Quiet, format!("#{n} doesn't need you"), RuleId::PrNotYours);
}

/// Conditions shared by manual PR buttons, automation triggers and templates.
pub(crate) const PR_CONDITIONS: [RuleId; 5] = [
    RuleId::PrConflicts,
    RuleId::PrChangesRequested,
    RuleId::PrChecksFailing,
    RuleId::PrReviewRequestedFromYou,
    RuleId::PrChangedSinceYourReview,
];

pub(crate) fn pr_condition_matches(pr: &PullRequestSnapshot, rule: RuleId) -> bool {
    PR_CONDITIONS.contains(&rule) && pull_request_rule_holds(pr, rule)
}

/// Whether an open pull request, on its own, meets this rule.
pub(crate) fn pull_request_rule_holds(pr: &PullRequestSnapshot, rule: RuleId) -> bool {
    if pr.state != PullRequestState::Open {
        return false;
    }
    let mut candidates = Vec::new();
    pull_request_rules(pr, &mut candidates);
    candidates.iter().any(|candidate| candidate.rule == rule)
}

/// Whether an open pull request, on its own, asks something of you.
pub(crate) fn pull_request_needs_you(pr: &PullRequestSnapshot) -> bool {
    if pr.state != PullRequestState::Open {
        return false;
    }
    let mut candidates = Vec::new();
    pull_request_rules(pr, &mut candidates);
    candidates
        .iter()
        .any(|candidate| candidate.category == ReadinessCategory::NeedsYou)
}

/// The stream's own readiness, from its own facts.
pub(crate) fn evaluate(facts: &Facts<'_>) -> Readiness {
    let mut readiness = evaluate_rules(facts);
    readiness.actions = next_steps(facts, &readiness, None);
    readiness
}

fn evaluate_rules(facts: &Facts<'_>) -> Readiness {
    let mut readiness = evaluate_candidates(facts);
    let evidence = &mut readiness.explanation.facts;
    evidence.push(format!(
        "Effective attention: {:?}. Repository: {}{}. Title: {}. Intent: {}.",
        facts.attention,
        facts.has_repository,
        if facts.local_only {
            " (no GitHub remote)"
        } else {
            ""
        },
        facts.has_title,
        !facts.intent.is_empty()
    ));
    evidence.push(format!(
        "Quick environment health: {:?}.",
        facts.environment
    ));
    for session in &facts.sessions {
        evidence.push(format!("{} session {}: {:?}; {} pending approvals; result {}, reviewed {}, changed files {}, reviews {:?}.",
            session.provider.name(), session.id, session.state, session.pending_approvals,
            session.has_result, session.reviewed, session.changed_files, session.reviews));
    }
    for pr in &facts.pull_requests {
        evidence.push(format!("Stored PR #{}: {:?}; yours {}, draft {}, checks {:?}, mergeability {:?}; review {:?}, requested changes {}, open threads {} ({} fixed here), approved {}, auto-merge {}, review requested from you {}, your review {:?}, changed since your review {}, pushed since requested changes {}.",
            pr.number, pr.state, pr.is_yours(), pr.is_draft, pr.checks.state,
            pr.mergeable, pr.review_decision, pr.changes_requested_by.len(), pr.unresolved_threads, facts.fixed_review_threads,
            pr.approved_by_a_person(), pr.auto_merge, pr.review_requested_from_viewer, pr.viewer_review, pr.changed_since_your_review(), pr.pushed_since_changes_requested()));
    }
    evidence.push(format!(
        "Awaiting issue comments: {}. Awaiting pull request comments: {}.",
        facts.awaiting_comments.len(),
        facts.awaiting_pr_comments.len()
    ));
    if readiness.explanation.candidates.is_empty() {
        readiness
            .explanation
            .candidates
            .push(readiness.candidate(false));
    }
    readiness
}

/// Between a workflow's steps, the next agent is about to start.
fn agent_is_working(facts: &Facts<'_>) -> bool {
    matches!(facts.attached_run, Some(RunActivity::Busy(_)))
        || facts
            .sessions
            .iter()
            .any(|s| matches!(s.state, SessionState::Working | SessionState::Starting))
}

/// Generate the unified candidate list for a stream. Both `readiness` (header)
/// and `status` (inbox, pending actions, notifications) derive from this list.
pub(crate) fn candidates(facts: &Facts<'_>) -> Vec<Candidate> {
    match facts.attention {
        Attention::Done => {
            return vec![Candidate::active(result(
                ReadinessCategory::Done,
                "Archived".to_owned(),
                RuleId::Done,
                ReadinessTarget::Nothing,
            ))];
        }
        Attention::Snoozed => {
            return vec![Candidate::active(result(
                ReadinessCategory::Quiet,
                "Snoozed".to_owned(),
                RuleId::Snoozed,
                ReadinessTarget::Nothing,
            ))];
        }
        Attention::Active => {}
    }

    let agent_working = agent_is_working(facts);
    let mut out = Vec::new();

    // Workflow questions interrupt working; finished workflow results wait until
    // work stops and rank below other actionable NeedsYou items.
    let results = workflow_results(facts);
    for (fact, res) in facts.workflow_results.iter().zip(results) {
        if fact.review.is_some() {
            out.push(Candidate {
                readiness: res,
                suppressed: false,
                priority: 0,
            });
        } else {
            out.push(Candidate {
                readiness: res,
                suppressed: agent_working,
                priority: 34,
            });
        }
    }

    // Approvals, agent questions, and broken worktrees interrupt working.
    let mut inputs = Vec::new();
    input_rules(facts, &mut inputs);
    out.extend(inputs.into_iter().map(Candidate::active));

    // Issue comments wait while an agent works.
    for comment in &facts.awaiting_comments {
        out.push(Candidate::with_suppression(
            result(
                ReadinessCategory::NeedsYou,
                "Reply or start a session".to_owned(),
                RuleId::IssueCommentAwaitsYou,
                ReadinessTarget::IssueComment {
                    link_id: comment.link_id,
                    comment_id: comment.comment_id.clone(),
                    number: comment.number,
                    url: comment.url.clone(),
                },
            ),
            agent_working,
        ));
    }

    // Pull request comments wait while an agent works, too.
    for comment in &facts.awaiting_pr_comments {
        out.push(Candidate::with_suppression(
            result(
                ReadinessCategory::NeedsYou,
                format!("Answer {} on #{}", comment.author, comment.number),
                RuleId::PrCommentAwaitsYou,
                ReadinessTarget::PullRequestComment {
                    number: comment.number,
                    comment_id: comment.comment_id.clone(),
                    url: comment.url.clone(),
                },
            ),
            agent_working,
        ));
    }

    // Pull request rules: NeedsYou items wait while an agent works.
    let set_aside = collect_pr_and_local_candidates(facts, agent_working, &mut out);

    // Session, workflow and wrap-up suggestions wait while an agent works.
    let mut remaining = Vec::new();
    session_rules(facts, set_aside.as_ref(), &mut remaining);
    attached_run_rule(facts, &mut remaining);
    quiet_rules(facts, &mut remaining);
    for candidate in remaining {
        let suppressed = agent_working
            && !matches!(
                candidate.rule,
                RuleId::SessionWorking | RuleId::WorkflowWorking
            );
        out.push(Candidate::with_suppression(candidate, suppressed));
    }

    // Keep the answer pending for workflows, but let PR waits and outcomes lead.
    if out.iter().any(|c| {
        (c.readiness.category == ReadinessCategory::Waiting
            && matches!(c.readiness.target, ReadinessTarget::PullRequest { .. }))
            || matches!(
                c.readiness.rule,
                RuleId::PrMerged | RuleId::PrClosed | RuleId::LocalMerged
            )
    }) && let Some(answer) = out
        .iter_mut()
        .find(|c| c.readiness.rule == RuleId::SessionFinished)
    {
        answer.suppressed = true;
    }

    out
}

fn collect_pr_and_local_candidates(
    facts: &Facts<'_>,
    agent_working: bool,
    out: &mut Vec<Candidate>,
) -> Option<(u32, String)> {
    let mut pr_candidates = Vec::new();
    for pr in facts
        .pull_requests
        .iter()
        .filter(|pr| pr.state == PullRequestState::Open)
    {
        facts.pull_request_rules(pr, &mut pr_candidates);
    }
    pr_candidates.sort_by_key(|candidate| (candidate.category.rank(), candidate.rule.priority()));
    let mut set_aside = None;
    for candidate in pr_candidates {
        let suppressed = agent_working && candidate.category == ReadinessCategory::NeedsYou;
        if suppressed
            && set_aside.is_none()
            && let ReadinessTarget::PullRequest { number, .. } = candidate.target
        {
            set_aside = Some((number, candidate.next_action.clone()));
        }
        out.push(Candidate::with_suppression(candidate, suppressed));
    }

    let mut local = Vec::new();
    local_comment_rules(facts, &mut local);
    local_change_rules(facts, &mut local);
    out.extend(
        local
            .into_iter()
            .map(|c| Candidate::with_suppression(c, agent_working)),
    );
    set_aside
}

/// Pick the winning readiness recommendation from the unified candidate list.
pub(crate) fn winner(all: &[Candidate]) -> Readiness {
    let nothing = || {
        result(
            ReadinessCategory::Quiet,
            "No next step yet".to_owned(),
            RuleId::Nothing,
            ReadinessTarget::Nothing,
        )
    };
    let mut active: Vec<&Candidate> = all.iter().filter(|c| !c.suppressed).collect();
    active.sort_by_key(|c| (c.readiness.category.rank(), c.priority));
    let mut winner = active.first().map_or_else(nothing, |c| c.readiness.clone());
    winner.explanation.candidates = all
        .iter()
        .map(|c| c.readiness.candidate(c.suppressed))
        .collect();
    winner
}

fn evaluate_candidates(facts: &Facts<'_>) -> Readiness {
    winner(&candidates(facts))
}

fn attached_run_rule(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    if matches!(facts.attached_run, Some(RunActivity::Busy(_))) {
        // What its last agent finished is for its next step, not for you.
        out.retain(|candidate| candidate.rule != RuleId::SessionFinished);
    }
    if let Some(RunActivity::Busy(step)) = &facts.attached_run {
        out.push(result(
            ReadinessCategory::Working,
            format!("Workflow: {step}"),
            RuleId::WorkflowWorking,
            ReadinessTarget::Nothing,
        ));
    }
    workflow_stopped_rule(facts, out);
}

/// Why the stream's workflow stopped for the person.
pub(crate) fn workflow_stopped_rule(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    if agent_is_working(facts) {
        return;
    }
    if let Some(RunActivity::Stopped(reason)) = &facts.attached_run {
        out.push(result(
            ReadinessCategory::NeedsYou,
            reason.clone(),
            RuleId::WorkflowStopped,
            ReadinessTarget::Nothing,
        ));
    }
}

pub(crate) fn local_comment_rules(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    if facts.open_local_comments > 0 {
        out.push(result(
            ReadinessCategory::NeedsYou,
            format!(
                "Address {} open local comment{}",
                facts.open_local_comments,
                if facts.open_local_comments == 1 {
                    ""
                } else {
                    "s"
                }
            ),
            RuleId::LocalCommentsOpen,
            ReadinessTarget::Worktree,
        ));
    }
}

/// Recommend preparation from current Git and the latest review, never an older success.
/// Work the latest session left interrupted, or that waits for other work, isn't
/// ready for review yet.
pub(crate) fn local_change_rules(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    if facts
        .pull_requests
        .iter()
        .any(|pull| pull.state != PullRequestState::Closed)
        || facts.sessions.iter().any(|s| s.state.is_active())
        || facts
            .sessions
            .first()
            .is_some_and(|latest| latest.state == SessionState::Interrupted)
        || waits_for_events(facts)
        || facts.environment != Some(EnvironmentHealth::Ready)
    {
        return;
    }
    let Some(code) = &facts.local_changes else {
        return;
    };
    let code = match code {
        Ok(code) => code,
        Err(error) => {
            out.push(result(
                ReadinessCategory::NeedsYou,
                error.clone(),
                RuleId::WorktreeBroken,
                ReadinessTarget::Worktree,
            ));
            return;
        }
    };
    if facts.open_local_comments > 0 || (!code.has_commits && !code.dirty) {
        return;
    }
    if facts.merged_locally.is_some() {
        return;
    }
    if facts.local_only {
        local_only_rules(facts, *code, out);
        return;
    }
    // Uncommitted files don't block: Create PR commits them.
    let (rule, label) = match code.review {
        LocalReviewState::Current => (RuleId::PrReadyToCreate, "Create a pull request"),
        LocalReviewState::Missing => (
            RuleId::LocalReviewAvailable,
            "Review changes before creating a pull request",
        ),
        LocalReviewState::Outdated => (
            RuleId::LocalReReviewAvailable,
            "Review changes since the last review",
        ),
        LocalReviewState::Failed => (RuleId::LocalReviewAvailable, "Retry the failed review"),
        LocalReviewState::Incomplete | LocalReviewState::Running => {
            (RuleId::LocalReviewAvailable, "Finish reviewing changes")
        }
    };
    let target = if rule == RuleId::PrReadyToCreate {
        ReadinessTarget::PullRequests
    } else {
        ReadinessTarget::Worktree
    };
    out.push(result(
        ReadinessCategory::NeedsYou,
        label.to_owned(),
        rule,
        target,
    ));
}

/// Without a GitHub remote, reviewed work is committed, then merged into the
/// main branch.
fn local_only_rules(facts: &Facts<'_>, code: LocalChangesFact, out: &mut Vec<Readiness>) {
    let (rule, label) = match code.review {
        LocalReviewState::Current if code.dirty => {
            (RuleId::LocalReadyToCommit, "Commit your changes".to_owned())
        }
        LocalReviewState::Current => (
            RuleId::LocalReadyToMerge,
            format!("Continue building or merge into {}", facts.default_branch),
        ),
        LocalReviewState::Missing => (
            RuleId::LocalReviewAvailable,
            if code.dirty {
                "Review changes before committing"
            } else {
                "Review changes before merging"
            }
            .to_owned(),
        ),
        LocalReviewState::Outdated => (
            RuleId::LocalReReviewAvailable,
            "Review changes since the last review".to_owned(),
        ),
        LocalReviewState::Failed => (
            RuleId::LocalReviewAvailable,
            "Retry the failed review".to_owned(),
        ),
        LocalReviewState::Incomplete | LocalReviewState::Running => (
            RuleId::LocalReviewAvailable,
            "Finish reviewing changes".to_owned(),
        ),
    };
    out.push(result(
        ReadinessCategory::NeedsYou,
        label,
        rule,
        ReadinessTarget::Worktree,
    ));
}

fn session_target(id: SessionId) -> ReadinessTarget {
    ReadinessTarget::Session {
        session_id: id,
        review_of: None,
        review_url: None,
    }
}

/// Things only a person can supply: approvals, answers, a working folder.
pub(crate) fn input_rules(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    use ReadinessCategory::NeedsYou;
    for waiting in facts.sessions.iter().filter(|s| {
        (s.pending_approvals > 0 || s.state == SessionState::WaitingForApproval)
            && s.state != SessionState::WaitingForInput
    }) {
        out.push(result(
            NeedsYou,
            format!("Approve {}'s request", waiting.provider.name()),
            RuleId::ApprovalPending,
            session_target(waiting.id),
        ));
    }
    for asking in facts
        .sessions
        .iter()
        .filter(|s| s.state == SessionState::WaitingForInput)
    {
        out.push(result(
            NeedsYou,
            format!("Answer {}", asking.provider.name()),
            RuleId::SessionNeedsInput,
            session_target(asking.id),
        ));
    }
    if matches!(
        facts.environment,
        Some(
            EnvironmentHealth::Missing
                | EnvironmentHealth::CloneMissing
                | EnvironmentHealth::Unrecognized { .. }
        )
    ) {
        out.push(result(
            NeedsYou,
            "Fix the worktree".to_owned(),
            RuleId::WorktreeBroken,
            ReadinessTarget::Worktree,
        ));
    }
}

/// A working agent's line: the work it's on (the workflow's step, else what it
/// was asked to do), then what it's doing now, e.g. "Address comments ·
/// running the core tests". `fallback` speaks for it until it has done anything.
fn working_label(
    facts: &Facts<'_>,
    working: &SessionFact,
    fixing: Option<&(u32, String)>,
    fallback: String,
) -> String {
    let step = match &facts.attached_run {
        Some(RunActivity::Busy(step) | RunActivity::ManualBuild { step, .. }) => Some(step.clone()),
        _ => None,
    };
    let work = step.clone().or_else(|| {
        if let Some(n) = working.reviews {
            return Some(format!("Review #{n}"));
        }
        if let Some((_, step)) = fixing.filter(|(_, step)| doing(step).is_some()) {
            return Some(step.clone());
        }
        working
            .task
            .as_ref()
            .map(AgentTask::kind)
            // A stored task's name says nothing of the work.
            .filter(|kind| *kind != crate::prompts::AgentTaskKind::AutomationTask)
            .map(|kind| kind.name().to_owned())
    });
    let now = working
        .doing
        .as_deref()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    match (work, now) {
        (Some(work), Some(now)) => format!("{work} · {}", lowercase_first_word(now)),
        (None, Some(now)) => now.to_owned(),
        (_, None) => match step {
            Some(step) => format!("{step} · {fallback}"),
            None => fallback,
        },
    }
}

/// `Running the tests` as `running the tests`; a name like `README.md` or
/// `MergeTray` keeps its capitals.
fn lowercase_first_word(line: &str) -> String {
    let first = line.split_whitespace().next().unwrap_or_default();
    let mut letters = first.chars();
    let plain_word = letters.next().is_some_and(char::is_uppercase)
        && first.chars().count() > 1
        && letters.all(char::is_lowercase);
    if !plain_word {
        return line.to_owned();
    }
    let mut chars = line.chars();
    chars.next().map_or_else(String::new, |initial| {
        initial.to_lowercase().chain(chars).collect()
    })
}

/// Say a PR next step as the work an agent is doing.
fn doing(step: &str) -> Option<String> {
    if let Some(rest) = step.strip_prefix("A check failed on ") {
        return Some(format!("fixing failing checks on {rest}"));
    }
    let (verb, rest) = step.split_once(' ')?;
    let ing = match verb {
        "Address" => "addressing",
        "Resolve" => "resolving",
        "Fix" => "fixing",
        _ => return None,
    };
    Some(format!("{ing} {rest}"))
}

/// Keep failures in the explanation even when human review has taken over.
fn failed_session_rule(facts: &Facts<'_>, latest: &SessionFact, out: &mut Vec<Readiness>) {
    let review_pr = latest.reviews.and_then(|number| {
        facts
            .pull_requests
            .iter()
            .copied()
            .find(|pr| pr.number == number && pr.state == PullRequestState::Open)
    });
    let human_review = review_pr.is_some_and(PullRequestSnapshot::human_review_in_progress);
    let (rule, target) = review_pr.map_or_else(
        || (RuleId::SessionFailed, session_target(latest.id)),
        |pr| {
            (
                RuleId::AgentReviewFailed,
                ReadinessTarget::Session {
                    session_id: latest.id,
                    review_of: Some(pr.number),
                    review_url: Some(pr.url.clone()),
                },
            )
        },
    );
    out.push(result(
        if human_review {
            ReadinessCategory::Quiet
        } else {
            ReadinessCategory::NeedsYou
        },
        "Check the failed session".to_owned(),
        rule,
        target,
    ));
}

/// Reviewed changes with no pull request yet, or, without a GitHub remote,
/// nothing committed or merged yet.
fn reviewed_changes(facts: &Facts<'_>) -> Readiness {
    let (label, target) = if facts.local_only {
        ("Commit and merge when ready", ReadinessTarget::Worktree)
    } else {
        (
            "Open a pull request when ready",
            ReadinessTarget::PullRequests,
        )
    };
    result(
        ReadinessCategory::Quiet,
        label.to_owned(),
        RuleId::SessionReviewedChanges,
        target,
    )
}

/// An agent's finished review of an open pull request waits until a person
/// moves on (another session, human review, auto-merge/queue, or closing).
fn agent_review_finished_rule(
    facts: &Facts<'_>,
    latest: &SessionFact,
    number: u32,
    out: &mut Vec<Readiness>,
) {
    let Some(pr) = facts
        .pull_requests
        .iter()
        .copied()
        .find(|pr| pr.number == number && pr.state == PullRequestState::Open)
    else {
        return;
    };
    if review_superseded_by_pull_request(pr) {
        return;
    }
    out.push(result(
        ReadinessCategory::NeedsYou,
        format!("Read {}'s review of #{number}", latest.provider.name()),
        RuleId::AgentReviewFinished,
        ReadinessTarget::Session {
            session_id: latest.id,
            review_of: Some(number),
            review_url: Some(pr.url.clone()),
        },
    ));
}

fn review_superseded_by_pull_request(pr: &PullRequestSnapshot) -> bool {
    if pr.is_yours() {
        pr.in_merge_queue || pr.auto_merge || pr.human_review_in_progress()
    } else {
        pr.human_review_in_progress()
            && !pr.review_requested_from_viewer
            && !pr.changed_since_your_review()
    }
}

/// What agent sessions are doing, and what their outcomes ask of you.
fn session_rules(facts: &Facts<'_>, fixing: Option<&(u32, String)>, out: &mut Vec<Readiness>) {
    use ReadinessCategory::{NeedsYou, Quiet, Working};
    let working = facts
        .sessions
        .iter()
        .find(|s| matches!(s.state, SessionState::Working | SessionState::Starting));
    if let Some(working) = working {
        let agent = working.provider.name();
        let (fallback, target) = if let Some(n) = working.reviews {
            (
                format!("{agent} is reviewing #{n}"),
                ReadinessTarget::Session {
                    session_id: working.id,
                    review_of: Some(n),
                    review_url: None,
                },
            )
        } else {
            (
                fixing.map_or_else(
                    || format!("{agent} is working"),
                    |(n, step)| {
                        doing(step).map_or_else(
                            || format!("{agent} is working on #{n}"),
                            |doing| format!("{agent} is {doing}"),
                        )
                    },
                ),
                session_target(working.id),
            )
        };
        let next_action = working_label(facts, working, fixing, fallback);
        out.push(result(Working, next_action, RuleId::SessionWorking, target));
    }
    // The most recently active session's outcome speaks for the stream.
    let Some(latest) = facts.sessions.first() else {
        return;
    };
    if working.is_some() {
        return;
    }
    match latest.state {
        SessionState::Failed => failed_session_rule(facts, latest, out),
        SessionState::Idle if latest.watching => out.push(result(
            ReadinessCategory::Waiting,
            "Waiting for other work".to_owned(),
            RuleId::SessionWatching,
            session_target(latest.id),
        )),
        // A finished turn is not proof the work is done, and seeing it
        // doesn't handle it: it waits for a follow-up, a pull request, or
        // being marked reviewed, with or without a pull request open. While
        // the stream is still planning, the turn planned: Planning says
        // what's next.
        SessionState::Idle if latest.has_result && !latest.reviewed => {
            if let Some(number) = latest.reviews {
                agent_review_finished_rule(facts, latest, number, out);
            } else if facts.planning == Planning::No {
                out.push(result(
                    NeedsYou,
                    format!("Review {}'s result", latest.provider.name()),
                    RuleId::SessionFinished,
                    session_target(latest.id),
                ));
            }
        }
        // Reviewed changes with no pull request yet: the natural next step.
        SessionState::Idle
            if facts.pull_requests.is_empty()
                && facts.merged_locally.is_none()
                && latest.changed_files =>
        {
            out.push(reviewed_changes(facts));
        }
        SessionState::Interrupted => out.push(result(
            Quiet,
            "Continue the interrupted session".to_owned(),
            RuleId::SessionInterrupted,
            session_target(latest.id),
        )),
        SessionState::Starting
        | SessionState::Working
        | SessionState::WaitingForApproval
        | SessionState::WaitingForInput
        | SessionState::Idle => {}
    }
}

/// Wrap-up and getting-started suggestions.
/// Waiting for the person to plan or build, with no agent working.
/// A brand-new untitled stream with nothing typed yet stays quiet until
/// given a title, context, or a session.
pub(crate) fn is_planning(facts: &Facts<'_>) -> bool {
    facts.planning != Planning::No
        && !facts.sessions.iter().any(|s| s.state.is_active())
        && (facts.has_title || !facts.intent.trim().is_empty() || !facts.sessions.is_empty())
}

/// Whether the latest session is idle until something it's watching happens.
fn waits_for_events(facts: &Facts<'_>) -> bool {
    facts
        .sessions
        .first()
        .is_some_and(|latest| latest.state == SessionState::Idle && latest.watching)
}

/// Planning always has a next step. An Issue with open work under it, its
/// own build or any open sub-stream, waits on that work instead.
fn planning_rule(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    if is_planning(facts)
        && facts.planning == Planning::Issue
        && let Some(work) = IssueWork::of(facts)
    {
        out.push(result(
            ReadinessCategory::Waiting,
            work.waiting_on().to_owned(),
            RuleId::IssueBuilding,
            ReadinessTarget::Nothing,
        ));
    } else if is_planning(facts) && !waits_for_events(facts) {
        // A title, context or a session: planning has started.
        out.push(result(
            ReadinessCategory::NeedsYou,
            if facts.planning == Planning::Issue {
                "Continue planning or build"
            } else {
                "Continue planning or build it"
            }
            .to_owned(),
            RuleId::Planning,
            ReadinessTarget::Sessions,
        ));
    }
}

fn quiet_rules(facts: &Facts<'_>, out: &mut Vec<Readiness>) {
    use ReadinessCategory::Quiet;
    let any_open = facts
        .pull_requests
        .iter()
        .any(|pr| pr.state == PullRequestState::Open);
    if !any_open
        && !facts.sessions.iter().any(|s| s.state.is_active())
        && facts.open_work == 0
        && let Some(merged) = facts
            .pull_requests
            .iter()
            .find(|pr| pr.state == PullRequestState::Merged)
    {
        out.push(result(
            Quiet,
            format!(
                "#{} merged into {}: archive the stream",
                merged.number, merged.base_branch
            ),
            RuleId::PrMerged,
            ReadinessTarget::PullRequest {
                number: merged.number,
                url: merged.url.clone(),
                can_merge: false,
                merge_queue_enabled: merged.merge_queue_enabled,
            },
        ));
    }
    if let Some(into) = facts.merged_locally
        && !facts.sessions.iter().any(|s| s.state.is_active())
        && facts.open_work == 0
    {
        out.push(result(
            Quiet,
            format!("Merged into {into}: archive the stream"),
            RuleId::LocalMerged,
            ReadinessTarget::Worktree,
        ));
    }
    if !any_open
        && let Some(closed) = facts
            .pull_requests
            .iter()
            .find(|pr| pr.state == PullRequestState::Closed)
    {
        out.push(result(
            Quiet,
            format!("#{} closed without merging", closed.number),
            RuleId::PrClosed,
            ReadinessTarget::PullRequest {
                number: closed.number,
                url: closed.url.clone(),
                can_merge: false,
                merge_queue_enabled: closed.merge_queue_enabled,
            },
        ));
    }
    if facts.intent.trim().is_empty() && !facts.has_title {
        out.push(result(
            Quiet,
            "Add context or start a session".to_owned(),
            RuleId::NoIntent,
            ReadinessTarget::Intent,
        ));
    }
    planning_rule(facts, out);
    if facts.sessions.is_empty() {
        out.push(result(
            Quiet,
            "Start a session".to_owned(),
            RuleId::NoSessions,
            ReadinessTarget::Sessions,
        ));
    }
}

/// Category, then explicit rule priority, then source order.
#[cfg(test)]
pub(crate) fn most_urgent(candidates: impl IntoIterator<Item = Readiness>) -> Option<Readiness> {
    let mut candidates: Vec<_> = candidates.into_iter().collect();
    candidates.sort_by_key(|candidate| (candidate.category.rank(), candidate.rule.priority()));
    let matched = candidates
        .iter()
        .map(|candidate| candidate.candidate(false))
        .collect();
    let mut winner = candidates.into_iter().next()?;
    winner.explanation.candidates = matched;
    Some(winner)
}

#[derive(Debug, Clone)]
pub(crate) struct WorkflowResultFact {
    pub workflow_id: crate::ids::WorkflowId,
    pub run_id: crate::ids::WorkflowRunId,
    pub name: String,
    pub review: Option<(String, Vec<crate::workflows::ReviewChoice>, u32)>,
}

pub(crate) fn workflow_results(facts: &Facts<'_>) -> Vec<Readiness> {
    facts
        .workflow_results
        .iter()
        .map(|run| {
            result(
                ReadinessCategory::NeedsYou,
                run.review.as_ref().map_or_else(
                    || format!("Review result from {}", run.name),
                    |(question, _, _)| question.clone(),
                ),
                RuleId::WorkflowResult,
                ReadinessTarget::WorkflowRun {
                    workflow_id: run.workflow_id,
                    run_id: run.run_id,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pulls::ChecksSummary;

    fn parsed_approved_pr(
        in_merge_queue: bool,
        timeline_nodes: &serde_json::Value,
    ) -> PullRequestSnapshot {
        let repo = crate::domain::RepoRef::new("acme", "widgets").unwrap();
        let viewer = crate::pulls::Viewer {
            login: "me".to_owned(),
        };
        let latest_reviews = serde_json::json!({
            "nodes": [{
                "author": { "__typename": "User", "login": "ana" },
                "state": "APPROVED",
                "submittedAt": "2026-12-08T09:00:00Z",
                "commit": { "oid": "c1" }
            }]
        });
        let head_commit = serde_json::json!({
            "nodes": [{
                "commit": {
                    "statusCheckRollup": {
                        "contexts": {
                            "nodes": [{
                                "__typename": "CheckRun",
                                "name": "ci",
                                "status": "COMPLETED",
                                "conclusion": "SUCCESS",
                                "detailsUrl": null,
                                "checkSuite": { "workflowRun": null }
                            }]
                        }
                    }
                }
            }]
        });
        let review_threads = serde_json::json!({
            "nodes": [],
            "pageInfo": { "hasNextPage": false, "endCursor": null }
        });
        let pull_request = serde_json::json!({
            "number": 12,
            "title": "Change",
            "body": "",
            "url": "https://github.com/acme/widgets/pull/12",
            "state": "OPEN",
            "isDraft": false,
            "headRefName": "b",
            "headRefOid": "c1",
            "baseRefName": "main",
            "author": { "login": "me" },
            "reviewDecision": "APPROVED",
            "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN",
            "mergedAt": null,
            "closedAt": null,
            "updatedAt": "2026-12-08T10:00:00Z",
            "autoMergeRequest": null,
            "isInMergeQueue": in_merge_queue,
            "isMergeQueueEnabled": false,
            "additions": 1,
            "deletions": 0,
            "changedFiles": 1,
            "files": { "nodes": [] },
            "latestReviews": latest_reviews,
            "latestOpinionatedReviews": latest_reviews,
            "reviewRequests": { "nodes": [] },
            "headCommit": head_commit,
            "reviewThreads": review_threads,
            "timelineItems": { "nodes": timeline_nodes },
            "commits": { "nodes": [] }
        });
        crate::pulls::parse::snapshot(&pull_request, &repo, Some(&viewer)).unwrap()
    }

    #[test]
    fn removed_from_merge_queue_needs_you_with_reason_and_clears_after_fix() {
        fn eval(pr: &PullRequestSnapshot) -> Readiness {
            evaluate(&Facts {
                pull_requests: vec![pr],
                ..facts()
            })
        }

        let rejected = parsed_approved_pr(
            false,
            &serde_json::json!([{
                "__typename": "RemovedFromMergeQueueEvent",
                "id": "RFMQE_1",
                "createdAt": "2026-12-08T10:00:00Z",
                "actor": { "__typename": "Bot", "login": "github-merge-queue" },
                "reason": "failed_checks"
            }]),
        );

        let readiness = eval(&rejected);
        assert_eq!(readiness.category, ReadinessCategory::NeedsYou);
        assert_eq!(readiness.rule, RuleId::PrMergeQueueRejected);
        assert_eq!(
            readiness.next_action,
            "#12 was removed from the merge queue (failed checks)"
        );
        // Merge stays available as a secondary action rather than looking like the primary step.
        assert!(readiness.actions.iter().any(|step| !step.primary
            && step.unavailable.is_none()
            && matches!(
                step.action,
                CallToAction::RunAction { ref action, .. }
                    if matches!(action.as_ref(), Action::MergePullRequest { .. })
            )));
        let status = crate::status::project(
            &Facts {
                pull_requests: vec![&rejected],
                ..facts()
            },
            None,
        );
        assert_eq!(status.group, Some(crate::status::InboxGroup::NeedsYou));
        assert!(status.pending_actions.iter().any(|action| {
            action.rule == RuleId::PrMergeQueueRejected
                && action.responsible == crate::status::Responsibility::You
        }));

        // A failing check on the PR itself still leads while keeping the queue rejection visible.
        let mut failing = rejected.clone();
        failing.checks.state = ChecksState::Failing;
        assert_eq!(eval(&failing).rule, RuleId::PrChecksFailing);
        assert!(
            crate::status::project(
                &Facts {
                    pull_requests: vec![&failing],
                    ..facts()
                },
                None
            )
            .pending_actions
            .iter()
            .any(|action| action.rule == RuleId::PrMergeQueueRejected)
        );

        // A later commit or re-enqueue clears the rejection.
        let mut pushed = rejected.clone();
        pushed.timeline.push(crate::pulls::PullRequestTimelineItem {
            kind: crate::pulls::TimelineKind::Commit,
            occurred_at: "2026-12-08T10:05:00Z".to_owned(),
            ..crate::pulls::PullRequestTimelineItem::default()
        });
        assert_eq!(eval(&pushed).rule, RuleId::PrReadyToMerge);

        let mut requeued = rejected.clone();
        requeued.in_merge_queue = true;
        assert_eq!(eval(&requeued).rule, RuleId::PrMergeQueued);

        // Re-queuing via auto-merge also clears the rejection (waiting on checks or auto-merge).
        let mut auto_merged = rejected.clone();
        auto_merged.auto_merge = true;
        assert_eq!(eval(&auto_merged).rule, RuleId::PrAutoMerge);
        auto_merged.checks.state = ChecksState::Pending;
        assert_eq!(eval(&auto_merged).rule, RuleId::PrChecksPending);

        // Manual dequeue or stack invalidation does not mark it rejected.
        for (actor, is_bot, reason) in [
            ("ana", false, "removed"),
            ("github-merge-queue", true, "stack_invalidated"),
        ] {
            let mut other = pr(12);
            other.review_decision = Some(ReviewDecision::Approved);
            other.approved_by = vec!["ana".to_owned()];
            other.timeline.push(crate::pulls::PullRequestTimelineItem {
                kind: crate::pulls::TimelineKind::RemovedFromMergeQueue,
                id: Some("RFMQE_2".to_owned()),
                actor: Some(actor.to_owned()),
                actor_is_bot: is_bot,
                merge_queue_removal_reason: Some(reason.to_owned()),
                ..crate::pulls::PullRequestTimelineItem::default()
            });
            assert_eq!(eval(&other).rule, RuleId::PrReadyToMerge);
        }
    }

    fn pr(number: u32) -> PullRequestSnapshot {
        PullRequestSnapshot {
            number,
            title: "Change".to_owned(),
            body: String::new(),
            url: String::new(),
            state: PullRequestState::Open,
            is_draft: false,
            head_branch: "b".to_owned(),
            head_sha: "c1".to_owned(),
            base_branch: "main".to_owned(),
            author: Some("me".to_owned()),
            viewer_is_author: true,
            viewer_edit: None,
            viewer_mentioned: false,
            review_requested_from_viewer: false,
            viewer_review: None,
            viewer_reviewed_commit: None,
            review_decision: Some(ReviewDecision::ReviewRequired),
            approved_by: Vec::new(),
            changes_requested_by: Vec::new(),
            changes_requested_on: Vec::new(),
            changes_requested_at: Vec::new(),
            review_requested_from: Vec::new(),
            review_requested_from_bots: Vec::new(),
            bot_reviewers: Vec::new(),
            commented_by: Vec::new(),
            unresolved_threads: 0,
            review_threads: Vec::new(),
            review_threads_complete: true,
            checks: ChecksSummary {
                state: ChecksState::Passing,
                passed: 3,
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
            additions: 1,
            deletions: 0,
            changed_files: 1,
            files: Vec::new(),
            filtered_additions: None,
            filtered_deletions: None,
            updated_at: String::new(),
            merged_at: None,
            closed_at: None,
            timeline: Vec::new(),
            deployments: Vec::new(),
            avatars: std::collections::BTreeMap::new(),
        }
    }

    fn facts() -> Facts<'static> {
        Facts {
            default_agent: SessionProvider::Codex,
            local_changes: None,
            workflow_results: Vec::new(),
            attached_run: None,
            stream_id: StreamId::generate(),
            attention: Attention::Active,
            repository_id: None,
            has_repository: true,
            local_only: false,
            default_branch: "main",
            merged_locally: None,
            has_title: false,
            planning: Planning::No,
            intent: "Do the thing",
            environment: Some(EnvironmentHealth::Ready),
            sessions: Vec::new(),
            pull_requests: Vec::new(),
            awaiting_comments: Vec::new(),
            open_work: 0,
            open_delivery: None,
            open_sub_stream: None,
            open_local_comments: 0,
            fixed_review_threads: 0,
            rereview_threads: 0,
            waiting_to_post: WaitingToPost::default(),
            agent_review: None,
            base_pull_request: None,
            awaiting_pr_comments: Vec::new(),
        }
    }

    fn session(state: SessionState, pending_approvals: u32) -> SessionFact {
        SessionFact {
            task: None,
            current_turn_id: None,
            pending_approval_ids: Vec::new(),
            id: SessionId::generate(),
            provider: SessionProvider::Codex,
            state,
            pending_approvals,
            has_result: true,
            reviewed: false,
            changed_files: false,
            reviews: None,
            doing: None,
            watching: false,
        }
    }

    fn claude(state: SessionState) -> SessionFact {
        SessionFact {
            provider: SessionProvider::ClaudeCode,
            ..session(state, 0)
        }
    }

    #[test]
    fn working_status_keeps_overlapping_actions_and_only_assigns_the_matching_task() {
        use crate::status::{InboxGroup, Responsibility};
        let mut pull = pr(7);
        pull.checks.state = ChecksState::Failing;
        pull.unresolved_threads = 2;
        let mut f = Facts {
            pull_requests: vec![&pull],
            sessions: vec![session(SessionState::Working, 0)],
            ..facts()
        };
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(InboxGroup::Working));
        assert_eq!(status.execution.len(), 1);
        assert!(
            status
                .pending_actions
                .iter()
                .any(|a| a.rule == RuleId::PrChecksFailing
                    && a.responsible == Responsibility::You
                    && a.handled_by.is_none())
        );
        f.sessions[0].task = Some(AgentTask::FixFailingChecks { number: 7 });
        let assigned = crate::status::project(&f, None);
        assert!(
            assigned.pending_actions.iter().any(
                |a| a.rule == RuleId::PrChecksFailing && a.handled_by == Some(f.sessions[0].id)
            )
        );
        assert!(
            assigned
                .pending_actions
                .iter()
                .any(|a| a.rule == RuleId::PrReviewCommentsOpen && a.handled_by.is_none())
        );
        assert_eq!(assigned.group, Some(InboxGroup::Working));
        f.sessions[0].state = SessionState::Failed;
        assert_eq!(
            crate::status::project(&f, None).group,
            Some(InboxGroup::NeedsYou)
        );
        assert!(
            crate::status::project(&f, None)
                .pending_actions
                .iter()
                .all(|a| a.handled_by.is_none())
        );
    }

    #[test]
    fn pending_input_and_approvals_move_working_streams_to_needs_you() {
        use crate::status::InboxGroup;
        use crate::workflows::attached::RunActivity;

        let waiting_for_input = Facts {
            attached_run: Some(RunActivity::Busy("Build".to_owned())),
            sessions: vec![session(SessionState::WaitingForInput, 0)],
            ..facts()
        };
        assert_eq!(
            crate::status::project(&waiting_for_input, None).group,
            Some(InboxGroup::NeedsYou)
        );

        let waiting_for_approval = Facts {
            attached_run: Some(RunActivity::Busy("Build".to_owned())),
            sessions: vec![session(SessionState::WaitingForApproval, 1)],
            ..facts()
        };
        assert_eq!(
            crate::status::project(&waiting_for_approval, None).group,
            Some(InboxGroup::NeedsYou)
        );

        let alongside_working = Facts {
            sessions: vec![
                session(SessionState::Working, 0),
                session(SessionState::WaitingForInput, 0),
            ],
            ..facts()
        };
        assert_eq!(
            crate::status::project(&alongside_working, None).group,
            Some(InboxGroup::NeedsYou)
        );
    }

    #[test]
    fn a_working_agent_says_its_step_and_what_it_is_doing() {
        use crate::workflows::attached::RunActivity;

        let doing = |line: &str| SessionFact {
            doing: Some(line.to_owned()),
            ..claude(SessionState::Working)
        };
        let busy = |step: &str| Some(RunActivity::Busy(step.to_owned()));

        // The workflow's step, then what the agent is doing now.
        let f = Facts {
            attached_run: busy("Address comments"),
            sessions: vec![doing("Running the core tests")],
            ..facts()
        };
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::SessionWorking);
        assert_eq!(
            readiness.next_action,
            "Address comments · running the core tests"
        );
        // A name that starts with capitals keeps them.
        let f = Facts {
            attached_run: busy("Agent review"),
            sessions: vec![doing("README.md looks stale")],
            ..facts()
        };
        assert_eq!(
            evaluate(&f).next_action,
            "Agent review · README.md looks stale"
        );
        // So does a Build an agent moved the run into, while it works.
        let f = Facts {
            attached_run: Some(RunActivity::ManualBuild {
                run_id: crate::ids::StreamRunId::generate(),
                visit: 2,
                step: "Build".to_owned(),
                review: None,
            }),
            sessions: vec![doing("Reading readiness.rs")],
            ..facts()
        };
        assert_eq!(evaluate(&f).next_action, "Build · reading readiness.rs");
        // A review names its step, too.
        let f = Facts {
            attached_run: busy("Agent review"),
            sessions: vec![SessionFact {
                reviews: Some(8),
                ..doing("Reading readiness.rs")
            }],
            ..facts()
        };
        assert_eq!(
            evaluate(&f).next_action,
            "Agent review · reading readiness.rs"
        );

        // Without a workflow, the session's task names the work.
        let f = Facts {
            sessions: vec![SessionFact {
                task: Some(AgentTask::RebaseBranch { number: 7 }),
                ..doing("Reading readiness.rs")
            }],
            ..facts()
        };
        assert_eq!(
            evaluate(&f).next_action,
            "Rebase branch · reading readiness.rs"
        );
        let f = Facts {
            sessions: vec![SessionFact {
                reviews: Some(8),
                ..doing("Reading readiness.rs")
            }],
            ..facts()
        };
        assert_eq!(evaluate(&f).next_action, "Review #8 · reading readiness.rs");
        // A stored task's name says nothing, so only what it's doing shows.
        let f = Facts {
            sessions: vec![doing("Editing tree.ts")],
            ..facts()
        };
        assert_eq!(evaluate(&f).next_action, "Editing tree.ts");

        // Before it has done anything, the step and the agent.
        let f = Facts {
            attached_run: busy("Build"),
            sessions: vec![claude(SessionState::Working)],
            ..facts()
        };
        assert_eq!(evaluate(&f).next_action, "Build · Claude Code is working");
        // With nothing else to go on, only the agent.
        let f = Facts {
            sessions: vec![claude(SessionState::Working)],
            ..facts()
        };
        assert_eq!(evaluate(&f).next_action, "Claude Code is working");
    }

    #[test]
    fn a_working_agent_fixing_a_pull_request_says_what_it_is_doing() {
        let conflicted = PullRequestSnapshot {
            mergeable: Mergeability::Conflicting,
            ..pr(7)
        };
        let f = Facts {
            pull_requests: vec![&conflicted],
            sessions: vec![SessionFact {
                doing: Some("Editing main.rs".to_owned()),
                ..claude(SessionState::Working)
            }],
            ..facts()
        };
        assert_eq!(
            evaluate(&f).next_action,
            "Resolve merge conflicts on #7 · editing main.rs"
        );
    }

    #[test]
    fn stopped_workflow_does_not_override_working_agent() {
        use crate::status::InboxGroup;
        use crate::workflows::attached::RunActivity;

        let working = Facts {
            attached_run: Some(RunActivity::Stopped(
                "The agent finished without reporting review completion.".to_owned(),
            )),
            sessions: vec![session(SessionState::Working, 0)],
            ..facts()
        };
        assert_eq!(evaluate(&working).rule, RuleId::SessionWorking);
        assert_eq!(
            crate::status::project(&working, None).group,
            Some(InboxGroup::Working)
        );

        let idle = Facts {
            attached_run: Some(RunActivity::Stopped(
                "The agent finished without reporting review completion.".to_owned(),
            )),
            sessions: vec![session(SessionState::Idle, 0)],
            ..facts()
        };
        assert_eq!(evaluate(&idle).rule, RuleId::WorkflowStopped);
        assert_eq!(
            crate::status::project(&idle, None).group,
            Some(InboxGroup::NeedsYou)
        );
    }

    #[test]
    fn status_separates_unread_from_requests_and_retains_snoozed_signals() {
        use crate::status::InboxGroup;
        let mut f = facts();
        f.sessions = vec![
            session(SessionState::WaitingForInput, 0),
            session(SessionState::Idle, 0),
        ];
        f.sessions[0].reviewed = true;
        let status = crate::status::project(&f, None);
        assert_eq!(status.unread_sessions, vec![f.sessions[1].id]);
        assert_eq!(status.pending_actions.len(), 1);
        assert_eq!(status.group, Some(InboxGroup::NeedsYou));
        f.sessions[0].pending_approval_ids = vec![crate::ids::ApprovalId::generate()];
        let first_request = crate::status::project(&f, None).pending_actions[0]
            .stable_key
            .clone();
        f.sessions[0].pending_approval_ids = vec![crate::ids::ApprovalId::generate()];
        assert_ne!(
            crate::status::project(&f, None).pending_actions[0].stable_key,
            first_request
        );
        f.sessions[1].reviewed = true;
        assert_eq!(
            crate::status::project(&f, None).group,
            Some(InboxGroup::NeedsYou)
        );
        f.sessions[0].state = SessionState::Idle;
        assert_eq!(
            crate::status::project(&f, None).group,
            Some(InboxGroup::Idle)
        );
        f.sessions[0].changed_files = true;
        assert_eq!(
            crate::status::project(&f, None).delivery,
            Some(crate::status::DeliveryPhase::LocalWork)
        );
        f.attention = Attention::Snoozed;
        f.sessions[1].reviewed = false;
        assert_eq!(
            crate::status::project(&f, None).unread_sessions,
            vec![f.sessions[1].id]
        );
    }

    #[test]
    fn delivery_requires_merge_eligibility_and_actions_are_revision_scoped() {
        use crate::status::{DeliveryPhase, InboxGroup};
        let mut pull = pr(7);
        pull.review_decision = Some(ReviewDecision::Approved);
        pull.merge_state = "blocked".to_owned();
        let project = |pull: &PullRequestSnapshot| {
            crate::status::project(
                &Facts {
                    pull_requests: vec![pull],
                    ..facts()
                },
                None,
            )
        };
        assert_eq!(project(&pull).delivery, Some(DeliveryPhase::InReview));
        pull.merge_state = "clean".to_owned();
        pull.review_requested_from = vec!["ana".to_owned()];
        let status = project(&pull);
        assert_eq!(status.delivery, Some(DeliveryPhase::InReview));
        assert!(
            status
                .pending_actions
                .iter()
                .any(|a| a.rule == RuleId::PrAwaitingReview)
        );
        pull.review_requested_from = Vec::new();
        let status = project(&pull);
        assert_eq!(status.delivery, Some(DeliveryPhase::ReadyToMerge));
        let key = status
            .pending_actions
            .iter()
            .find(|a| a.rule == RuleId::PrReadyToMerge)
            .unwrap()
            .stable_key
            .clone();
        pull.head_sha = "c2".to_owned();
        assert_ne!(
            project(&pull)
                .pending_actions
                .iter()
                .find(|a| a.rule == RuleId::PrReadyToMerge)
                .unwrap()
                .stable_key,
            key
        );
        pull.auto_merge = true;
        assert_eq!(project(&pull).group, Some(InboxGroup::Waiting));
        pull.viewer_is_author = false;
        pull.auto_merge = false;
        let other = project(&pull);
        assert_eq!(other.delivery, Some(DeliveryPhase::ReadyToMerge));
        assert!(
            other
                .pending_actions
                .iter()
                .all(|a| a.rule != RuleId::PrReadyToMerge)
        );
        for checks in [ChecksState::Failing, ChecksState::Pending] {
            pull.checks.state = checks;
            assert!(!can_merge(&pull));
        }
        pull.checks.state = ChecksState::Passing;
        pull.mergeable = Mergeability::Unknown;
        assert!(!can_merge(&pull));
        pull.mergeable = Mergeability::Mergeable;
        for review in [
            ReviewDecision::ReviewRequired,
            ReviewDecision::ChangesRequested,
        ] {
            pull.review_decision = Some(review);
            assert!(!can_merge(&pull));
        }
    }

    #[test]
    fn priority_and_suppression_explain_competing_work() {
        let mut pull = pr(7);
        pull.checks.state = ChecksState::Failing;
        pull.changes_requested_by = vec!["ana".to_owned()];
        let mut f = Facts {
            pull_requests: vec![&pull],
            sessions: vec![session(SessionState::Working, 0)],
            ..facts()
        };
        let working = evaluate(&f);
        assert_eq!(working.rule, RuleId::SessionWorking);
        assert_eq!(
            working
                .explanation
                .candidates
                .iter()
                .filter(|c| c.suppressed)
                .map(|c| c.rule)
                .collect::<Vec<_>>(),
            vec![RuleId::PrChangesRequested, RuleId::PrChecksFailing]
        );
        f.sessions
            .push(session(SessionState::WaitingForApproval, 1));
        let approval = evaluate(&f);
        assert_eq!(approval.rule, RuleId::ApprovalPending);
        assert!(
            approval
                .explanation
                .candidates
                .iter()
                .any(|c| c.rule == RuleId::SessionWorking && !c.suppressed)
        );
        f.sessions.clear();
        assert_eq!(evaluate(&f).rule, RuleId::PrChangesRequested);

        // Explicit priority is independent of candidate construction order.
        let mut reversed = Vec::new();
        pull_request_rules(&pull, &mut reversed);
        reversed.reverse();
        assert_eq!(
            most_urgent(reversed).map(|r| r.rule),
            Some(RuleId::PrChangesRequested)
        );

        let commented = PullRequestSnapshot {
            changes_requested_by: Vec::new(),
            unresolved_threads: 2,
            ..pull.clone()
        };
        f.pull_requests = vec![&commented];
        assert_eq!(evaluate(&f).rule, RuleId::PrReviewCommentsOpen);
    }

    #[test]
    fn pushed_fixes_wait_for_re_review_instead_of_asking_again() {
        let requested = PullRequestSnapshot {
            head_sha: "c1".to_owned(),
            changes_requested_by: vec!["bo".to_owned()],
            changes_requested_on: vec!["c1".to_owned()],
            review_decision: Some(ReviewDecision::ChangesRequested),
            ..pr(6702)
        };
        let mut f = facts();
        f.pull_requests = vec![&requested];
        assert_eq!(next(&f).1, "Address requested changes on #6702");

        // An agent pushed a fix: checks run, then it's the reviewer's turn.
        let pushed = PullRequestSnapshot {
            head_sha: "c2".to_owned(),
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..requested.checks.clone()
            },
            ..requested.clone()
        };
        f.pull_requests = vec![&pushed];
        assert_eq!(
            next(&f),
            (
                ReadinessCategory::Waiting,
                "Checks running on #6702".to_owned()
            )
        );
        let checked = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Passing,
                ..requested.checks.clone()
            },
            ..pushed.clone()
        };
        f.pull_requests = vec![&checked];
        assert_eq!(
            next(&f),
            (
                ReadinessCategory::Waiting,
                "Wait for bo to re-review #6702".to_owned()
            )
        );

        // A missing review commit cannot prove that every request was addressed.
        let incomplete = PullRequestSnapshot {
            changes_requested_by: vec!["bo".to_owned(), "ana".to_owned()],
            ..checked.clone()
        };
        f.pull_requests = vec![&incomplete];
        assert_eq!(next(&f).1, "Address requested changes on #6702");
        let complete = PullRequestSnapshot {
            changes_requested_on: vec!["c1".to_owned(), "c1".to_owned()],
            ..incomplete.clone()
        };
        f.pull_requests = vec![&complete];
        assert_eq!(next(&f).1, "Wait for bo and ana to re-review #6702");

        let unresolved = PullRequestSnapshot {
            unresolved_threads: 1,
            ..checked.clone()
        };
        f.pull_requests = vec![&unresolved];
        assert_eq!(next(&f).1, "Address requested changes on #6702");

        // Comments without a change request (an agent's review) need you too.
        let commented = PullRequestSnapshot {
            unresolved_threads: 2,
            changes_requested_by: Vec::new(),
            review_decision: None,
            ..checked.clone()
        };
        f.pull_requests = vec![&commented];
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrReviewCommentsOpen);
        assert_eq!(readiness.next_action, "Address 2 review comments on #6702");
        assert!(matches!(
            calls_to_action(&f, readiness.rule, &readiness.target, None).as_slice(),
            [
                CallToAction::RunAction { action: dismiss, .. },
                CallToAction::OpenPullRequest { .. }
            ] if matches!(dismiss.as_ref(), Action::DismissReviewThreads { .. })
        ));
        // The header asks for review and keeps Merge in view instead.
        assert!(matches!(
            readiness.buttons().as_slice(),
            [
                CallToAction::RequestReview { number: 6702 },
                CallToAction::RunAction { action: merge, .. }
            ] if matches!(merge.as_ref(), Action::MergePullRequest { .. })
        ));
    }

    #[test]
    fn failed_agent_review_keeps_human_review_available_and_records_human_handoff() {
        let open = pr(7);
        let mut f = facts();
        let review = SessionFact {
            reviews: Some(7),
            ..claude(SessionState::Failed)
        };
        f.sessions = vec![review.clone()];
        f.pull_requests = vec![&open];
        let failed = evaluate(&f);
        assert_eq!(failed.rule, RuleId::AgentReviewFailed);
        assert!(
            failed
                .buttons()
                .contains(&CallToAction::RequestReview { number: 7 })
        );
        assert!(failed.buttons().contains(&CallToAction::OpenSession {
            session_id: review.id
        }));

        let mut requested = open.clone();
        requested.review_requested_from = vec!["alice".to_owned()];
        let f = Facts {
            pull_requests: vec![&requested],
            ..f
        };
        let waiting = evaluate(&f);
        assert_eq!(waiting.category, ReadinessCategory::Waiting);
        assert_eq!(waiting.rule, RuleId::PrAwaitingReview);
        assert!(waiting.explanation.candidates.iter().any(|candidate| {
            candidate.rule == RuleId::AgentReviewFailed
                && candidate.category == ReadinessCategory::Quiet
        }));

        // Submitted reviews keep the handoff after GitHub removes the request.
        let approved = PullRequestSnapshot {
            review_requested_from: Vec::new(),
            approved_by: vec!["ana".to_owned()],
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..open.checks.clone()
            },
            ..open.clone()
        };
        let approved_facts = Facts {
            pull_requests: vec![&approved],
            ..f.clone()
        };
        assert_eq!(evaluate(&approved_facts).rule, RuleId::PrChecksPending);
        let commented = PullRequestSnapshot {
            commented_by: vec!["ana".to_owned()],
            ..open.clone()
        };
        let commented_facts = Facts {
            pull_requests: vec![&commented],
            ..f.clone()
        };
        assert_ne!(evaluate(&commented_facts).rule, RuleId::AgentReviewFailed);

        // A requested bot review does not hand the work to a person.
        let mut bot_requested = requested.clone();
        bot_requested.review_requested_from_bots = vec!["ALICE".to_owned()];
        let mut f = Facts {
            pull_requests: vec![&bot_requested],
            ..f
        };
        assert_eq!(evaluate(&f).rule, RuleId::AgentReviewFailed);
        f.pull_requests = vec![&requested];

        // Human review does not hide unrelated failures or a replacement PR.
        f.sessions = vec![SessionFact {
            reviews: None,
            ..review.clone()
        }];
        assert_eq!(evaluate(&f).rule, RuleId::SessionFailed);
        f.sessions = vec![SessionFact {
            reviews: Some(8),
            ..review
        }];
        let unrelated = evaluate(&f);
        assert_eq!(unrelated.rule, RuleId::SessionFailed);
        assert!(
            !unrelated
                .buttons()
                .contains(&CallToAction::RequestReview { number: 7 })
        );
    }

    #[test]
    fn a_working_agent_takes_over_what_it_can_fix() {
        let conflicted = PullRequestSnapshot {
            mergeable: Mergeability::Conflicting,
            ..pr(7)
        };
        let mut f = facts();
        f.pull_requests = vec![&conflicted];
        f.sessions = vec![claude(SessionState::Idle)];
        assert_eq!(
            next(&f),
            (
                ReadinessCategory::NeedsYou,
                "Resolve merge conflicts on #7".to_owned()
            )
        );
        // Once you've asked an agent to fix it, it's the agent's to do.
        f.sessions = vec![claude(SessionState::Working)];
        assert_eq!(
            next(&f),
            (
                ReadinessCategory::Working,
                "Claude Code is resolving merge conflicts on #7".to_owned()
            )
        );
        assert!(evaluate(&f).buttons().is_empty());
        let failing = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Failing,
                ..pr(7).checks
            },
            ..pr(7)
        };
        let requested = PullRequestSnapshot {
            review_decision: Some(ReviewDecision::ChangesRequested),
            ..pr(7)
        };
        for (pr, label) in [
            (&failing, "Claude Code is fixing failing checks on #7"),
            (
                &requested,
                "Claude Code is addressing requested changes on #7",
            ),
        ] {
            f.pull_requests = vec![pr];
            assert_eq!(next(&f), (ReadinessCategory::Working, label.to_owned()));
        }
        // So does anything else the pull request asks of you, like marking it ready.
        let draft = PullRequestSnapshot {
            is_draft: true,
            ..pr(8)
        };
        f.pull_requests = vec![&draft];
        f.sessions = vec![claude(SessionState::Idle)];
        assert_eq!(next(&f).1, "Check the draft of #8, then mark it ready");
        let target = ReadinessTarget::PullRequest {
            number: 8,
            url: String::new(),
            can_merge: false,
            merge_queue_enabled: false,
        };
        assert!(matches!(
            &calls_to_action(&f, RuleId::PrDraft, &target, None)[0],
            CallToAction::RunAction { name, action }
                if name == "Ready for review"
                    && matches!(**action, Action::MarkPullRequestReady { .. })
        ));
        f.sessions = vec![claude(SessionState::Working)];
        assert_eq!(
            next(&f),
            (
                ReadinessCategory::Working,
                "Claude Code is working on #8".to_owned()
            )
        );
        // What only you can answer still comes first.
        f.sessions = vec![
            claude(SessionState::Working),
            session(SessionState::WaitingForApproval, 1),
        ];
        assert_eq!(next(&f).0, ReadinessCategory::NeedsYou);
    }

    fn next(facts: &Facts<'_>) -> (ReadinessCategory, String) {
        let readiness = evaluate(facts);
        (readiness.category, readiness.next_action)
    }

    #[test]
    fn someone_elses_pull_request_needs_you_only_to_review() {
        let theirs = |change: fn(&mut PullRequestSnapshot)| {
            let mut pr = pr(7);
            pr.viewer_is_author = false;
            pr.author = Some("ana".to_owned());
            change(&mut pr);
            pr
        };
        let next_for = |pr: &PullRequestSnapshot| {
            next(&Facts {
                pull_requests: vec![pr],
                repository_id: None,
                has_repository: false,
                ..facts()
            })
        };
        // Failing checks, conflicts, and requested changes are the author's to fix.
        let untouched = theirs(|pr| {
            pr.checks.state = ChecksState::Failing;
            pr.mergeable = Mergeability::Conflicting;
            pr.changes_requested_by = vec!["bo".to_owned()];
            pr.approved_by = vec!["cy".to_owned()];
        });
        assert_eq!(
            next_for(&untouched),
            (
                ReadinessCategory::Quiet,
                "#7 doesn't need you (by ana)".to_owned()
            )
        );
        assert!(!pull_request_needs_you(&untouched));

        let asked = theirs(|pr| pr.review_requested_from_viewer = true);
        assert_eq!(
            next_for(&asked),
            (ReadinessCategory::NeedsYou, "Review #7 (by ana)".to_owned())
        );
        assert!(pull_request_needs_you(&asked));

        let waiting = theirs(|pr| {
            pr.viewer_review = Some(ReviewState::ChangesRequested);
            pr.viewer_reviewed_commit = Some("c1".to_owned());
        });
        assert_eq!(
            next_for(&waiting),
            (
                ReadinessCategory::Waiting,
                "Wait for changes on #7 (by ana)".to_owned()
            )
        );
        let pushed = theirs(|pr| {
            pr.viewer_review = Some(ReviewState::ChangesRequested);
            pr.viewer_reviewed_commit = Some("c0".to_owned());
        });
        assert_eq!(
            next_for(&pushed),
            (
                ReadinessCategory::NeedsYou,
                "Re-review #7 (by ana)".to_owned()
            )
        );

        let approved = theirs(|pr| {
            pr.viewer_review = Some(ReviewState::Approved);
            pr.viewer_reviewed_commit = Some("c0".to_owned());
        });
        assert_eq!(
            next_for(&approved),
            (
                ReadinessCategory::Waiting,
                "Wait for #7 to merge (by ana)".to_owned()
            )
        );

        let mut closed = asked.clone();
        closed.state = PullRequestState::Closed;
        assert!(!pull_request_needs_you(&closed));
    }

    /// A person-started workflow button for `rule`, as a catalog holds it.
    fn button(name: &str, rule: RuleId) -> crate::workflows::Workflow {
        serde_json::from_value(serde_json::json!({
            "definition": {
                "id": crate::ids::WorkflowId::generate(), "name": name, "repositoryId": null,
                "target": {"kind": "trigger_stream"},
                "nodes": [{"id": "trigger", "label": "Start", "body": {"kind": "trigger",
                    "source": {"kind": "person_started", "rule": rule}, "bindings": []}}],
                "edges": [],
            },
            "revision": 1, "state": "enabled", "stateReason": null, "createdAt": 0, "updatedAt": 0,
        }))
        .unwrap()
    }

    /// The header's buttons in order: `*` marks the primary, `!` an
    /// unavailable one, `?` one to confirm.
    fn shown(readiness: &Readiness) -> Vec<String> {
        readiness
            .actions
            .iter()
            .map(|step| {
                let label = match &step.action {
                    CallToAction::RunAction { name, .. }
                    | CallToAction::OpenStream { name, .. } => name.clone(),
                    CallToAction::PreparePullRequest => "Create PR".to_owned(),
                    CallToAction::Commit => "Commit".to_owned(),
                    CallToAction::CommitAndMerge { into } => {
                        format!("Commit and merge into {into}")
                    }
                    CallToAction::UpdatePullRequest => "Update PR".to_owned(),
                    CallToAction::RequestReview { .. } => "Request review".to_owned(),
                    other @ (CallToAction::OpenPullRequest { .. }
                    | CallToAction::OpenSession { .. }
                    | CallToAction::OpenWorkflowRun { .. }
                    | CallToAction::StartSession
                    | CallToAction::OpenPlace { .. }
                    | CallToAction::OpenIssueComment { .. }) => format!("{other:?}"),
                };
                format!(
                    "{}{label}{}{}",
                    if step.primary { "*" } else { "" },
                    if step.unavailable.is_some() { "!" } else { "" },
                    if step.caution.is_some() { "?" } else { "" }
                )
            })
            .collect()
    }

    fn labels<const N: usize>(labels: [&str; N]) -> Vec<String> {
        labels.map(str::to_owned).to_vec()
    }

    /// Without a GitHub remote, the same work asks to commit and merge
    /// locally instead of opening a pull request.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one walk through the local lifecycle beside GitHub's"
    )]
    fn a_repository_without_a_github_remote_commits_and_merges_instead_of_opening_a_pull_request() {
        use RuleId as R;
        fn github<'a>(f: &Facts<'a>) -> Facts<'a> {
            Facts {
                local_only: false,
                ..f.clone()
            }
        }
        let catalog = crate::tasks::TaskCatalog {
            definitions: Vec::new(),
            mappings: Vec::new(),
            parameters: Vec::new(),
            built_ins: Vec::new(),
            workflows: vec![
                button("Agent review", R::LocalReviewAvailable),
                button("Re-review", R::LocalReReviewAvailable),
                button("Address comments", R::LocalCommentsOpen),
            ],
        };
        let next = |f: &Facts<'_>| {
            let readiness = evaluate_with_tasks(f, &catalog);
            (
                readiness.rule,
                readiness.next_action.clone(),
                shown(&readiness),
            )
        };
        let code = |has_commits, dirty, review| {
            Some(Ok(LocalChangesFact {
                has_commits,
                dirty,
                review,
                unpushed: false,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        let finished = SessionFact {
            changed_files: true,
            ..session(SessionState::Idle, 0)
        };
        let mut f = Facts {
            sessions: vec![finished],
            local_changes: code(false, true, LocalReviewState::Missing),
            ..facts()
        };

        // Built, not reviewed.
        assert_eq!(
            next(&github(&f)),
            (
                R::LocalReviewAvailable,
                "Review changes before creating a pull request".to_owned(),
                labels(["*Agent review", "Commit", "Create PR"])
            )
        );
        f.local_only = true;
        f.default_branch = "trunk";
        assert_eq!(
            next(&f),
            (
                R::LocalReviewAvailable,
                "Review changes before committing".to_owned(),
                labels(["*Agent review", "Commit", "Commit and merge into trunk"])
            )
        );
        f.open_local_comments = 1;
        assert_eq!(
            next(&f).2,
            labels([
                "*Address comments (1)",
                "Commit",
                "Commit and merge into trunk"
            ])
        );
        f.open_local_comments = 0;

        // Built in a session, waiting in Build: the workflow's agent review
        // leads, where GitHub's says it's ready for review.
        let review = crate::workflows::attached::NextReview {
            automatic: true,
            provider: None,
        };
        let manual = Facts {
            attached_run: Some(RunActivity::ManualBuild {
                run_id: crate::ids::StreamRunId::generate(),
                visit: 2,
                step: "Build".to_owned(),
                review: Some(review),
            }),
            ..f.clone()
        };
        let plain = Facts {
            local_changes: code(false, true, LocalReviewState::Missing),
            ..manual.clone()
        };
        assert_eq!(
            shown(&evaluate(&plain)),
            labels(["*Agent review", "Commit", "Commit and merge into trunk"])
        );
        assert_eq!(
            shown(&evaluate(&github(&plain))),
            labels(["*Ready for review", "Commit", "Create PR"])
        );
        // New work since the review, back at Build: its review leads again
        // without a GitHub remote; GitHub's buttons stay as they were.
        let reworked = Facts {
            local_changes: code(true, true, LocalReviewState::Outdated),
            ..manual.clone()
        };
        assert_eq!(
            shown(&evaluate(&reworked)),
            labels(["*Agent review", "Commit", "Commit and merge into trunk"])
        );
        assert_eq!(
            shown(&evaluate(&github(&reworked)))
                .last()
                .map(String::as_str),
            Some("Ready for review")
        );
        // A workflow with no agent review after Build keeps Ready for review.
        let no_review = Facts {
            attached_run: Some(RunActivity::ManualBuild {
                run_id: crate::ids::StreamRunId::generate(),
                visit: 2,
                step: "Build".to_owned(),
                review: None,
            }),
            ..plain.clone()
        };
        assert_eq!(
            shown(&evaluate(&no_review)),
            labels(["*Ready for review", "Commit", "Commit and merge into trunk"])
        );

        // Reviewed, uncommitted.
        f.local_changes = code(false, true, LocalReviewState::Current);
        assert_eq!(
            next(&github(&f)),
            (
                R::PrReadyToCreate,
                "Create a pull request".to_owned(),
                labels(["*Create PR", "Commit"])
            )
        );
        assert_eq!(
            next(&f),
            (
                R::LocalReadyToCommit,
                "Commit your changes".to_owned(),
                labels(["*Commit"])
            )
        );
        assert_eq!(evaluate(&f).target, ReadinessTarget::Worktree);
        // Some committed, more not: commit those first.
        f.local_changes = code(true, true, LocalReviewState::Current);
        assert_eq!(next(&f).0, R::LocalReadyToCommit);

        // Committed and not reviewed.
        f.local_changes = code(true, false, LocalReviewState::Missing);
        assert_eq!(next(&f).1, "Review changes before merging");

        // Reviewed and committed: a person merges, after a confirmation.
        f.local_changes = code(true, false, LocalReviewState::Current);
        assert_eq!(
            next(&f),
            (
                R::LocalReadyToMerge,
                "Continue building or merge into trunk".to_owned(),
                labels(["*Merge into trunk?"])
            )
        );
        let readiness = evaluate(&f);
        assert_eq!(readiness.category, ReadinessCategory::NeedsYou);
        assert_eq!(readiness.target, ReadinessTarget::Worktree);
        assert!(matches!(
            &readiness.actions[0].action,
            CallToAction::RunAction { action, .. }
                if **action == Action::MergeIntoBase { stream_id: f.stream_id }
        ));

        // Merged locally: like a merged pull request, it's finished.
        f.merged_locally = Some("trunk");
        let merged = evaluate(&f);
        assert_eq!(
            (merged.rule, merged.next_action.as_str(), shown(&merged)),
            (
                R::LocalMerged,
                "Merged into trunk: archive the stream",
                labels(["Archive"])
            )
        );
        assert_eq!(merged.category, ReadinessCategory::Quiet);
        // An agent still working comes first.
        f.sessions[0].state = SessionState::Working;
        assert_eq!(evaluate(&f).rule, R::SessionWorking);
        f.sessions[0].state = SessionState::Idle;
        f.merged_locally = None;

        // Nothing left to merge: a reviewed session no longer points at a
        // pull request.
        f.local_changes = None;
        f.sessions[0].reviewed = true;
        assert_eq!(
            evaluate(&github(&f)).next_action,
            "Open a pull request when ready"
        );
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, R::SessionReviewedChanges);
        assert_eq!(readiness.next_action, "Commit and merge when ready");
        assert_eq!(readiness.target, ReadinessTarget::Worktree);
    }

    /// The Next Up lifecycle, from a new stream through merge.
    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one walk through the whole lifecycle table"
    )]
    fn next_up_follows_the_stream_lifecycle() {
        use RuleId as R;
        let catalog = crate::tasks::TaskCatalog {
            definitions: Vec::new(),
            mappings: Vec::new(),
            parameters: Vec::new(),
            built_ins: Vec::new(),
            workflows: vec![
                button("Agent review", R::LocalReviewAvailable),
                button("Re-review", R::LocalReReviewAvailable),
                button("Address comments", R::LocalCommentsOpen),
                button("Address comments", R::PrReviewCommentsOpen),
                button("Agent review", R::PrAgentReviewNeeded),
                button("Re-review", R::PrAgentReReviewNeeded),
            ],
        };
        let next = |f: &Facts<'_>| {
            let readiness = evaluate_with_tasks(f, &catalog);
            (readiness.rule, shown(&readiness))
        };
        let code = |dirty, review| {
            Some(Ok(LocalChangesFact {
                has_commits: false,
                dirty,
                review,
                unpushed: false,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        let finished = || SessionFact {
            changed_files: true,
            ..session(SessionState::Idle, 0)
        };

        // Stream creation: a brand-new untitled stream stays quiet with no disabled buttons until something is typed.
        let mut f = Facts {
            intent: "",
            ..facts()
        };
        assert_eq!(next(&f), (R::NoIntent, labels([])));
        f.has_title = true;
        assert_eq!(next(&f), (R::NoSessions, labels(["*Build it"])));
        f.has_title = false;
        f.intent = "Add a dark mode";
        assert_eq!(next(&f), (R::NoSessions, labels(["*Build it"])));
        let readiness = evaluate(&f);
        assert!(matches!(
            &readiness.actions[0].action,
            CallToAction::RunAction { action, .. }
                if matches!(action.as_ref(), Action::StartStreamWork { .. })
        ));

        // While planning, an agent can help with the plan instead. Build it
        // always builds.
        f.planning = Planning::Open;
        // With context, planning has started: it goes on in the composer, so
        // Build it stands alone.
        assert_eq!(next(&f), (R::Planning, labels(["*Build it"])));
        // Once there's context or a session, it's planned enough to build.
        assert_eq!(evaluate(&f).next_action, "Continue planning or build it");
        // An untitled stream with blank intent and no sessions stays Quiet instead of NeedsYou with disabled buttons.
        f.intent = "";
        assert_eq!(next(&f), (R::NoIntent, labels([])));
        assert_eq!(evaluate(&f).category, ReadinessCategory::Quiet);
        // Naming the stream is context too: planning has started.
        f.has_title = true;
        assert_eq!(next(&f), (R::Planning, labels(["*Build it"])));
        assert_eq!(evaluate(&f).next_action, "Continue planning or build it");
        assert_eq!(evaluate(&f).category, ReadinessCategory::NeedsYou);
        f.has_title = false;
        f.sessions = vec![SessionFact {
            reviewed: true,
            ..session(SessionState::Idle, 0)
        }];
        assert_eq!(evaluate(&f).next_action, "Continue planning or build it");
        // Planning has started: the composer is where it goes on, so Build it
        // stands alone (waiting for context, here).
        assert_eq!(next(&f), (R::Planning, labels(["*Build it!"])));
        f.sessions = Vec::new();
        f.intent = "   ";
        assert_eq!(evaluate(&f).category, ReadinessCategory::Quiet);
        assert_eq!(next(&f), (R::NoIntent, labels([])));
        f.intent = "Add a dark mode";
        f.planning = Planning::No;

        // Agent working: unchanged.
        f.sessions = vec![session(SessionState::Working, 0)];
        assert_eq!(next(&f).0, R::SessionWorking);

        // Build interrupted partway: its changes aren't ready for review.
        f.sessions = vec![session(SessionState::Interrupted, 0)];
        f.local_changes = code(true, LocalReviewState::Missing);
        assert_eq!(next(&f).0, R::SessionInterrupted);

        // Waiting for other work: its changes aren't finished either.
        f.sessions = vec![SessionFact {
            watching: true,
            ..finished()
        }];
        assert_eq!(next(&f).0, R::SessionWatching);

        // Initial build complete.
        f.sessions = vec![finished()];
        f.local_changes = code(true, LocalReviewState::Missing);
        assert_eq!(
            next(&f),
            (
                R::LocalReviewAvailable,
                labels(["*Agent review", "Commit", "Create PR"])
            )
        );

        // Review completed with comments.
        f.open_local_comments = 2;
        assert_eq!(
            next(&f),
            (
                R::LocalCommentsOpen,
                labels(["*Address comments (2)", "Commit", "Create PR"])
            )
        );

        // Comments addressed: neither the finished session nor the completed
        // workflow run hides Re-review.
        f.open_local_comments = 0;
        f.sessions = vec![finished(), finished()];
        f.local_changes = code(true, LocalReviewState::Outdated);
        f.workflow_results.push(WorkflowResultFact {
            workflow_id: crate::ids::WorkflowId::generate(),
            run_id: crate::ids::WorkflowRunId::generate(),
            name: "Address comments".to_owned(),
            review: None,
        });
        assert_eq!(
            next(&f),
            (
                R::LocalReReviewAvailable,
                labels(["*Re-review", "Commit", "Create PR"])
            )
        );

        // Dirty re-review goes back to addressing comments.
        f.open_local_comments = 1;
        assert_eq!(
            next(&f),
            (
                R::LocalCommentsOpen,
                labels(["*Address comments (1)", "Commit", "Create PR"])
            )
        );

        // Clean review.
        f.open_local_comments = 0;
        f.local_changes = code(true, LocalReviewState::Current);
        assert_eq!(
            next(&f),
            (R::PrReadyToCreate, labels(["*Create PR", "Commit"]))
        );
        let committed = Some(Ok(LocalChangesFact {
            has_commits: true,
            dirty: false,
            review: LocalReviewState::Current,
            unpushed: false,
            waiting_for_github: false,
            waiting_for_checks: false,
        }));
        f.local_changes = committed;
        assert_eq!(
            next(&f),
            (R::PrReadyToCreate, labels(["*Create PR", "Commit!"]))
        );

        // PR created as a draft. Creating it handles the agent's answers.
        let draft = PullRequestSnapshot {
            is_draft: true,
            ..pr(9)
        };
        f.pull_requests = vec![&draft];
        for session in &mut f.sessions {
            session.reviewed = true;
        }
        assert_eq!(
            next(&f),
            (R::PrDraft, labels(["*Ready for review", "Agent review"]))
        );

        // Ready for review, CI running: Agent review is there for whoever
        // wants it now; Merge becomes Merge when ready, which asks GitHub to
        // merge once it can.
        let running = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..pr(9).checks
            },
            ..pr(9)
        };
        f.workflow_results.clear();
        f.pull_requests = vec![&running];
        assert_eq!(
            next(&f),
            (
                R::PrChecksPending,
                labels(["Agent review", "Request review", "Merge when ready"])
            )
        );
        let readiness = evaluate(&f);
        assert!(matches!(
            &readiness.actions[1].action,
            CallToAction::RunAction { action, .. }
                if matches!(action.as_ref(), Action::MergePullRequest { when_ready: true, .. })
        ));
        // Once auto-merge is on, it stays in view, waiting.
        let waiting = PullRequestSnapshot {
            auto_merge: true,
            ..running.clone()
        };
        f.pull_requests = vec![&waiting];
        assert_eq!(
            next(&f).1,
            labels(["Agent review", "Request review", "Merge when ready!"])
        );
        assert_eq!(
            evaluate(&f).actions[1].unavailable.as_deref(),
            Some("Auto-merge is on")
        );
        // Conflicts keep Merge unavailable while checks run.
        let conflicted = PullRequestSnapshot {
            mergeable: Mergeability::Conflicting,
            ..running.clone()
        };
        f.pull_requests = vec![&conflicted];
        assert_eq!(next(&f).1.last().map(String::as_str), Some("Merge!"));
        assert_eq!(
            evaluate(&f)
                .actions
                .last()
                .and_then(|step| step.unavailable.as_deref()),
            Some("It has merge conflicts")
        );

        // CI complete, no comments.
        let passing = PullRequestSnapshot {
            review_decision: None,
            ..pr(9)
        };
        f.pull_requests = vec![&passing];
        assert_eq!(
            next(&f),
            (
                R::PrAgentReviewNeeded,
                labels(["Agent review", "Request review", "Merge"])
            )
        );
        // A merge queue on the base branch labels the merge action "Merge when ready"
        // and exposes merge_queue_enabled on the target even when checks are not running.
        let queued_base = PullRequestSnapshot {
            merge_queue_enabled: true,
            ..passing.clone()
        };
        f.pull_requests = vec![&queued_base];
        assert_eq!(
            next(&f),
            (
                R::PrAgentReviewNeeded,
                labels(["Agent review", "Request review", "Merge when ready"])
            )
        );
        let queued_readiness = evaluate(&f);
        assert!(matches!(
            queued_readiness.target,
            ReadinessTarget::PullRequest {
                merge_queue_enabled: true,
                ..
            }
        ));
        assert!(matches!(
            queued_readiness.actions.last().map(|step| &step.action),
            Some(CallToAction::RunAction { name, action })
                if name == "Merge when ready"
                    && matches!(action.as_ref(), Action::MergePullRequest { when_ready: false, .. })
        ));
        f.pull_requests = vec![&passing];
        // A required review keeps Merge visible but unavailable.
        let required = pr(9);
        f.pull_requests = vec![&required];
        assert_eq!(
            next(&f).1,
            labels(["Agent review", "Request review", "Merge!"])
        );

        // CI complete, the agent's review left comments.
        let commented = PullRequestSnapshot {
            unresolved_threads: 2,
            ..passing.clone()
        };
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: false,
        });
        f.pull_requests = vec![&commented];
        assert_eq!(
            next(&f),
            (
                R::PrReviewCommentsOpen,
                labels(["*Address comments (2)", "Request review", "Merge"])
            )
        );

        // Comments addressed and pushed: Re-review, even while CI reruns.
        let addressed = PullRequestSnapshot {
            head_sha: "c2".to_owned(),
            checks: running.checks.clone(),
            ..passing.clone()
        };
        f.pull_requests = vec![&addressed];
        assert_eq!(
            next(&f),
            (
                R::PrAgentReReviewNeeded,
                labels(["*Re-review", "Request review", "Merge when ready"])
            )
        );

        // Clean PR review.
        let clean = PullRequestSnapshot {
            head_sha: "c2".to_owned(),
            ..passing.clone()
        };
        f.pull_requests = vec![&clean];
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c2".to_owned(),
            approved: true,
        });
        assert_eq!(next(&f), (R::PrReadyToMerge, labels(["*Merge"])));
    }

    /// A pull request that skipped the local review loop (an agent opened
    /// it, say) can always get an agent review, beside whatever leads. It
    /// never takes the lead or the stream's next action from those steps.
    #[test]
    fn agent_review_stays_offered_on_your_pull_request_until_an_agent_reviews_it() {
        use RuleId as R;
        let catalog = crate::tasks::TaskCatalog {
            definitions: Vec::new(),
            mappings: Vec::new(),
            parameters: Vec::new(),
            built_ins: Vec::new(),
            workflows: vec![
                button("Address comments", R::PrReviewCommentsOpen),
                button("Agent review", R::PrAgentReviewNeeded),
                button("Re-review", R::PrAgentReReviewNeeded),
            ],
        };
        let next = |f: &Facts<'_>| {
            let readiness = evaluate_with_tasks(f, &catalog);
            (readiness.rule, shown(&readiness))
        };
        let mut f = facts();
        let running = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..pr(9).checks
            },
            review_decision: None,
            ..pr(9)
        };
        let threads = PullRequestSnapshot {
            unresolved_threads: 2,
            review_decision: None,
            ..pr(9)
        };
        let requested = PullRequestSnapshot {
            review_decision: None,
            review_requested_from: vec!["ana".to_owned()],
            ..pr(9)
        };
        let draft = PullRequestSnapshot {
            is_draft: true,
            ..pr(9)
        };
        let cases: [(&PullRequestSnapshot, R, Vec<String>); 4] = [
            (
                &running,
                R::PrChecksPending,
                labels(["Agent review", "Request review", "Merge when ready"]),
            ),
            (
                &threads,
                R::PrReviewCommentsOpen,
                labels([
                    "*Address comments (2)",
                    "Agent review",
                    "Request review",
                    "Merge",
                ]),
            ),
            (
                &requested,
                R::PrAwaitingReview,
                labels(["Agent review", "Request review", "Merge"]),
            ),
            (
                &draft,
                R::PrDraft,
                labels(["*Ready for review", "Agent review"]),
            ),
        ];
        for (pull, rule, buttons) in cases {
            f.pull_requests = vec![pull];
            f.agent_review = None;
            assert_eq!(next(&f), (rule, buttons), "#{} {rule:?}", pull.number);

            // Once an agent has reviewed its head, it's gone.
            f.agent_review = Some(AgentReviewFact {
                head_sha: pull.head_sha.clone(),
                approved: false,
            });
            assert!(
                !next(&f).1.contains(&"Agent review".to_owned()),
                "{rule:?}: {:?}",
                next(&f).1
            );
        }

        // Never on a teammate's pull request.
        let theirs = PullRequestSnapshot {
            viewer_is_author: false,
            author: Some("ana".to_owned()),
            checks: running.checks.clone(),
            ..pr(9)
        };
        f.pull_requests = vec![&theirs];
        f.agent_review = None;
        assert!(!next(&f).1.contains(&"Agent review".to_owned()));
    }

    /// A person you asked to review your pull request decides when it's
    /// ready: neither the agent's approval nor GitHub's eligibility stands in
    /// for them, so it waits on them instead of asking you to merge.
    #[test]
    fn a_requested_person_review_keeps_your_pull_request_waiting() {
        use crate::status::{DeliveryPhase, InboxGroup};
        let asked = PullRequestSnapshot {
            review_decision: None,
            review_requested_from: vec!["ana".to_owned()],
            ..pr(9)
        };
        assert!(can_merge(&asked));
        let mut f = facts();
        f.pull_requests = vec![&asked];
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: true,
        });
        let readiness = evaluate(&f);
        assert_eq!(
            (readiness.rule, readiness.category, &*readiness.next_action),
            (
                RuleId::PrAwaitingReview,
                ReadinessCategory::Waiting,
                "Wait for ana to review #9"
            )
        );
        assert_eq!(shown(&readiness), labels(["Request review", "Merge"]));
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(InboxGroup::Waiting));
        assert_eq!(status.delivery, Some(DeliveryPhase::InReview));
        assert!(
            status
                .pending_actions
                .iter()
                .all(|a| a.rule != RuleId::PrReadyToMerge)
        );

        // Bob approved earlier; you asked ana since. Still waiting on ana.
        let asked_after_approval = PullRequestSnapshot {
            approved_by: vec!["bob".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            ..asked.clone()
        };
        f.pull_requests = vec![&asked_after_approval];
        let readiness = evaluate(&f);
        assert_eq!(
            (readiness.rule, readiness.category),
            (RuleId::PrAwaitingReview, ReadinessCategory::Waiting)
        );
        assert_eq!(shown(&readiness), labels(["Request review", "Merge"]));
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(InboxGroup::Waiting));
        assert_eq!(status.delivery, Some(DeliveryPhase::InReview));

        // With auto-merge on, GitHub merges it once it's eligible.
        let auto = PullRequestSnapshot {
            auto_merge: true,
            ..asked_after_approval.clone()
        };
        f.pull_requests = vec![&auto];
        assert_eq!(evaluate(&f).rule, RuleId::PrAutoMerge);
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(InboxGroup::Waiting));
        assert_eq!(status.delivery, Some(DeliveryPhase::InReview));
        assert!(
            status
                .pending_actions
                .iter()
                .any(|a| a.rule == RuleId::PrAutoMerge)
        );

        // A team asked (often by CODEOWNERS) waits too. GitHub drops the
        // team's request once one of its members reviews.
        let team_asked = PullRequestSnapshot {
            review_requested_from: vec!["web".to_owned()],
            ..asked_after_approval.clone()
        };
        f.pull_requests = vec![&team_asked];
        assert_eq!(evaluate(&f).rule, RuleId::PrAwaitingReview);

        // A pending bot review keeps the PR waiting (Merge stays offered).
        let agent_asked = PullRequestSnapshot {
            review_requested_from: vec!["Copilot".to_owned()],
            review_requested_from_bots: vec!["Copilot".to_owned()],
            ..asked.clone()
        };
        f.pull_requests = vec![&agent_asked];
        assert_eq!(evaluate(&f).rule, RuleId::PrAwaitingReview);

        // ana approved, so nobody is still asked: merge it.
        let approved = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_requested_from: Vec::new(),
            ..asked.clone()
        };
        f.pull_requests = vec![&approved];
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrReadyToMerge);
        assert_eq!(shown(&readiness), labels(["*Merge"]));
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(InboxGroup::NeedsYou));
        assert_eq!(status.delivery, Some(DeliveryPhase::ReadyToMerge));
    }

    #[test]
    fn locally_closed_github_threads_offer_sync_in_readiness() {
        let mut f = facts();
        let pr = PullRequestSnapshot {
            viewer_is_author: true,
            unresolved_threads: 1,
            ..pr(7)
        };
        f.pull_requests = vec![&pr];
        f.fixed_review_threads = 1;
        f.waiting_to_post = WaitingToPost {
            replies: 0,
            resolutions: 1,
        };
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrReviewSyncPending);
        assert_eq!(readiness.next_action, "Resolve 1 thread on #7");
        assert_eq!(shown(&readiness), labels(["*Resolve 1 thread on GitHub"]));
        f.waiting_to_post.replies = 3;
        let readiness = evaluate(&f);
        assert_eq!(readiness.next_action, "Post 3 replies on #7");
        assert_eq!(shown(&readiness), labels(["*Post 3 replies to GitHub"]));
        assert!(
            crate::status::project(&f, None)
                .pending_actions
                .iter()
                .any(|action| action.rule == RuleId::PrReviewSyncPending
                    && !action.actions.is_empty())
        );
    }

    /// GitHub shouldn't hear a comment is fixed before it has the fix, and
    /// Update PR posts the replies itself.
    #[test]
    fn posting_replies_isnt_a_step_while_there_are_fixes_to_push() {
        let mut f = facts();
        let pr = PullRequestSnapshot {
            viewer_is_author: true,
            unresolved_threads: 1,
            ..pr(7)
        };
        f.pull_requests = vec![&pr];
        f.fixed_review_threads = 1;
        f.waiting_to_post.resolutions = 1;
        let code = |unpushed| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty: false,
                review: LocalReviewState::Current,
                unpushed,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        f.local_changes = code(true);
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrPushNeeded);
        assert_eq!(readiness.next_action, "Push the fixes for 1 comment to #7");

        f.local_changes = code(false);
        assert_eq!(evaluate(&f).rule, RuleId::PrReviewSyncPending);
    }

    /// Fixes made here for a change request are the answer to it: push them,
    /// and Update PR posts the replies. Addressing it again isn't the step,
    /// and neither is posting first or re-reviewing them (#296).
    #[test]
    fn requested_changes_fixed_here_lead_to_pushing_them() {
        let pull = PullRequestSnapshot {
            review_decision: Some(ReviewDecision::ChangesRequested),
            changes_requested_by: vec!["coderabbitai".to_owned()],
            changes_requested_on: vec!["c1".to_owned()],
            changes_requested_at: vec!["2026-01-02T00:00:00Z".to_owned()],
            bot_reviewers: vec!["coderabbitai".to_owned()],
            unresolved_threads: 2,
            ..pr(296)
        };
        let code = |dirty, unpushed, review| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty,
                review,
                unpushed,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        let mut f = facts();
        f.pull_requests = vec![&pull];
        f.fixed_review_threads = 2;
        f.waiting_to_post = WaitingToPost {
            replies: 2,
            resolutions: 2,
        };
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: false,
        });
        for (dirty, unpushed, review) in [
            (true, false, LocalReviewState::Outdated),
            (false, true, LocalReviewState::Outdated),
            (true, true, LocalReviewState::Current),
        ] {
            f.local_changes = code(dirty, unpushed, review);
            let readiness = evaluate(&f);
            assert_eq!(
                (readiness.rule, &*readiness.next_action),
                (
                    RuleId::PrPushNeeded,
                    "Push the fixes for 2 comments to #296"
                ),
                "dirty {dirty}, unpushed {unpushed}, {review:?}"
            );
            assert_eq!(
                shown(&readiness).first().map(String::as_str),
                Some("*Update PR")
            );
            let candidates: Vec<_> = readiness
                .explanation
                .candidates
                .iter()
                .map(|candidate| candidate.rule)
                .collect();
            for absent in [
                RuleId::PrChangesRequested,
                RuleId::PrReviewSyncPending,
                RuleId::PrAgentReReviewNeeded,
            ] {
                assert!(!candidates.contains(&absent), "{absent}: {candidates:?}");
            }
        }

        // Nothing here yet: the request still needs addressing.
        f.local_changes = code(false, false, LocalReviewState::Current);
        f.fixed_review_threads = 0;
        f.waiting_to_post = WaitingToPost::default();
        assert_eq!(evaluate(&f).rule, RuleId::PrChangesRequested);
    }

    /// Merging the pull request while reviewed fixes sit here unpushed
    /// would land the commit before them, so Merge waits for the push (#319).
    #[test]
    fn merge_is_unavailable_until_local_work_is_pushed() {
        let approved = PullRequestSnapshot {
            review_decision: None,
            ..pr(319)
        };
        let code = |dirty, unpushed, review| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty,
                review,
                unpushed,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        let merge = |readiness: &Readiness| {
            readiness
                .actions
                .iter()
                .find(|step| {
                    matches!(&step.action, CallToAction::RunAction { action, .. }
                        if matches!(action.as_ref(), Action::MergePullRequest { .. }))
                })
                .cloned()
                .unwrap()
        };
        let mut f = facts();
        f.pull_requests = vec![&approved];
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: true,
        });
        f.local_changes = code(false, false, LocalReviewState::Current);
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrReadyToMerge);
        assert_eq!(merge(&readiness).unavailable, None);

        for (dirty, unpushed, review) in [
            (true, false, LocalReviewState::Outdated),
            (true, false, LocalReviewState::Current),
            (false, true, LocalReviewState::Current),
        ] {
            f.local_changes = code(dirty, unpushed, review);
            let readiness = evaluate(&f);
            assert_ne!(readiness.rule, RuleId::PrReadyToMerge);
            let merge = merge(&readiness);
            assert!(!merge.primary);
            assert_eq!(
                merge.unavailable.as_deref(),
                Some("Push your changes first"),
                "dirty {dirty}, unpushed {unpushed}, {review:?}"
            );
        }
    }

    /// Once the fixes are pushed and threads resolved, it's the reviewer's
    /// turn: the step is asking them to look again. An app is asked with a
    /// comment, as people do by hand; a person through GitHub's re-request.
    #[test]
    fn waiting_on_a_re_review_offers_to_ask_for_it() {
        let pushed = |by: &[&str]| PullRequestSnapshot {
            review_decision: Some(ReviewDecision::ChangesRequested),
            changes_requested_by: by.iter().map(|login| (*login).to_owned()).collect(),
            changes_requested_on: by.iter().map(|_| "c0".to_owned()).collect(),
            changes_requested_at: by
                .iter()
                .map(|_| "2026-01-02T00:00:00Z".to_owned())
                .collect(),
            bot_reviewers: vec!["coderabbitai".to_owned()],
            ..pr(296)
        };
        let mut f = facts();
        let stream_id = f.stream_id;

        let bot = pushed(&["coderabbitai"]);
        f.pull_requests = vec![&bot];
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrAwaitingReReview);
        assert_eq!(readiness.category, ReadinessCategory::Waiting);
        assert_eq!(
            readiness.next_action,
            "Wait for coderabbitai (agent) to re-review #296"
        );
        let first = readiness.actions.first().unwrap();
        assert!(first.does_step);
        assert_eq!(
            first.action,
            run(
                "Ask coderabbitai to re-review",
                Action::CommentOnPullRequest {
                    stream_id,
                    body: "@coderabbitai review".to_owned(),
                },
            )
        );
        assert_eq!(step_buttons(&readiness).first(), Some(first));

        let person = pushed(&["ana"]);
        f.pull_requests = vec![&person];
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrAwaitingReReview);
        let first = readiness.actions.first().unwrap();
        assert!(first.does_step);
        assert_eq!(
            first.action,
            run(
                "Request re-review",
                Action::RequestReview {
                    stream_id,
                    number: 296,
                    reviewers: vec!["ana".to_owned()],
                },
            )
        );
        // The people picker isn't also the step.
        assert!(
            readiness
                .actions
                .iter()
                .filter(|step| matches!(step.action, CallToAction::RequestReview { .. }))
                .all(|step| !step.does_step)
        );

        let both = pushed(&["ana", "coderabbitai"]);
        f.pull_requests = vec![&both];
        let doing: Vec<_> = evaluate(&f)
            .actions
            .iter()
            .filter(|step| step.does_step)
            .map(|step| step.action.label())
            .collect();
        assert_eq!(
            doing,
            ["Request re-review", "Ask coderabbitai to re-review"]
        );
    }

    /// Once someone has been asked to look again, asking again is no step:
    /// a bot would start another review run for each comment.
    #[test]
    fn a_re_review_already_asked_for_isnt_offered_again() {
        let ask = |at: &str| crate::pulls::PullRequestTimelineItem {
            kind: crate::pulls::TimelineKind::Comment,
            occurred_at: at.to_owned(),
            actor: Some("you".to_owned()),
            body: "@CodeRabbitAI review\n".to_owned(),
            ..crate::pulls::PullRequestTimelineItem::default()
        };
        let commit = crate::pulls::PullRequestTimelineItem {
            kind: crate::pulls::TimelineKind::Commit,
            occurred_at: "2026-01-03T00:00:00Z".to_owned(),
            ..crate::pulls::PullRequestTimelineItem::default()
        };
        let pushed = |by: &[&str], timeline: Vec<crate::pulls::PullRequestTimelineItem>| {
            PullRequestSnapshot {
                review_decision: Some(ReviewDecision::ChangesRequested),
                changes_requested_by: by.iter().map(|login| (*login).to_owned()).collect(),
                changes_requested_on: by.iter().map(|_| "c0".to_owned()).collect(),
                changes_requested_at: by
                    .iter()
                    .map(|_| "2026-01-02T00:00:00Z".to_owned())
                    .collect(),
                bot_reviewers: vec!["coderabbitai".to_owned()],
                timeline,
                ..pr(296)
            }
        };
        let doing = |pull: &PullRequestSnapshot| {
            let mut f = facts();
            f.pull_requests = vec![pull];
            let readiness = evaluate(&f);
            assert_eq!(readiness.rule, RuleId::PrAwaitingReReview);
            readiness
                .actions
                .iter()
                .filter(|step| step.does_step)
                .map(|step| step.action.label())
                .collect::<Vec<_>>()
        };

        // Asked after the last push: wait for it.
        let asked = pushed(
            &["coderabbitai"],
            vec![commit.clone(), ask("2026-01-04T00:00:00Z")],
        );
        assert!(doing(&asked).is_empty());
        // Asked before the last push, or before the change request: ask again.
        let stale = pushed(&["coderabbitai"], vec![ask("2026-01-02T12:00:00Z"), commit]);
        assert_eq!(doing(&stale), ["Ask coderabbitai to re-review"]);
        let early = pushed(&["coderabbitai"], vec![ask("2026-01-01T00:00:00Z")]);
        assert_eq!(doing(&early), ["Ask coderabbitai to re-review"]);

        // A person GitHub already lists as requested isn't asked again.
        let mut person = pushed(&["ana", "bo"], Vec::new());
        person.review_requested_from = vec!["Ana".to_owned()];
        let mut f = facts();
        f.pull_requests = vec![&person];
        let readiness = evaluate(&f);
        let requests: Vec<_> = readiness
            .actions
            .iter()
            .filter(|step| step.does_step)
            .map(|step| step.action.clone())
            .collect();
        assert_eq!(
            requests,
            [run(
                "Request re-review",
                Action::RequestReview {
                    stream_id: f.stream_id,
                    number: 296,
                    reviewers: vec!["bo".to_owned()],
                },
            )]
        );
    }

    /// Until GitHub reports the pushed commit, its checks, approvals and
    /// merge state are about the one before it.
    #[test]
    fn a_push_github_doesnt_show_yet_offers_nothing_about_the_old_commit() {
        let approved = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            ..pr(7)
        };
        let failing = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Failing,
                ..pr(7).checks
            },
            ..approved.clone()
        };
        let running = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..pr(7).checks
            },
            ..approved.clone()
        };
        let code = |unpushed| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty: false,
                review: LocalReviewState::Current,
                unpushed,
                waiting_for_github: true,
                waiting_for_checks: false,
            }))
        };
        let mut f = facts();
        for pull in [&approved, &failing, &running] {
            f.pull_requests = vec![pull];
            f.local_changes = code(false);
            let readiness = evaluate(&f);
            assert_eq!(
                (readiness.rule, readiness.category, &*readiness.next_action),
                (
                    RuleId::PrMergeBlocked,
                    ReadinessCategory::Waiting,
                    "Wait for GitHub to show your push to #7"
                )
            );
            assert_eq!(shown(&readiness), labels(["Request review", "Merge!"]));
        }

        // More work since the push is still something to push.
        f.pull_requests = vec![&approved];
        f.local_changes = code(true);
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrPushNeeded);
        assert_eq!(
            shown(&readiness),
            labels(["*Update PR", "Request review", "Merge!?"])
        );

        // Replies don't depend on the head, so they can go now.
        f.local_changes = code(false);
        f.waiting_to_post.replies = 1;
        assert_eq!(evaluate(&f).rule, RuleId::PrReviewSyncPending);
    }

    /// GitHub's threads stay open until the re-review of the fixes is
    /// posted. Comments already resolved here aren't asked for again; the
    /// step that resolves them on GitHub is.
    #[test]
    fn comments_fixed_here_lead_to_push_and_re_review_instead_of_addressing_them() {
        use RuleId as R;
        let catalog = crate::tasks::TaskCatalog {
            definitions: Vec::new(),
            mappings: Vec::new(),
            parameters: Vec::new(),
            built_ins: Vec::new(),
            workflows: vec![
                button("Address comments", R::PrReviewCommentsOpen),
                button("Re-review", R::PrAgentReReviewNeeded),
            ],
        };
        let next = |f: &Facts<'_>| {
            let readiness = evaluate_with_tasks(f, &catalog);
            (
                readiness.rule,
                readiness.next_action.clone(),
                shown(&readiness),
            )
        };
        let code = |dirty, unpushed, review| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty,
                review,
                unpushed,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };
        let commented = PullRequestSnapshot {
            review_decision: None,
            unresolved_threads: 2,
            ..pr(16)
        };
        let mut f = facts();
        f.pull_requests = vec![&commented];
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: false,
        });
        f.local_changes = code(false, false, LocalReviewState::Current);

        // One fixed here, one still open: address only the open one.
        f.fixed_review_threads = 1;
        assert_eq!(
            next(&f),
            (
                R::PrReviewCommentsOpen,
                "Address 1 review comment on #16".to_owned(),
                labels(["*Address comments (1)", "Request review", "Merge"])
            )
        );

        // Both fixed and reviewed here, not pushed: push them.
        f.fixed_review_threads = 2;
        f.local_changes = code(false, true, LocalReviewState::Current);
        assert_eq!(
            next(&f),
            (
                R::PrPushNeeded,
                "Push the fixes for 2 comments to #16".to_owned(),
                labels(["*Update PR", "Request review", "Merge!?"])
            )
        );

        // Nothing left to push: the re-review resolves them on GitHub.
        f.local_changes = code(false, false, LocalReviewState::Current);
        f.rereview_threads = 2;
        assert_eq!(
            next(&f),
            (
                R::PrAgentReReviewNeeded,
                "Re-review #16 to resolve 2 fixed comments on GitHub".to_owned(),
                labels(["*Re-review", "Request review", "Merge"])
            )
        );

        // Threads closed here that a re-review can't resolve (a person's
        // GitHub threads) don't ask for one.
        f.rereview_threads = 0;
        let readiness = evaluate_with_tasks(&f, &catalog);
        assert_ne!(readiness.rule, R::PrAgentReReviewNeeded);
        assert!(!readiness.next_action.contains("to resolve"));
    }

    /// An Issue plans and never builds itself: Build it now starts a Delivery
    /// sub-stream that does the building.
    #[test]
    fn an_issue_offers_build_it_now_once_it_has_context_but_never_build_it() {
        use RuleId as R;
        let next = |f: &Facts<'_>| {
            let readiness = evaluate(f);
            (readiness.rule, shown(&readiness))
        };
        // Nothing written yet: the composer's cards are the only choice.
        let mut f = Facts {
            planning: Planning::Issue,
            has_title: false,
            intent: "",
            ..facts()
        };
        assert_eq!(next(&f), (R::NoIntent, labels([])));

        // A title is context: Build it now leads.
        f.has_title = true;
        assert_eq!(evaluate(&f).next_action, "Continue planning or build");
        assert_eq!(evaluate(&f).category, ReadinessCategory::NeedsYou);
        assert_eq!(next(&f), (R::Planning, labels(["*Build it now"])));

        // Once planning has started, Build it now leads: it builds the plan
        // in a new Delivery sub-stream. Planning continues in the Issue's
        // sessions, so there's no button for it.
        f.intent = "Imports fail on large files";
        assert_eq!(evaluate(&f).next_action, "Continue planning or build");
        assert_eq!(evaluate(&f).category, ReadinessCategory::NeedsYou);
        assert_eq!(next(&f), (R::Planning, labels(["*Build it now"])));
        let readiness = evaluate(&f);
        let Some(CallToAction::RunAction { action, .. }) =
            readiness.actions.first().map(|step| &step.action)
        else {
            panic!("Build it now runs an action");
        };
        assert!(
            matches!(action.as_ref(), Action::StartDelivery { stream_id, .. } if *stream_id == f.stream_id),
            "{action:?}"
        );

        // A session counts as planning started too.
        f.intent = "";
        f.sessions = vec![session(SessionState::Idle, 0)];
        assert_eq!(next(&f), (R::Planning, labels(["*Build it now"])));

        // While a delivery it started is open, the Issue waits on that build
        // and opens it instead of starting another.
        let child = StreamId::generate();
        f.open_delivery = Some(child);
        assert_eq!(next(&f), (R::IssueBuilding, labels(["*Open build"])));
        assert_eq!(evaluate(&f).category, ReadinessCategory::Waiting);
        assert_eq!(evaluate(&f).next_action, "Waiting on its build sub-stream");
        assert!(matches!(
            evaluate(&f).actions.first().map(|step| &step.action),
            Some(CallToAction::OpenStream { stream_id, .. }) if *stream_id == child
        ));
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(crate::status::InboxGroup::Waiting));
        assert_eq!(status.waiting_on, Some(WaitingOn::SubStreams));

        // A real Needs you item on the Issue still wins over waiting.
        f.awaiting_comments = vec![AwaitingComment {
            link_id: crate::ids::LinkId::generate(),
            comment_id: "c1".to_owned(),
            number: 12,
            author: "ana".to_owned(),
            url: "https://github.com/o/r/issues/12#issuecomment-1".to_owned(),
        }];
        assert_eq!(evaluate(&f).rule, R::IssueCommentAwaitsYou);
        assert_eq!(evaluate(&f).category, ReadinessCategory::NeedsYou);
        f.awaiting_comments = Vec::new();
        f.sessions = vec![session(SessionState::WaitingForApproval, 1)];
        assert_eq!(evaluate(&f).rule, R::ApprovalPending);
        f.sessions = vec![session(SessionState::WaitingForInput, 0)];
        assert_eq!(evaluate(&f).rule, R::SessionNeedsInput);
        f.sessions = vec![session(SessionState::Idle, 0)];

        // Other open work under the Issue, a child Issue or a deeper build,
        // keeps it waiting too, and opens that work. Its own build leads.
        let deeper = StreamId::generate();
        f.open_sub_stream = Some(deeper);
        assert_eq!(next(&f), (R::IssueBuilding, labels(["*Open build"])));
        f.open_delivery = None;
        assert_eq!(next(&f), (R::IssueBuilding, labels(["*Open sub-stream"])));
        assert_eq!(evaluate(&f).category, ReadinessCategory::Waiting);
        assert_eq!(evaluate(&f).next_action, "Waiting on its sub-streams");
        assert!(matches!(
            evaluate(&f).actions.first().map(|step| &step.action),
            Some(CallToAction::OpenStream { stream_id, .. }) if *stream_id == deeper
        ));
        let status = crate::status::project(&f, None);
        assert_eq!(status.group, Some(crate::status::InboxGroup::Waiting));
        assert_eq!(status.waiting_on, Some(WaitingOn::SubStreams));
        f.open_sub_stream = None;

        // Once the only build is cancelled, Build it now comes back. (A
        // resolved build archives the Issue instead.)
        assert_eq!(next(&f), (R::Planning, labels(["*Build it now"])));
        assert_eq!(evaluate(&f).category, ReadinessCategory::NeedsYou);

        // Changed files don't bring Build it back: Build it now still leads.
        f.sessions = vec![SessionFact {
            changed_files: true,
            ..session(SessionState::Idle, 0)
        }];
        assert_eq!(next(&f), (R::Planning, labels(["*Build it now"])));
        assert!(!evaluate(&f).actions.iter().any(|step| matches!(
            &step.action,
            CallToAction::RunAction { action, .. }
                if matches!(action.as_ref(), Action::StartStreamWork { .. })
        )));
    }

    #[test]
    fn unified_engine_while_working_cases_1_to_6() {
        use crate::status::InboxGroup;
        use crate::workflows::attached::RunActivity;

        // Case 1: Issue comment awaits a reply while an agent works -> Working
        let mut f = facts();
        f.sessions = vec![session(SessionState::Working, 0)];
        f.awaiting_comments = vec![AwaitingComment {
            link_id: crate::ids::LinkId::generate(),
            comment_id: "c1".to_owned(),
            number: 12,
            author: "ana".to_owned(),
            url: "https://github.com/o/r/issues/12#issuecomment-1".to_owned(),
        }];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Working);
        assert_eq!(s.group, Some(InboxGroup::Working));
        // Still in pending_actions for automatic workflow rules
        assert!(
            s.pending_actions
                .iter()
                .any(|a| a.rule == RuleId::IssueCommentAwaitsYou)
        );

        // Case 2: Unread agent PR review while another agent works -> Working
        let mut f = facts();
        let mut reviewed = session(SessionState::Idle, 0);
        reviewed.has_result = true;
        reviewed.reviewed = false;
        reviewed.reviews = Some(12);
        f.sessions = vec![session(SessionState::Working, 0), reviewed];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Working);
        assert_eq!(s.group, Some(InboxGroup::Working));

        // Case 4: Workflow asks a question while an agent works -> NeedsYou
        let mut f = facts();
        f.sessions = vec![session(SessionState::Working, 0)];
        f.workflow_results = vec![WorkflowResultFact {
            workflow_id: crate::ids::WorkflowId::generate(),
            run_id: crate::ids::WorkflowRunId::generate(),
            name: "Check".to_owned(),
            review: Some(("Continue?".to_owned(), Vec::new(), 0)),
        }];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::WorkflowResult);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 5: Between workflow steps (RunActivity::Busy) with failed last session,
        // merged PR, or planning still open -> Working
        let merged = PullRequestSnapshot {
            state: PullRequestState::Merged,
            ..pr(15)
        };
        let mut f = facts();
        f.attached_run = Some(RunActivity::Busy("Build".to_owned()));
        f.sessions = vec![session(SessionState::Failed, 0)];
        f.pull_requests = vec![&merged];
        f.planning = Planning::Open;
        f.has_title = true;
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Working);
        assert_eq!(s.group, Some(InboxGroup::Working));

        // Case 6: Session is WaitingForApproval with 0 pending_approvals -> NeedsYou
        let mut f = facts();
        let waiting = session(SessionState::WaitingForApproval, 0);
        f.sessions = vec![waiting];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::ApprovalPending);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));
    }

    #[test]
    fn unified_engine_sessions_results_and_planning_cases_8_9_11() {
        use crate::status::InboxGroup;

        // Case 8: Last session failed (no workflow stop reason) -> NeedsYou in both
        let mut f = facts();
        let open_pr = PullRequestSnapshot {
            review_requested_from: vec!["ana".to_owned()],
            ..pr(20)
        };
        f.pull_requests = vec![&open_pr];
        f.sessions = vec![session(SessionState::Failed, 0)];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::SessionFailed);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 9: Finished workflow result while PR is waiting on others -> NeedsYou
        let mut f = facts();
        f.pull_requests = vec![&open_pr];
        f.workflow_results = vec![WorkflowResultFact {
            workflow_id: crate::ids::WorkflowId::generate(),
            run_id: crate::ids::WorkflowRunId::generate(),
            name: "Audit".to_owned(),
            review: None,
        }];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::WorkflowResult);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 11: Still planning, last session was interrupted -> NeedsYou in both
        let mut f = facts();
        f.planning = Planning::Open;
        f.has_title = true;
        f.sessions = vec![session(SessionState::Interrupted, 0)];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::Planning);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));
    }

    #[test]
    fn unified_engine_pull_request_cases_13_to_18() {
        use crate::status::InboxGroup;

        // Case 13: Approved with checks passing, but GitHub won't merge yet (behind/blocked) -> Waiting
        let behind = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            merge_state: "behind".to_owned(),
            ..pr(30)
        };
        let mut f = facts();
        f.pull_requests = vec![&behind];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Waiting);
        assert_eq!(r.rule, RuleId::PrMergeBlocked);
        assert_eq!(s.group, Some(InboxGroup::Waiting));

        // Case 14: No agent has reviewed it -> NeedsYou: Get an agent review (beats Merge)
        let clean = PullRequestSnapshot {
            review_decision: None,
            merge_state: "clean".to_owned(),
            ..pr(31)
        };
        let mut f = facts();
        f.pull_requests = vec![&clean];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrAgentReviewNeeded);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 15: Pushed since agent's review while checks run -> NeedsYou: Re-review
        let pending = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Pending,
                ..pr(32).checks
            },
            head_sha: "c2".to_owned(),
            ..pr(32)
        };
        let mut f = facts();
        f.pull_requests = vec![&pending];
        f.agent_review = Some(AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: false,
        });
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrAgentReReviewNeeded);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 16: Agent reviewed without approving, nothing open, no one asked -> NeedsYou (Merge or Request review)
        let mut f = facts();
        f.pull_requests = vec![&clean];
        f.agent_review = Some(AgentReviewFact {
            head_sha: clean.head_sha.clone(),
            approved: false,
        });
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrReadyToMerge);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 17: Agent approved, but GitHub requires a person's approval and no one is asked -> Request review
        let needs_person = PullRequestSnapshot {
            review_decision: Some(ReviewDecision::ReviewRequired),
            merge_state: "blocked".to_owned(),
            ..pr(33)
        };
        let mut f = facts();
        f.pull_requests = vec![&needs_person];
        f.agent_review = Some(AgentReviewFact {
            head_sha: needs_person.head_sha.clone(),
            approved: true,
        });
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrReviewNotRequested);
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));

        // Case 18: GitHub allows merging, but a bot's review is pending -> Waiting
        let bot_pending = PullRequestSnapshot {
            review_decision: None,
            merge_state: "clean".to_owned(),
            review_requested_from: vec!["coderabbit".to_owned()],
            review_requested_from_bots: vec!["coderabbit".to_owned()],
            ..pr(34)
        };
        let mut f = facts();
        f.pull_requests = vec![&bot_pending];
        f.agent_review = Some(AgentReviewFact {
            head_sha: bot_pending.head_sha.clone(),
            approved: true,
        });
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Waiting);
        assert_eq!(r.rule, RuleId::PrAwaitingReview);
        assert_eq!(s.group, Some(InboxGroup::Waiting));
    }

    #[test]
    fn a_waiting_stream_says_what_it_waits_on() {
        let waiting_on = |pull: &PullRequestSnapshot, base: Option<(u32, PullRequestState)>| {
            let mut f = facts();
            // The agent has looked, so its review isn't what's next.
            f.agent_review = Some(AgentReviewFact {
                head_sha: "c1".to_owned(),
                approved: false,
            });
            f.pull_requests = vec![pull];
            f.base_pull_request = base;
            let status = crate::status::project(&f, None);
            (evaluate(&f).rule, status.waiting_on)
        };

        let mut pull = pr(40);
        pull.checks.state = ChecksState::Pending;
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrChecksPending, Some(WaitingOn::Checks))
        );

        let mut pull = pr(40);
        pull.review_requested_from.push("ana".to_owned());
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrAwaitingReview, Some(WaitingOn::Review))
        );

        let mut pull = pr(40);
        pull.in_merge_queue = true;
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrMergeQueued, Some(WaitingOn::Merge))
        );

        let mut pull = pr(40);
        pull.approved_by.push("ana".to_owned());
        pull.review_decision = Some(ReviewDecision::Approved);
        pull.auto_merge = true;
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrAutoMerge, Some(WaitingOn::Merge))
        );

        let mut pull = pr(40);
        pull.approved_by.push("ana".to_owned());
        pull.review_decision = Some(ReviewDecision::Approved);
        assert_eq!(
            waiting_on(&pull, Some((39, PullRequestState::Open))),
            (RuleId::PrBaseNotMerged, Some(WaitingOn::BasePullRequest))
        );

        let mut pull = pr(40);
        pull.approved_by.push("ana".to_owned());
        pull.review_decision = Some(ReviewDecision::Approved);
        pull.mergeable = Mergeability::Unknown;
        pull.merge_state = "unknown".to_owned();
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrMergeBlocked, Some(WaitingOn::GitHub))
        );

        let mut pull = pr(40);
        pull.viewer_is_author = false;
        pull.author = Some("ana".to_owned());
        pull.viewer_review = Some(ReviewState::ChangesRequested);
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrWaitingForChanges, Some(WaitingOn::Author))
        );
        pull.viewer_review = Some(ReviewState::Approved);
        assert_eq!(
            waiting_on(&pull, None),
            (RuleId::PrYouApproved, Some(WaitingOn::Author))
        );

        // Anything not waiting has nothing to wait on.
        let mut pull = pr(40);
        pull.checks.state = ChecksState::Failing;
        assert_eq!(waiting_on(&pull, None), (RuleId::PrChecksFailing, None));
    }

    #[test]
    fn every_waiting_rule_names_what_it_waits_on() {
        // Waiting rules map to a sub-category; the others map to none.
        for rule in [
            RuleId::IssueBuilding,
            RuleId::PrChecksPending,
            RuleId::PrAwaitingReview,
            RuleId::PrAwaitingReReview,
            RuleId::PrMergeQueued,
            RuleId::PrAutoMerge,
            RuleId::PrBaseNotMerged,
            RuleId::PrMergeBlocked,
            RuleId::PrWaitingForChanges,
            RuleId::PrYouApproved,
        ] {
            assert!(rule.waiting_on().is_some(), "{rule:?}");
        }
        for rule in [
            RuleId::PrReadyToMerge,
            RuleId::SessionWorking,
            RuleId::Planning,
        ] {
            assert_eq!(rule.waiting_on(), None, "{rule:?}");
        }
    }

    #[test]
    fn pull_request_waits_and_outcomes_lead_over_an_unhandled_answer() {
        use crate::status::InboxGroup::{Idle, NeedsYou, Waiting};

        let check = |pull: &PullRequestSnapshot, rule, group| {
            let mut f = facts();
            f.sessions = vec![session(SessionState::Idle, 0)];
            f.pull_requests = vec![pull];
            assert_eq!(evaluate(&f).rule, rule);
            let status = crate::status::project(&f, None);
            assert_eq!(status.group, Some(group));
            assert!(
                status
                    .pending_actions
                    .iter()
                    .any(|a| a.rule == RuleId::SessionFinished)
            );
        };

        let mut pull = pr(40);
        pull.checks.state = ChecksState::Pending;
        check(&pull, RuleId::PrChecksPending, Waiting);
        pull.mergeable = Mergeability::Conflicting;
        check(&pull, RuleId::PrConflicts, NeedsYou);

        let mut pull = pr(40);
        pull.review_requested_from.push("ana".to_owned());
        check(&pull, RuleId::PrAwaitingReview, Waiting);
        pull.in_merge_queue = true;
        check(&pull, RuleId::PrMergeQueued, Waiting);
        pull.in_merge_queue = false;
        pull.state = PullRequestState::Merged;
        check(&pull, RuleId::PrMerged, Idle);
        pull.state = PullRequestState::Closed;
        check(&pull, RuleId::PrClosed, Idle);
    }

    #[test]
    fn an_idle_session_watching_events_waits_unless_something_needs_you() {
        use crate::status::InboxGroup;
        let mut f = facts();
        let watching = || SessionFact {
            watching: true,
            ..session(SessionState::Idle, 0)
        };
        for planning in [Planning::No, Planning::Issue, Planning::Open] {
            f.planning = planning;
            f.sessions = vec![watching()];
            let r = evaluate(&f);
            assert_eq!(r.rule, RuleId::SessionWatching);
            assert_eq!(r.rule.waiting_on(), Some(WaitingOn::Events));
            assert_eq!(r.category, ReadinessCategory::Waiting);
            assert_eq!(
                crate::status::project(&f, None).group,
                Some(InboxGroup::Waiting)
            );
        }
        f.planning = Planning::No;
        for (state, rule) in [
            (SessionState::Working, RuleId::SessionWorking),
            (SessionState::Failed, RuleId::SessionFailed),
            (SessionState::WaitingForInput, RuleId::SessionNeedsInput),
        ] {
            f.sessions = vec![SessionFact {
                state,
                ..watching()
            }];
            assert_eq!(evaluate(&f).rule, rule);
        }
        f.sessions = vec![SessionFact {
            pending_approvals: 1,
            state: SessionState::WaitingForApproval,
            ..watching()
        }];
        assert_eq!(evaluate(&f).rule, RuleId::ApprovalPending);
    }

    #[test]
    fn an_unhandled_answer_without_a_pr_step_can_be_marked_reviewed() {
        let mut f = facts();
        f.sessions = vec![session(SessionState::Idle, 0)];
        let r = evaluate(&f);
        assert_eq!(r.rule, RuleId::SessionFinished);
        let session_id = f.sessions[0].id;
        assert!(r.actions.iter().any(|step| matches!(
            &step.action,
            CallToAction::RunAction { action, .. }
                if **action == Action::MarkSessionReviewed { session_id }
        )));
    }

    #[test]
    fn a_done_stream_stays_out_of_needs_you() {
        use crate::status::InboxGroup;
        let mut f = facts();
        f.attention = Attention::Done;
        f.sessions = vec![session(SessionState::Idle, 0)];
        let mut status = crate::status::project(&f, None);
        status.set_read_sources(vec![crate::reading::ReadSource::SessionOutput {
            session_id: f.sessions[0].id,
            turn_id: "t1".to_owned(),
        }]);
        assert_eq!(status.group, Some(InboxGroup::Idle));
        assert!(!status.in_inbox);
        // Unread is still shown, for bold.
        assert_eq!(status.unread_sources.len(), 1);
    }

    #[test]
    fn unread_output_alone_never_needs_you() {
        use crate::status::InboxGroup;
        let mut f = facts();
        f.sessions = vec![SessionFact {
            reviewed: true,
            ..session(SessionState::Idle, 0)
        }];
        let mut status = crate::status::project(&f, None);
        status.set_read_sources(vec![crate::reading::ReadSource::SessionOutput {
            session_id: f.sessions[0].id,
            turn_id: "t1".to_owned(),
        }]);
        assert_ne!(evaluate(&f).category, ReadinessCategory::NeedsYou);
        assert_eq!(status.group, Some(InboxGroup::Idle));
        assert!(status.in_inbox);
    }

    fn comment(
        id: &str,
        at: &str,
        author: &str,
        viewer: Option<bool>,
    ) -> crate::pulls::PullRequestTimelineItem {
        crate::pulls::PullRequestTimelineItem {
            kind: crate::pulls::TimelineKind::Comment,
            id: Some(id.to_owned()),
            occurred_at: at.to_owned(),
            url: Some(format!("https://github.com/acme/widgets/pull/12#{id}")),
            actor: Some(author.to_owned()),
            body: "Why this way?".to_owned(),
            viewer_did_author: viewer,
            ..crate::pulls::PullRequestTimelineItem::default()
        }
    }

    fn at(iso: &str) -> crate::time::Timestamp {
        crate::time::Timestamp::from_millis(iso_millis(iso).unwrap())
    }

    #[test]
    fn a_comment_on_your_pull_request_waits_until_you_answer_or_dismiss_it() {
        let attached = at("2026-01-01T00:00:00Z");
        let mut pull = pr(12);
        pull.url = "https://github.com/acme/widgets/pull/12".to_owned();
        pull.timeline = vec![
            // Before the pull request was attached: not new to you.
            comment("IC_0", "2025-12-31T00:00:00Z", "ana", Some(false)),
            comment("IC_1", "2026-01-02T00:00:00Z", "ana", Some(false)),
            // Yours, a bot's, and one recorded before authorship was known.
            comment("IC_2", "2026-01-02T01:00:00Z", "me", Some(true)),
            crate::pulls::PullRequestTimelineItem {
                actor_is_bot: true,
                ..comment("IC_3", "2026-01-03T00:00:00Z", "coderabbitai", Some(false))
            },
            comment("IC_4", "2026-01-03T00:00:00Z", "bo", None),
            // A review that only comments, with something to say.
            crate::pulls::PullRequestTimelineItem {
                kind: crate::pulls::TimelineKind::Review,
                is_review: true,
                review_state: Some(ReviewState::Commented),
                ..comment("PRR_1", "2026-01-04T00:00:00Z", "cy", Some(false))
            },
            crate::pulls::PullRequestTimelineItem {
                kind: crate::pulls::TimelineKind::Review,
                is_review: true,
                review_state: Some(ReviewState::Commented),
                body: String::new(),
                ..comment("PRR_2", "2026-01-04T00:00:00Z", "cy", Some(false))
            },
        ];
        let waiting = |pull: &PullRequestSnapshot, dismissed: &[String], started| {
            awaiting_pr_comments(pull, attached, dismissed, started)
                .into_iter()
                .map(|c| c.comment_id)
                .collect::<Vec<_>>()
        };
        // IC_1 was answered by your later comment.
        assert_eq!(waiting(&pull, &[], None), ["PRR_1"]);
        assert_eq!(
            waiting(&pull, &["PRR_1".to_owned()], None),
            Vec::<String>::new()
        );
        // Starting work after it answers it too.
        assert!(waiting(&pull, &[], Some(at("2026-01-05T00:00:00Z"))).is_empty());

        // A reply in a resolved thread counts; the thread's first comment is
        // a review comment, which has its own rule.
        let thread_comment =
            |id: &str, at: &str, author: &str, viewer| crate::pulls::ReviewThreadComment {
                id: id.to_owned(),
                author: Some(author.to_owned()),
                author_is_bot: false,
                body: "Hm".to_owned(),
                url: None,
                created_at: at.to_owned(),
                updated_at: None,
                viewer_did_author: Some(viewer),
                viewer_edit: None,
            };
        pull.timeline
            .retain(|item| item.id.as_deref() != Some("PRR_1"));
        pull.review_threads = vec![crate::pulls::ReviewThread {
            id: Some("T_1".to_owned()),
            resolved: true,
            outdated: false,
            path: None,
            line: None,
            side: None,
            author: Some("ana".to_owned()),
            body: "Hm".to_owned(),
            url: None,
            created_at: "2026-01-02T00:00:00Z".to_owned(),
            comments: 2,
            thread_comments: vec![
                thread_comment("C_1", "2026-01-02T00:00:00Z", "ana", false),
                thread_comment("C_2", "2026-01-06T00:00:00Z", "ana", false),
            ],
            comments_complete: true,
            review_id: None,
            diff_hunk: String::new(),
        }];
        let found = awaiting_pr_comments(&pull, attached, &[], None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].comment_id, "C_2");
        assert_eq!(found[0].author, "ana");
        assert_eq!(found[0].url, pull.url);

        // On someone else's pull request, only replies after you took part.
        let mut theirs = pr(13);
        theirs.viewer_is_author = false;
        theirs.timeline = vec![
            comment("IC_1", "2026-01-02T00:00:00Z", "ana", Some(false)),
            comment("IC_2", "2026-01-03T00:00:00Z", "me", Some(true)),
            comment("IC_3", "2026-01-04T00:00:00Z", "ana", Some(false)),
        ];
        assert_eq!(waiting(&theirs, &[], None), ["IC_3"]);

        // Closed pull requests ask nothing.
        theirs.state = PullRequestState::Merged;
        assert!(waiting(&theirs, &[], None).is_empty());
    }

    #[test]
    fn a_waiting_pull_request_comment_needs_you_with_reply_and_dismiss() {
        let mut f = facts();
        f.awaiting_pr_comments = vec![AwaitingPrComment {
            number: 12,
            comment_id: "IC_1".to_owned(),
            author: "ana".to_owned(),
            url: "https://github.com/acme/widgets/pull/12#IC_1".to_owned(),
        }];
        let r = evaluate(&f);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrCommentAwaitsYou);
        assert_eq!(r.next_action, "Answer ana on #12");
        let labels: Vec<_> = r.actions.iter().map(|step| step.action.label()).collect();
        assert_eq!(labels, ["Reply on GitHub", "Dismiss"]);
        let stream_id = f.stream_id;
        assert!(r.actions.iter().any(|step| matches!(
            &step.action,
            CallToAction::RunAction { action, .. } if **action == Action::SetPullRequestCommentState {
                stream_id,
                number: 12,
                comment_id: "IC_1".to_owned(),
                dismissed: true,
            }
        )));
        assert_eq!(
            crate::status::project(&f, None).pending_actions[0].rule,
            RuleId::PrCommentAwaitsYou
        );
        // It waits while an agent works.
        f.sessions = vec![session(SessionState::Working, 0)];
        assert_eq!(evaluate(&f).rule, RuleId::SessionWorking);
    }

    #[test]
    fn replying_after_a_change_request_hands_it_back_to_the_reviewer() {
        let mut pull = pr(12);
        pull.review_decision = Some(ReviewDecision::ChangesRequested);
        pull.changes_requested_by = vec!["ana".to_owned()];
        pull.changes_requested_on = vec!["c1".to_owned()];
        pull.changes_requested_at = vec!["2026-01-02T00:00:00Z".to_owned()];
        let mut f = facts();
        f.pull_requests = vec![&pull];
        assert_eq!(evaluate(&f).rule, RuleId::PrChangesRequested);

        let mut earlier = pull.clone();
        earlier.timeline = vec![comment("IC_1", "2026-01-01T00:00:00Z", "me", Some(true))];
        f.pull_requests = vec![&earlier];
        assert_eq!(
            evaluate(&f).rule,
            RuleId::PrChangesRequested,
            "an earlier reply"
        );

        let mut answered = pull.clone();
        answered.timeline = vec![comment("IC_2", "2026-01-03T00:00:00Z", "me", Some(true))];
        f.pull_requests = vec![&answered];
        let r = evaluate(&f);
        assert_eq!(r.rule, RuleId::PrAwaitingReReview);
        assert_eq!(r.category, ReadinessCategory::Waiting);
    }

    #[test]
    fn unified_engine_other_cases_19_20_22() {
        use crate::status::InboxGroup;

        // Case 19: PR merged and read -> Quiet / Idle
        let merged = PullRequestSnapshot {
            state: PullRequestState::Merged,
            ..pr(35)
        };
        let mut f = facts();
        f.pull_requests = vec![&merged];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Quiet);
        assert_eq!(r.rule, RuleId::PrMerged);
        assert_eq!(s.group, Some(InboxGroup::Idle));

        // Case 20: Snoozed or archived wins over workflow question
        let mut f = facts();
        f.attention = Attention::Snoozed;
        f.workflow_results = vec![WorkflowResultFact {
            workflow_id: crate::ids::WorkflowId::generate(),
            run_id: crate::ids::WorkflowRunId::generate(),
            name: "Check".to_owned(),
            review: Some(("Continue?".to_owned(), Vec::new(), 0)),
        }];
        let r = evaluate(&f);
        assert_eq!(r.rule, RuleId::Snoozed);
        f.attention = Attention::Done;
        let r = evaluate(&f);
        assert_eq!(r.rule, RuleId::Done);

        // Case 22: Teammate's PR you only commented on, GitHub blocking it -> Quiet / Idle
        let teammate = PullRequestSnapshot {
            viewer_is_author: false,
            author: Some("ana".to_owned()),
            viewer_review: Some(ReviewState::Commented),
            merge_state: "blocked".to_owned(),
            review_decision: Some(ReviewDecision::ReviewRequired),
            ..pr(36)
        };
        let mut f = facts();
        f.pull_requests = vec![&teammate];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::Quiet);
        assert_eq!(r.rule, RuleId::PrNotYours);
        assert_eq!(s.group, Some(InboxGroup::Idle));
    }

    /// The button each step that needs you falls back to when the stream's
    /// workflow has no action for it: the step itself where MergeTray can do
    /// it, otherwise the place to do it.
    #[test]
    fn a_step_without_a_workflow_action_still_has_a_button() {
        let label = |f: &Facts<'_>, rule: RuleId| {
            let readiness = evaluate(f);
            assert_eq!(readiness.rule, rule, "{}", readiness.next_action);
            assert_eq!(readiness.category, ReadinessCategory::NeedsYou, "{rule}");
            let steps = step_buttons(&readiness);
            // Readiness's own recommendation is never swapped for a place.
            if let Some(primary) = readiness.actions.iter().find(|step| step.primary) {
                assert_eq!(steps.first(), Some(primary), "{rule}");
            }
            steps.first().map(|step| step.action.label()).unwrap()
        };
        let code = |review, dirty, unpushed| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty,
                review,
                unpushed,
                waiting_for_github: false,
                waiting_for_checks: false,
            }))
        };

        let mut f = facts();
        f.local_changes = code(LocalReviewState::Missing, true, false);
        assert_eq!(label(&f, RuleId::LocalReviewAvailable), "Open Code");
        f.local_changes = code(LocalReviewState::Outdated, true, false);
        assert_eq!(label(&f, RuleId::LocalReReviewAvailable), "Open Code");
        f.local_changes = code(LocalReviewState::Current, true, false);
        assert_eq!(label(&f, RuleId::PrReadyToCreate), "Create PR");
        f.open_local_comments = 2;
        assert_eq!(label(&f, RuleId::LocalCommentsOpen), "Open Code");

        let mut f = facts();
        f.planning = Planning::Open;
        assert_eq!(label(&f, RuleId::Planning), "Build it");
        f.planning = Planning::Issue;
        assert_eq!(label(&f, RuleId::Planning), "Build it now");

        for (state, rule) in [
            (SessionState::WaitingForApproval, RuleId::ApprovalPending),
            (SessionState::WaitingForInput, RuleId::SessionNeedsInput),
            (SessionState::Failed, RuleId::SessionFailed),
            (SessionState::Idle, RuleId::SessionFinished),
        ] {
            let mut f = facts();
            f.sessions = vec![session(state, 0)];
            assert_eq!(label(&f, rule), "Open session");
        }

        let mut f = facts();
        f.attached_run = Some(RunActivity::Stopped("The build failed.".to_owned()));
        assert_eq!(label(&f, RuleId::WorkflowStopped), "Open Workflow");

        let reviewed = AgentReviewFact {
            head_sha: "c1".to_owned(),
            approved: false,
        };
        let mine = pr(7);
        let mut f = facts();
        f.pull_requests = vec![&mine];
        f.agent_review = Some(reviewed.clone());
        assert_eq!(label(&f, RuleId::PrReviewNotRequested), "Request review");
        f.local_changes = code(LocalReviewState::Current, true, false);
        assert_eq!(label(&f, RuleId::PrPushNeeded), "Update PR");
        f.local_changes = None;
        f.base_pull_request = Some((6, PullRequestState::Closed));
        let mergeable = PullRequestSnapshot {
            review_decision: None,
            mergeable: Mergeability::Mergeable,
            merge_state: "clean".to_owned(),
            ..pr(7)
        };
        f.pull_requests = vec![&mergeable];
        assert_eq!(label(&f, RuleId::PrBaseNotMerged), "Open #7 on GitHub");
        f.base_pull_request = None;
        assert_eq!(label(&f, RuleId::PrReadyToMerge), "Merge");
        let pushed = PullRequestSnapshot {
            head_sha: "c2".to_owned(),
            ..pr(7)
        };
        f.pull_requests = vec![&pushed];
        assert_eq!(label(&f, RuleId::PrAgentReReviewNeeded), "Open Workflow");
    }

    /// Whatever readiness recommends is the step's button, including your own
    /// workflow for it, with the step's other answers after it.
    #[test]
    fn your_workflow_for_a_step_leads_its_other_answers() {
        let labels = |f: &Facts<'_>, rule: RuleId| {
            let mut catalog = crate::tasks::TaskCatalog {
                definitions: Vec::new(),
                mappings: Vec::new(),
                parameters: Vec::new(),
                built_ins: Vec::new(),
                workflows: Vec::new(),
            };
            let shown = |catalog: &crate::tasks::TaskCatalog| {
                let readiness = evaluate_with_tasks(f, catalog);
                assert_eq!(readiness.rule, rule);
                step_buttons(&readiness)
                    .iter()
                    .map(|step| step.action.label())
                    .collect::<Vec<_>>()
            };
            let without = shown(&catalog);
            catalog.workflows = vec![button("Mine", rule)];
            (without, shown(&catalog))
        };

        let mut f = facts();
        f.awaiting_comments = vec![AwaitingComment {
            link_id: crate::ids::LinkId::generate(),
            comment_id: "c1".to_owned(),
            number: 12,
            author: "ana".to_owned(),
            url: "https://github.com/o/r/issues/12#issuecomment-1".to_owned(),
        }];
        let (without, with) = labels(&f, RuleId::IssueCommentAwaitsYou);
        assert_eq!(without, ["Reply on GitHub", "Start a session", "Mark done"]);
        assert_eq!(
            with,
            ["Mine", "Reply on GitHub", "Start a session", "Mark done"]
        );

        let mut f = facts();
        f.workflow_results = vec![WorkflowResultFact {
            workflow_id: crate::ids::WorkflowId::generate(),
            run_id: crate::ids::WorkflowRunId::generate(),
            name: "Audit".to_owned(),
            review: None,
        }];
        let (without, with) = labels(&f, RuleId::WorkflowResult);
        assert_eq!(without, ["Review result", "Dismiss result"]);
        assert_eq!(with, ["Mine", "Review result", "Dismiss result"]);
    }

    /// MergeTray can't start checks, so the step opens GitHub, not the blocked
    /// Merge or Request review beside it.
    #[test]
    fn starting_checks_opens_the_pull_request_on_github() {
        let mut blocked = PullRequestSnapshot {
            review_decision: None,
            mergeable: Mergeability::Mergeable,
            merge_state: "blocked".to_owned(),
            ..pr(7)
        };
        blocked.checks.state = ChecksState::None;
        let mut f = facts();
        f.pull_requests = vec![&blocked];
        f.agent_review = Some(AgentReviewFact {
            head_sha: blocked.head_sha.clone(),
            approved: true,
        });
        let readiness = evaluate(&f);
        assert_eq!(readiness.rule, RuleId::PrChecksNotStarted);
        let labels: Vec<_> = step_buttons(&readiness)
            .iter()
            .map(|step| step.action.label())
            .collect();
        assert_eq!(labels, ["Open #7 on GitHub"]);
    }

    /// A step's own operation is offered, not whatever else the header lists:
    /// asking for a review doesn't resolve conflicts.
    #[test]
    fn a_step_button_never_does_another_step() {
        let conflicting = PullRequestSnapshot {
            mergeable: Mergeability::Conflicting,
            ..pr(7)
        };
        let mut f = facts();
        f.pull_requests = vec![&conflicting];
        let mut catalog = crate::tasks::TaskCatalog {
            definitions: Vec::new(),
            mappings: Vec::new(),
            parameters: Vec::new(),
            built_ins: Vec::new(),
            workflows: vec![button("Agent review", RuleId::PrAgentReviewNeeded)],
        };
        let labels = |catalog: &crate::tasks::TaskCatalog| {
            step_buttons(&evaluate_with_tasks(&f, catalog))
                .iter()
                .map(|step| step.action.label())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels(&catalog), ["Open #7 on GitHub"]);
        catalog
            .workflows
            .push(button("Fix conflicts", RuleId::PrConflicts));
        assert_eq!(labels(&catalog), ["Fix conflicts"]);
    }

    #[test]
    fn checks_not_started_needs_you_instead_of_waiting_for_merge_eligibility() {
        use crate::status::{InboxGroup, Responsibility};

        let no_checks = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let blocked_without_checks = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            mergeable: Mergeability::Mergeable,
            merge_state: "blocked".to_owned(),
            checks: no_checks.clone(),
            ..pr(44)
        };
        let mut f = facts();
        f.pull_requests = vec![&blocked_without_checks];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.category, ReadinessCategory::NeedsYou);
        assert_eq!(r.rule, RuleId::PrChecksNotStarted);
        assert_eq!(r.next_action, "Start checks on #44");
        assert_eq!(s.group, Some(InboxGroup::NeedsYou));
        assert!(s.pending_actions.iter().any(|action| {
            action.rule == RuleId::PrChecksNotStarted && action.responsible == Responsibility::You
        }));
        assert_eq!(
            r.actions
                .last()
                .and_then(|step| step.unavailable.as_deref()),
            Some("Checks haven't run yet")
        );

        // Repos without required reviews shouldn't also suggest requesting review.
        let no_review_required = PullRequestSnapshot {
            approved_by: Vec::new(),
            review_decision: None,
            ..blocked_without_checks.clone()
        };
        f.pull_requests = vec![&no_review_required];
        f.agent_review = Some(AgentReviewFact {
            head_sha: no_review_required.head_sha.clone(),
            approved: true,
        });
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.rule, RuleId::PrChecksNotStarted);
        assert!(
            s.pending_actions
                .iter()
                .all(|action| action.rule != RuleId::PrReviewNotRequested)
        );

        // Unreviewed PR with no required review still prioritizes agent review over starting checks.
        f.agent_review = None;
        assert_eq!(evaluate(&f).rule, RuleId::PrAgentReviewNeeded);
        f.agent_review = Some(AgentReviewFact {
            head_sha: no_review_required.head_sha.clone(),
            approved: true,
        });

        // Once checks begin running, the stream returns to Waiting on checks.
        let checks_running = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Pending,
                pending: 1,
                ..no_checks.clone()
            },
            ..blocked_without_checks.clone()
        };
        f.pull_requests = vec![&checks_running];
        let r = evaluate(&f);
        assert_eq!(r.category, ReadinessCategory::Waiting);
        assert_eq!(r.rule, RuleId::PrChecksPending);

        // Working session suppresses it in the header while keeping it in pending_actions.
        f.pull_requests = vec![&blocked_without_checks];
        f.sessions = vec![session(SessionState::Working, 0)];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.rule, RuleId::SessionWorking);
        assert!(
            s.pending_actions
                .iter()
                .any(|action| action.rule == RuleId::PrChecksNotStarted)
        );
        f.sessions.clear();

        // Snoozed and Done override it.
        f.attention = Attention::Snoozed;
        assert_eq!(evaluate(&f).rule, RuleId::Snoozed);
        f.attention = Attention::Done;
        assert_eq!(evaluate(&f).rule, RuleId::Done);
    }

    /// Right after a push GitHub shows the new head before its checks are
    /// queued. That's still waiting on checks, not a head that's done.
    #[test]
    fn a_push_waiting_for_its_checks_waits_instead_of_asking_for_a_review() {
        let no_checks = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let held_off = [
            RuleId::PrAgentReviewNeeded,
            RuleId::PrChecksNotStarted,
            RuleId::PrReviewNotRequested,
            RuleId::PrReadyToMerge,
        ];
        let code = |waiting_for_checks| {
            Some(Ok(LocalChangesFact {
                has_commits: true,
                dirty: false,
                review: LocalReviewState::Current,
                unpushed: false,
                waiting_for_github: false,
                waiting_for_checks,
            }))
        };
        // Blocked (would ask to start checks), clean (would offer Merge), and
        // needing a review (would ask to request one).
        let blocked = PullRequestSnapshot {
            review_decision: None,
            merge_state: "blocked".to_owned(),
            checks: no_checks.clone(),
            ..pr(7)
        };
        let clean = PullRequestSnapshot {
            review_decision: None,
            checks: no_checks.clone(),
            ..pr(7)
        };
        let review_required = PullRequestSnapshot {
            merge_state: "blocked".to_owned(),
            checks: no_checks.clone(),
            ..pr(7)
        };
        let mut f = facts();
        for pull in [&blocked, &clean, &review_required] {
            f.pull_requests = vec![pull];
            f.local_changes = code(true);
            f.agent_review = None;
            let r = evaluate(&f);
            assert_eq!(
                (r.rule, r.category, &*r.next_action),
                (
                    RuleId::PrChecksPending,
                    ReadinessCategory::Waiting,
                    "Waiting for checks to start on #7"
                )
            );
            let s = crate::status::project(&f, None);
            assert!(
                s.pending_actions
                    .iter()
                    .all(|action| !held_off.contains(&action.rule)),
                "{:?}",
                s.pending_actions
            );

            // Fixes are still re-reviewed at once.
            f.agent_review = Some(AgentReviewFact {
                head_sha: "c0".to_owned(),
                approved: true,
            });
            assert_eq!(evaluate(&f).rule, RuleId::PrAgentReReviewNeeded);

            // A repository without checks asks for the review right away.
            f.agent_review = None;
            f.local_changes = code(false);
            assert_eq!(evaluate(&f).rule, RuleId::PrAgentReviewNeeded);
        }
    }

    #[test]
    fn checks_not_started_respects_boundaries() {
        let no_checks = ChecksSummary {
            state: ChecksState::None,
            passed: 0,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
        let base_pr = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            mergeable: Mergeability::Mergeable,
            merge_state: "blocked".to_owned(),
            checks: no_checks.clone(),
            ..pr(45)
        };

        // GitHub still computing mergeability stays Waiting (PrMergeBlocked).
        let unknown_mergeable = PullRequestSnapshot {
            mergeable: Mergeability::Unknown,
            ..base_pr.clone()
        };
        let mut f = facts();
        f.pull_requests = vec![&unknown_mergeable];
        assert_eq!(evaluate(&f).rule, RuleId::PrMergeBlocked);

        let unknown_state = PullRequestSnapshot {
            merge_state: "unknown".to_owned(),
            ..base_pr.clone()
        };
        f.pull_requests = vec![&unknown_state];
        assert_eq!(evaluate(&f).rule, RuleId::PrMergeBlocked);

        // Behind base stays Waiting (PrMergeBlocked).
        let behind = PullRequestSnapshot {
            merge_state: "behind".to_owned(),
            ..base_pr.clone()
        };
        f.pull_requests = vec![&behind];
        assert_eq!(evaluate(&f).rule, RuleId::PrMergeBlocked);

        // Passing checks with blocked merge_state stays Waiting (PrMergeBlocked).
        let passing_blocked = PullRequestSnapshot {
            checks: ChecksSummary {
                state: ChecksState::Passing,
                passed: 1,
                ..no_checks.clone()
            },
            ..base_pr.clone()
        };
        f.pull_requests = vec![&passing_blocked];
        assert_eq!(evaluate(&f).rule, RuleId::PrMergeBlocked);

        // Review required without CI stays PrReviewNotRequested (not checks not started).
        let review_required = PullRequestSnapshot {
            approved_by: Vec::new(),
            review_decision: Some(ReviewDecision::ReviewRequired),
            ..base_pr.clone()
        };
        f.pull_requests = vec![&review_required];
        f.agent_review = Some(AgentReviewFact {
            head_sha: review_required.head_sha.clone(),
            approved: true,
        });
        assert_eq!(evaluate(&f).rule, RuleId::PrReviewNotRequested);

        // Clean PR with no checks is ready to merge.
        let clean_no_checks = PullRequestSnapshot {
            merge_state: "clean".to_owned(),
            ..base_pr.clone()
        };
        f.pull_requests = vec![&clean_no_checks];
        assert_eq!(evaluate(&f).rule, RuleId::PrReadyToMerge);

        // Stacked PR whose base PR hasn't merged yet waits on the base PR.
        f.pull_requests = vec![&base_pr];
        f.base_pull_request = Some((10, PullRequestState::Open));
        assert_eq!(evaluate(&f).rule, RuleId::PrBaseNotMerged);
        f.base_pull_request = None;

        // Conflicts outrank unstarted checks.
        let conflicting = PullRequestSnapshot {
            mergeable: Mergeability::Conflicting,
            ..base_pr.clone()
        };
        f.pull_requests = vec![&conflicting];
        assert_eq!(evaluate(&f).rule, RuleId::PrConflicts);

        // Open review threads can themselves cause merge_state == "blocked"
        // (conversation resolution required), so don't report unstarted checks.
        let open_thread = PullRequestSnapshot {
            unresolved_threads: 1,
            ..base_pr.clone()
        };
        f.pull_requests = vec![&open_thread];
        let r = evaluate(&f);
        let s = crate::status::project(&f, None);
        assert_eq!(r.rule, RuleId::PrReviewCommentsOpen);
        assert!(
            s.pending_actions
                .iter()
                .all(|action| action.rule != RuleId::PrChecksNotStarted)
        );
        assert_ne!(
            merge_blocker(&open_thread).as_deref(),
            Some("Checks haven't run yet")
        );
    }

    #[test]
    fn finished_agent_review_clears_on_closed_pr_or_newer_session() {
        use crate::status::InboxGroup;

        let review = || SessionFact {
            reviews: Some(12),
            ..claude(SessionState::Idle)
        };
        let requested = PullRequestSnapshot {
            viewer_is_author: false,
            author: Some("ana".to_owned()),
            review_requested_from_viewer: true,
            ..pr(12)
        };
        let check = |f: &Facts<'_>| {
            let r = evaluate(f);
            let s = crate::status::project(f, None);
            let pending = s
                .pending_actions
                .iter()
                .any(|action| action.rule == RuleId::AgentReviewFinished);
            (r.rule, s.group, pending)
        };

        let mut f = facts();
        f.sessions = vec![review()];
        f.pull_requests = vec![&requested];
        assert_eq!(
            check(&f),
            (
                RuleId::AgentReviewFinished,
                Some(InboxGroup::NeedsYou),
                true
            )
        );
        assert_eq!(evaluate(&f).next_action, "Read Claude Code's review of #12");

        // Merged, closed, or missing PRs clear the local review completely.
        let merged = PullRequestSnapshot {
            state: PullRequestState::Merged,
            ..requested.clone()
        };
        f.pull_requests = vec![&merged];
        assert_eq!(check(&f), (RuleId::PrMerged, Some(InboxGroup::Idle), false));

        let closed = PullRequestSnapshot {
            state: PullRequestState::Closed,
            ..requested.clone()
        };
        f.pull_requests = vec![&closed];
        assert_eq!(check(&f), (RuleId::PrClosed, Some(InboxGroup::Idle), false));

        f.pull_requests = Vec::new();
        assert_ne!(check(&f).0, RuleId::AgentReviewFinished);
        assert!(!check(&f).2);

        // A newer session supersedes an older unreviewed local review.
        f.pull_requests = vec![&requested];
        f.sessions = vec![
            SessionFact {
                reviewed: true,
                ..session(SessionState::Idle, 0)
            },
            review(),
        ];
        assert_eq!(
            check(&f),
            (
                RuleId::PrReviewRequestedFromYou,
                Some(InboxGroup::NeedsYou),
                false,
            )
        );

        f.sessions = vec![session(SessionState::Working, 0), review()];
        assert_eq!(
            check(&f),
            (RuleId::SessionWorking, Some(InboxGroup::Working), false)
        );
    }

    fn finished_review_status(
        pull: &PullRequestSnapshot,
        agent_review: Option<AgentReviewFact>,
    ) -> (RuleId, Option<crate::status::InboxGroup>, bool) {
        let mut f = facts();
        f.sessions = vec![SessionFact {
            reviews: Some(12),
            ..claude(SessionState::Idle)
        }];
        f.pull_requests = vec![pull];
        f.agent_review = agent_review;
        let (r, s) = (evaluate(&f), crate::status::project(&f, None));
        let pending = s
            .pending_actions
            .iter()
            .any(|action| action.rule == RuleId::AgentReviewFinished);
        (r.rule, s.group, pending)
    }

    #[test]
    fn finished_agent_review_clears_once_teammate_pr_moves_past_review() {
        use crate::status::InboxGroup;

        let teammate = PullRequestSnapshot {
            viewer_is_author: false,
            author: Some("ana".to_owned()),
            ..pr(12)
        };
        // Voluntary review, re-review after push, or re-request after approval stays actionable.
        assert_eq!(
            finished_review_status(&teammate, None).0,
            RuleId::AgentReviewFinished
        );
        let changed = PullRequestSnapshot {
            viewer_review: Some(ReviewState::ChangesRequested),
            viewer_reviewed_commit: Some("c0".to_owned()),
            head_sha: "c1".to_owned(),
            ..teammate.clone()
        };
        assert_eq!(
            finished_review_status(&changed, None).0,
            RuleId::AgentReviewFinished
        );
        let re_requested = PullRequestSnapshot {
            review_requested_from_viewer: true,
            viewer_review: Some(ReviewState::Approved),
            ..teammate.clone()
        };
        assert_eq!(
            finished_review_status(&re_requested, None).0,
            RuleId::AgentReviewFinished
        );

        // Approving or requesting changes on the current head clears the local review.
        let approved = PullRequestSnapshot {
            viewer_review: Some(ReviewState::Approved),
            ..teammate.clone()
        };
        assert_eq!(
            finished_review_status(&approved, None),
            (RuleId::PrYouApproved, Some(InboxGroup::Waiting), false)
        );
        let waiting = PullRequestSnapshot {
            viewer_review: Some(ReviewState::ChangesRequested),
            viewer_reviewed_commit: Some("c1".to_owned()),
            head_sha: "c1".to_owned(),
            ..teammate
        };
        assert_eq!(
            finished_review_status(&waiting, None),
            (
                RuleId::PrWaitingForChanges,
                Some(InboxGroup::Waiting),
                false,
            )
        );
    }

    #[test]
    fn finished_agent_review_clears_once_your_pr_moves_past_review() {
        use crate::status::InboxGroup;

        // Bot requests stay actionable; human review, auto-merge, and merge queue clear it.
        let yours = pr(12);
        let bot_requested = PullRequestSnapshot {
            review_requested_from: vec!["copilot".to_owned()],
            review_requested_from_bots: vec!["copilot".to_owned()],
            ..yours.clone()
        };
        assert_eq!(
            finished_review_status(&yours, None).0,
            RuleId::AgentReviewFinished
        );
        assert_eq!(
            finished_review_status(&bot_requested, None).0,
            RuleId::AgentReviewFinished
        );

        let person_requested = PullRequestSnapshot {
            review_requested_from: vec!["ana".to_owned()],
            ..yours.clone()
        };
        assert_eq!(
            finished_review_status(&person_requested, None),
            (RuleId::PrAwaitingReview, Some(InboxGroup::Waiting), false)
        );
        let person_approved = PullRequestSnapshot {
            approved_by: vec!["ana".to_owned()],
            review_decision: Some(ReviewDecision::Approved),
            ..yours.clone()
        };
        assert_eq!(
            finished_review_status(&person_approved, None),
            (RuleId::PrReadyToMerge, Some(InboxGroup::NeedsYou), false)
        );
        let agent_ok = Some(AgentReviewFact {
            head_sha: yours.head_sha.clone(),
            approved: true,
        });
        let auto_merge = PullRequestSnapshot {
            review_decision: None,
            auto_merge: true,
            ..yours.clone()
        };
        assert_eq!(
            finished_review_status(&auto_merge, agent_ok.clone()),
            (RuleId::PrAutoMerge, Some(InboxGroup::Waiting), false)
        );
        let queued = PullRequestSnapshot {
            in_merge_queue: true,
            ..yours
        };
        assert_eq!(
            finished_review_status(&queued, agent_ok),
            (RuleId::PrMergeQueued, Some(InboxGroup::Waiting), false)
        );
    }
}
