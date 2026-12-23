//! The meat proxy score: how much of the work is a person thinking, and how
//! much is pushing buttons for agents. Pure rules; `metrics` reads the history
//! they're applied to.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionKind;
use crate::domain::text_enum;

/// Fewer items than this in a period, or a day, are too few to grade.
pub const MINIMUM_ITEMS: u32 = 5;
const WAGYU: u32 = 80;
const TOP_LEVEL: u32 = 12;
const A5_LEVEL: u32 = 8;
/// "Keep going" messages are at most this many words.
const NUDGE_WORDS: usize = 6;

text_enum!(
    /// What an item in the score was. Each source is worth a fixed amount.
    MeatSource {
        /// A completed agent turn.
        AgentSteps => "agent_steps",
        Approvals => "approvals",
        /// Starting or retrying an agent's work with a button.
        Starts => "starts",
        /// "Continue", "yes, go ahead", and the like.
        KeepGoing => "keep_going",
        /// Commits, pushes, pull requests, and merges.
        Shipping => "shipping",
        /// Answers to agents' questions and workflow reviews.
        Answers => "answers",
        Prompts => "prompts",
        /// A stream's intent and context doc.
        Context => "context",
        Comments => "comments",
        /// Declining, interrupting, and undoing.
        Stops => "stops",
        Workflows => "workflows",
    }
);

impl MeatSource {
    /// Out of 100.
    pub const fn points(self) -> u32 {
        match self {
            Self::AgentSteps | Self::Approvals | Self::Starts | Self::KeepGoing => 100,
            Self::Shipping | Self::Answers => 50,
            Self::Prompts | Self::Context | Self::Comments | Self::Stops | Self::Workflows => 0,
        }
    }
}

text_enum!(
    /// The grade for a score, lowest first.
    MeatCut {
        Shank => "shank",
        Chuck => "chuck",
        Sirloin => "sirloin",
        Ribeye => "ribeye",
        Wagyu => "wagyu",
    }
);

impl MeatCut {
    pub const fn of(score: u32) -> Self {
        match score {
            0..20 => Self::Shank,
            20..40 => Self::Chuck,
            40..60 => Self::Sirloin,
            60..WAGYU => Self::Ribeye,
            WAGYU.. => Self::Wagyu,
        }
    }
}

/// Raw points over some items. Longer periods add these up, so a busy hour
/// weighs more than a quiet one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub points: u32,
    pub count: u32,
}

impl Tally {
    pub fn add(&mut self, source: MeatSource) {
        self.points = self.points.saturating_add(source.points());
        self.count = self.count.saturating_add(1);
    }

    /// The average, rounded down so it always sits in its cut. `None` when
    /// there's too little to grade.
    pub fn score(self) -> Option<u32> {
        (self.count >= MINIMUM_ITEMS)
            .then(|| self.points.checked_div(self.count))
            .flatten()
    }
}

/// Wagyu days in a row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MeatStreak {
    pub days: u32,
    /// The BMS level: one for each day, up to 12.
    pub level: u32,
    /// BMS 8 and up.
    pub a5: bool,
}

impl MeatStreak {
    /// From each local day's items. A day without a grade pauses the streak
    /// and a low one ends it, except today, which isn't over.
    pub(crate) fn over(days: &BTreeMap<i64, Tally>, today: i64) -> Self {
        let mut streak = 0_u32;
        for (day, tally) in days.range(..=today) {
            match tally.score() {
                Some(WAGYU..) => streak = streak.saturating_add(1),
                Some(_) if *day != today => streak = 0,
                Some(_) | None => {}
            }
        }
        let level = streak.min(TOP_LEVEL);
        Self {
            days: streak,
            level,
            a5: level >= A5_LEVEL,
        }
    }
}

/// The few logged arguments that change what an action is worth, as the
/// query in `metrics` picks them out.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Details {
    /// A message's words, and how many files came with it.
    text: Option<String>,
    files: Option<u32>,
    /// An approval's answer.
    decision: Option<String>,
    /// 1 when the action wrote a stream's intent.
    intent: u32,
    /// A `StreamRunChoice`, read loosely since older ones may differ.
    choice: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Classified {
    Scored(MeatSource),
    /// A person did it, but it says nothing about who's doing the work.
    Touch,
    /// Logged as a person's, though the app did it by itself.
    Background,
}

/// What an action in a person's name counts as.
#[expect(
    clippy::too_many_lines,
    reason = "List every action explicitly so new ones must choose what they're worth."
)]
pub(crate) fn classify(kind: ActionKind, details: &Details) -> Classified {
    use ActionKind as Kind;
    use Classified::{Background, Scored, Touch};
    match kind {
        Kind::RetrySession
        | Kind::StartAgentTask
        | Kind::StartLocalReview
        | Kind::StartPlanning
        | Kind::StartStreamWork
        | Kind::StartIssueWork
        | Kind::RespondToIssueComment
        | Kind::PreparePullRequest
        | Kind::ReReviewPullRequest
        | Kind::AddressPullRequestComments
        | Kind::SetUpPreview
        | Kind::RediscoverPreviewServers
        | Kind::RunWorkflowNow
        | Kind::StartWorkflowInStream
        | Kind::RetryWorkflowRun => Scored(MeatSource::Starts),

        Kind::CommitChanges
        | Kind::CreatePullRequest
        | Kind::EditPullRequest
        | Kind::MarkPullRequestReady
        | Kind::PushPullRequest
        | Kind::UpdatePullRequest
        | Kind::MergePullRequest
        | Kind::PostAgentReview => Scored(MeatSource::Shipping),

        Kind::AnswerSessionQuestion | Kind::AnswerWorkflowReview => Scored(MeatSource::Answers),

        Kind::StartSession => Scored(MeatSource::Prompts),
        // Sending a queued message later is bookkeeping: it scored when queued.
        Kind::SendFollowUp | Kind::SteerSession | Kind::QueueSessionMessage => {
            let nudge = details.files.unwrap_or(0) == 0
                && details.text.as_deref().is_some_and(is_nudge);
            Scored(if nudge {
                MeatSource::KeepGoing
            } else {
                MeatSource::Prompts
            })
        }

        Kind::ResolveApproval => match details.decision.as_deref() {
            Some("accept" | "accept_for_session") => Scored(MeatSource::Approvals),
            Some("decline") => Scored(MeatSource::Stops),
            _ => Touch,
        },
        Kind::ContinueStreamRun => continued(details.choice.as_ref()),

        Kind::CreateStream | Kind::EditStream => {
            if details.intent == 0 {
                Touch
            } else {
                Scored(MeatSource::Context)
            }
        }
        Kind::EditContext | Kind::RestoreContextVersion => Scored(MeatSource::Context),

        Kind::AddReviewComment
        | Kind::ReplyToReviewComment
        | Kind::EditReviewComment
        | Kind::CommentOnPullRequest
        | Kind::AddContextComment
        | Kind::EditContextComment => Scored(MeatSource::Comments),

        Kind::InterruptSession
        | Kind::StopStreamRun
        | Kind::CancelWorkflowRun
        | Kind::UndoContextEdits => Scored(MeatSource::Stops),

        Kind::SaveTaskDefinition
        | Kind::SaveSharedNode
        | Kind::CreateWorkflow
        | Kind::CreateAttachedWorkflow
        | Kind::CopyWorkflow
        | Kind::ImportWorkflow
        | Kind::EditWorkflow
        | Kind::CreateTrigger
        | Kind::EditTrigger
        | Kind::SaveTriggerSource => Scored(MeatSource::Workflows),

        Kind::DeleteTaskDefinition
        | Kind::SetTaskMapping
        | Kind::CheckForUpdates
        | Kind::UpdateAndRestart
        | Kind::SetSettings
        | Kind::SetAgentPreference
        | Kind::RenameDevice
        | Kind::SetRemoteAccessConfig
        | Kind::CreatePairingCode
        | Kind::CancelPairingCode
        | Kind::RevokePairedDevice
        | Kind::SaveRemoteHost
        | Kind::RemoveRemoteHost
        | Kind::RegisterRepository
        | Kind::RemoveRepository
        | Kind::SetRepositoryCommands
        | Kind::SetRepositoryServers
        | Kind::SetRepositoryAgentConfigTrust
        | Kind::SetRepositoryExcludedFiles
        | Kind::AddContextImage
        | Kind::MoveStream
        | Kind::SetParent
        | Kind::SetStreamWorkflow
        | Kind::SetInvolvement
        | Kind::SetAttention
        | Kind::ClearReviewComments
        | Kind::SyncReviewCommentsToGithub
        | Kind::DeleteReviewComment
        | Kind::SetReviewCommentStatus
        | Kind::StageFiles
        | Kind::UnstageFiles
        | Kind::CheckContextCommentTasks
        | Kind::DeleteContextComment
        | Kind::ReactToContextComment
        | Kind::ResolveContextThread
        | Kind::DiscardStream
        | Kind::SetNote
        | Kind::SetWorkType
        | Kind::LinkSource
        | Kind::UnlinkSource
        | Kind::SetCommentState
        | Kind::EnsureEnvironment
        | Kind::PullLatest
        | Kind::UseLocalCheckout
        | Kind::RetireEnvironment
        | Kind::ReleaseEnvironment
        | Kind::RecreateEnvironment
        | Kind::OpenTerminal
        | Kind::RunRepositoryCommand
        | Kind::CloseTerminal
        | Kind::StartPreview
        | Kind::StopPreview
        | Kind::EditPageStyles
        | Kind::OpenSetupTerminal
        | Kind::CloseSetupTerminal
        | Kind::CancelRefillResume
        | Kind::CancelQueuedMessage
        | Kind::SendQueuedMessage
        | Kind::EndSession
        | Kind::AttachPullRequest
        | Kind::LinkPullRequest
        | Kind::TrackPullRequest
        | Kind::RefreshPullRequest
        | Kind::RequestReview
        | Kind::ClosePullRequest
        | Kind::ReopenPullRequest
        | Kind::DismissReviewThreads
        | Kind::ResolveReviewThreads
        | Kind::RemoveWorktree
        | Kind::PruneWorktrees
        | Kind::CleanUpWorktrees
        | Kind::DeleteTrigger
        | Kind::EnableTriggerSource
        | Kind::PauseTriggerSource
        | Kind::DeleteTriggerSource
        | Kind::EnableWorkflow
        | Kind::PauseWorkflow
        | Kind::ArchiveWorkflow
        | Kind::ReviewWorkflowRun
        | Kind::DeleteWorkflowMemory
        | Kind::ApproveWorkflow
        | Kind::AttachWorkflow
        | Kind::SetRepositoryWorkflow
        | Kind::ArchiveSharedNode => Touch,

        // The interface sends these by itself: when a stream opens, when a
        // turn ends, or once an agent's edit has been on screen for a second.
        Kind::EnsureOracleStream
        | Kind::AcceptContextEdits
        | Kind::RefreshSource
        | Kind::SuggestSessionFollowUp
        | Kind::SetSourcesRead
        | Kind::MarkSessionReviewed
        // Agents, sync, and the runner send these; never a person.
        | Kind::NameStream
        | Kind::AddReviewFinding
        | Kind::ReportReviewCoverage
        | Kind::AgentEditContext
        | Kind::SavePreviewSetup
        | Kind::NameSession
        | Kind::ResumeAfterRefill
        | Kind::StartBuilding
        | Kind::ReceiveExternalEvent
        | Kind::UpdateReviewComment
        | Kind::AdmitWorkflowRun
        | Kind::ExpireWorkflow
        | Kind::SaveWorkflowMemory
        | Kind::ExpireWorkflowRun
        | Kind::AdvanceWorkflowRun
        | Kind::AdvanceStreamRun => Background,
    }
}

/// Continuing a stream's workflow: starting a step is a button push, leaving
/// a review step without starting the next one is an answer, and only picking
/// a step is neither.
fn continued(choice: Option<&serde_json::Value>) -> Classified {
    let field = |name: &str| choice.and_then(|choice| choice.get(name));
    let has_agent = field("agent").is_some_and(|agent| !agent.is_null());
    let starts = field("start").and_then(serde_json::Value::as_bool) == Some(true);
    match field("kind").and_then(serde_json::Value::as_str) {
        Some("start" | "start_state_action") => Classified::Scored(MeatSource::Starts),
        Some("follow" | "move") if has_agent || starts => Classified::Scored(MeatSource::Starts),
        Some("follow") => Classified::Scored(MeatSource::Answers),
        _ => Classified::Touch,
    }
}

/// Whether a message only tells the agent to carry on. It goes by wording:
/// "fix the login bug" is short, but it's a real prompt.
fn is_nudge(text: &str) -> bool {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|word| !word.is_empty())
        .collect();
    words.len() <= NUDGE_WORDS
        && words.iter().any(|word| says_go(word))
        && words.iter().all(|word| says_go(word) || is_filler(word))
}

fn says_go(word: &str) -> bool {
    matches!(
        word,
        "continue"
            | "keep"
            | "going"
            | "go"
            | "ahead"
            | "yes"
            | "yep"
            | "yeah"
            | "yup"
            | "y"
            | "ok"
            | "okay"
            | "k"
            | "sure"
            | "proceed"
            | "resume"
            | "next"
            | "lgtm"
            | "approved"
            | "do"
            | "ship"
            | "good"
            | "great"
            | "perfect"
    )
}

/// Words that may sit beside those without adding an instruction.
fn is_filler(word: &str) -> bool {
    matches!(
        word,
        "please"
            | "it"
            | "that"
            | "the"
            | "to"
            | "on"
            | "and"
            | "with"
            | "step"
            | "looks"
            | "sounds"
            | "thanks"
            | "let's"
            | "lets"
            | "now"
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    fn details(value: serde_json::Value) -> Details {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn cuts_change_at_their_edges() {
        for (score, cut) in [
            (0, MeatCut::Shank),
            (19, MeatCut::Shank),
            (20, MeatCut::Chuck),
            (39, MeatCut::Chuck),
            (40, MeatCut::Sirloin),
            (59, MeatCut::Sirloin),
            (60, MeatCut::Ribeye),
            (79, MeatCut::Ribeye),
            (80, MeatCut::Wagyu),
            (100, MeatCut::Wagyu),
        ] {
            assert_eq!(MeatCut::of(score), cut, "{score}");
        }
    }

    #[test]
    fn a_grade_needs_five_items_and_never_rounds_up_a_cut() {
        let mut tally = Tally::default();
        for _ in 0..4 {
            tally.add(MeatSource::Approvals);
        }
        assert_eq!(tally.score(), None);
        tally.add(MeatSource::Approvals);
        assert_eq!(tally.score(), Some(100));
        assert_eq!(
            Tally {
                points: 799,
                count: 10
            }
            .score(),
            Some(79)
        );
    }

    #[test]
    fn keep_going_goes_by_wording_not_length() {
        for text in [
            "continue",
            "Keep going!",
            "yes, go ahead",
            "LGTM 👍",
            "ok do it",
            "Looks good, proceed please",
            "let’s go",
        ] {
            assert!(is_nudge(text), "{text}");
        }
        for text in [
            "",
            "👍",
            "fix the login bug",
            "yes but rename it",
            "no",
            "it",
            "go go go go go go go",
        ] {
            assert!(!is_nudge(text), "{text}");
        }
        let message = |files: u32| {
            classify(
                ActionKind::SendFollowUp,
                &details(json!({"text": "keep going", "files": files})),
            )
        };
        assert_eq!(message(0), Classified::Scored(MeatSource::KeepGoing));
        assert_eq!(message(1), Classified::Scored(MeatSource::Prompts));
    }

    #[test]
    fn arguments_decide_what_some_actions_are_worth() {
        use ActionKind as Kind;
        use Classified::{Scored, Touch};
        for (kind, arguments, expected) in [
            (
                Kind::ResolveApproval,
                json!({"decision": "accept_for_session"}),
                Scored(MeatSource::Approvals),
            ),
            (
                Kind::ResolveApproval,
                json!({"decision": "decline"}),
                Scored(MeatSource::Stops),
            ),
            (
                Kind::EditStream,
                json!({"intent": 1}),
                Scored(MeatSource::Context),
            ),
            (Kind::EditStream, json!({"intent": 0}), Touch),
            (
                Kind::ContinueStreamRun,
                json!({"choice": {"kind": "start"}}),
                Scored(MeatSource::Starts),
            ),
            (
                Kind::ContinueStreamRun,
                json!({"choice": {"kind": "follow", "port": "next", "agent": null}}),
                Scored(MeatSource::Answers),
            ),
            (
                Kind::ContinueStreamRun,
                json!({"choice": {"kind": "follow", "port": "next", "agent": {"provider": "codex"}}}),
                Scored(MeatSource::Starts),
            ),
            (
                Kind::ContinueStreamRun,
                json!({"choice": {"kind": "move", "nodeId": "x", "agent": null}}),
                Touch,
            ),
        ] {
            assert_eq!(
                classify(kind, &details(arguments.clone())),
                expected,
                "{kind:?} {arguments}"
            );
        }
    }

    #[test]
    fn what_the_app_does_itself_is_background() {
        for kind in [
            ActionKind::SetSourcesRead,
            ActionKind::SuggestSessionFollowUp,
            ActionKind::RefreshSource,
            ActionKind::AcceptContextEdits,
        ] {
            assert_eq!(
                classify(kind, &Details::default()),
                Classified::Background,
                "{kind:?}"
            );
        }
        assert_eq!(
            classify(ActionKind::OpenTerminal, &Details::default()),
            Classified::Touch
        );
    }

    #[test]
    fn logged_kinds_read_back() {
        assert_eq!(
            "merge_pull_request".parse(),
            Ok(ActionKind::MergePullRequest)
        );
        assert!("retired_action".parse::<ActionKind>().is_err());
    }

    /// Days 0, 1, 2… with these scores; `None` is a day without a grade.
    fn streak(scores: &[Option<u32>], today: i64) -> MeatStreak {
        let days: BTreeMap<i64, Tally> = (0_i64..)
            .zip(scores)
            .map(|(day, score)| {
                let tally = score.map_or(
                    Tally {
                        points: 0,
                        count: MINIMUM_ITEMS - 1,
                    },
                    |score| Tally {
                        points: score * 10,
                        count: 10,
                    },
                );
                (day, tally)
            })
            .collect();
        MeatStreak::over(&days, today)
    }

    #[test]
    fn wagyu_days_in_a_row_raise_the_level() {
        assert_eq!(streak(&[], 0), MeatStreak::default());
        let seven = streak(&[Some(80); 7], 6);
        assert_eq!((seven.days, seven.level, seven.a5), (7, 7, false));
        let eight = streak(&[Some(80); 8], 7);
        assert_eq!((eight.level, eight.a5), (8, true));
        let long = streak(&[Some(95); 20], 19);
        assert_eq!((long.days, long.level), (20, 12));
    }

    #[test]
    fn days_off_pause_a_streak_and_low_days_end_it() {
        assert_eq!(streak(&[Some(90), None, Some(90)], 9).days, 2);
        assert_eq!(streak(&[Some(90), Some(79)], 9).days, 0);
        assert_eq!(streak(&[Some(90), Some(79), Some(80)], 9).days, 1);
        // Today isn't over, so it can only add.
        assert_eq!(streak(&[Some(90), Some(10)], 1).days, 1);
        assert_eq!(streak(&[Some(90), Some(80)], 1).days, 2);
    }
}
