//! A stream's run as a state machine.
//!
//! [`RunStatus`] is what a run is doing, with only what matters there. It's
//! private, so every change goes through a transition here. A run is saved and
//! shown as the flat [`SavedRun`], which SQL and the interface read.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::attached::{
    ApprovedWorkflow, LaunchAccess, RunOrigin, StepAgent, StreamStep, StreamStepStatus, place,
    starting_node, state_action_rule,
};
use super::validate::CLOSED_PORT;
use super::{NodeBody, PersonTask, StateActionRule, WorkflowDefinition, WorkflowNode};
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::ids::{ReviewCommentId, SessionId, StreamId, StreamRunId, WorkflowId};
use crate::pulls::PullRequestState;
use crate::sessions::SessionProvider;
use crate::stream_workflow::{StreamWorkflowStage, Tracking, WorkflowStage};
use crate::time::Timestamp;

pub(super) const DEFAULT_TIME_LIMIT_MINUTES: u32 = 120;

/// How a run that its stream's closing ended says so.
const CLOSED: &str = "The stream was closed.";

/// How a run that left through a Closed port says so.
const CLOSED_WITHOUT_MERGING: &str = "The pull request was closed without merging.";

pub(super) const STOPPED: &str = "Stopped. Nothing else starts until you continue.";

text_enum!(
    StreamRunState {
        /// The current step starts as soon as it can.
        Ready => "ready",
        Running => "running",
        NeedsYou => "needs_you",
        Finished => "finished",
        /// The stream switched to another workflow.
        Replaced => "replaced",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(from = "SavedRun", into = "SavedRun")]
#[ts(export, as = "SavedRun")]
pub struct StreamRun {
    pub id: StreamRunId,
    pub stream_id: StreamId,
    pub workflow_id: WorkflowId,
    pub revision: u32,
    pub definition: WorkflowDefinition,
    pub cursor: Option<String>,
    pub state_action_fingerprints: BTreeMap<String, String>,
    pub visit: u32,
    pub origin: RunOrigin,
    pub planning_session_id: Option<SessionId>,
    pub unchecked_fixes: Option<SessionProvider>,
    pub steps: Vec<StreamStep>,
    pub started_at: Timestamp,
    /// Set when an agent attached or retried this run so later step launches
    /// cannot escalate to Full access if Settings change meanwhile.
    pub(crate) launch_access: LaunchAccess,
    status: RunStatus,
    /// Kept after the step ends, for running it again.
    started_by: StartedBy,
    switch: Option<QueuedSwitch>,
    /// Shown as the detail when the status has none. Never decides anything.
    note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RunStatus {
    /// Starts as soon as it can.
    Ready(Work),
    Running(Work),
    Waiting {
        /// A person stopped it. Nothing starts until they continue.
        held: bool,
        reason: WaitReason,
    },
    Ended {
        held: bool,
        outcome: Outcome,
        at: Timestamp,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Work {
    /// The Flow step at the cursor.
    Step,
    StateAction {
        rule_id: String,
        /// The comments a person selected for it.
        comment_ids: Vec<ReviewCommentId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WaitReason {
    /// Nothing went wrong. The step is the person's to do or start.
    YourTurn,
    /// A session outside the workflow built this step. The person says when
    /// it's ready.
    ManualBuild,
    Stopped(String),
    /// It has asked what to do about its closed pull request. A later stop
    /// changes what it says, not that it asked.
    PullRequestClosed(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Finished(Option<String>),
    /// Reopening the stream attaches the workflow again.
    StreamClosed,
    Replaced(Option<String>),
}

/// Who started the current step.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StartedBy {
    Workflow,
    /// With the agent they chose, if any.
    Person(Option<StepAgent>),
}

/// The workflow to switch to once the current step ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QueuedSwitch {
    pub(super) workflow: Box<ApprovedWorkflow>,
    /// The step to enter; `None` uses the current stage.
    pub(super) node: Option<String>,
    /// Carried onto the replacement run.
    pub(super) launch_access: LaunchAccess,
}

/// A run as `run_json` stores it and the interface reads it.
#[derive(Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
struct SavedRun {
    id: StreamRunId,
    stream_id: StreamId,
    workflow_id: WorkflowId,
    /// The version this run keeps, whatever happens to the saved workflow.
    revision: u32,
    definition: WorkflowDefinition,
    /// The current Flow step, or `None` for a pure state-action workflow.
    #[serde(default)]
    #[ts(optional = nullable)]
    cursor: Option<String>,
    /// The state-action rule currently running (or queued to run), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    active_state_action: Option<String>,
    /// Last consumed condition fingerprint per automatic state-action rule id.
    #[serde(default)]
    state_action_fingerprints: BTreeMap<String, String>,
    /// Explicit local review comments selected for the current state-action step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    comment_ids: Vec<ReviewCommentId>,
    /// Changes whenever the run moves or a person continues it, so an old
    /// click can't act on a later step.
    visit: u32,
    state: StreamRunState,
    /// Why it's waiting, or how it ended.
    detail: Option<String>,
    /// A person stopped it. Nothing starts until they continue.
    held: bool,
    /// A person started the current step.
    person_started: bool,
    /// Whether a person picked this workflow for the stream.
    #[serde(default)]
    origin: RunOrigin,
    /// The agent the person chose for it.
    #[serde(default)]
    agent: Option<StepAgent>,
    /// The latest session started from the Planning action on this stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    planning_session_id: Option<SessionId>,
    /// The run has already asked what to do about its closed pull request.
    asked_about_close: bool,
    /// The workflow to switch to once the current step ends.
    switch_to: Option<Box<ApprovedWorkflow>>,
    /// The step to enter in `switch_to`; `None` uses the current stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    switch_to_node: Option<String>,
    /// The agent whose automatic fixes haven't been seen passing the
    /// repository's checks. The person is reminded at the pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    unchecked_fixes: Option<SessionProvider>,
    steps: Vec<StreamStep>,
    started_at: Timestamp,
    finished_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "LaunchAccess::is_default")]
    #[ts(skip)]
    launch_access: LaunchAccess,
    #[serde(default, skip_serializing_if = "LaunchAccess::is_default")]
    #[ts(skip)]
    switch_to_launch_access: LaunchAccess,
}

impl From<StreamRun> for SavedRun {
    fn from(run: StreamRun) -> Self {
        let state = run.state();
        let detail = run.detail().map(str::to_owned);
        let held = run.held();
        let person_started = run.person_started();
        let asked_about_close = run.asked_about_close();
        let finished_at = run.finished_at();
        let work = match run.status {
            RunStatus::Ready(work) | RunStatus::Running(work) => work,
            RunStatus::Waiting { .. } | RunStatus::Ended { .. } => Work::Step,
        };
        let (active_state_action, comment_ids) = match work {
            Work::Step => (None, Vec::new()),
            Work::StateAction {
                rule_id,
                comment_ids,
            } => (Some(rule_id), comment_ids),
        };
        let agent = match run.started_by {
            StartedBy::Person(agent) => agent,
            StartedBy::Workflow => None,
        };
        let (switch_to, switch_to_node, switch_to_launch_access) = run
            .switch
            .map_or((None, None, LaunchAccess::Standard), |switch| {
                (Some(switch.workflow), switch.node, switch.launch_access)
            });
        Self {
            id: run.id,
            stream_id: run.stream_id,
            workflow_id: run.workflow_id,
            revision: run.revision,
            definition: run.definition,
            cursor: run.cursor,
            active_state_action,
            state_action_fingerprints: run.state_action_fingerprints,
            comment_ids,
            visit: run.visit,
            state,
            detail,
            held,
            person_started,
            origin: run.origin,
            agent,
            planning_session_id: run.planning_session_id,
            asked_about_close,
            switch_to,
            switch_to_node,
            unchecked_fixes: run.unchecked_fixes,
            steps: run.steps,
            started_at: run.started_at,
            finished_at,
            launch_access: run.launch_access,
            switch_to_launch_access,
        }
    }
}

impl From<SavedRun> for StreamRun {
    fn from(saved: SavedRun) -> Self {
        let mut run = Self {
            id: saved.id,
            stream_id: saved.stream_id,
            workflow_id: saved.workflow_id,
            revision: saved.revision,
            definition: saved.definition,
            cursor: saved.cursor,
            state_action_fingerprints: saved.state_action_fingerprints,
            visit: saved.visit,
            origin: saved.origin,
            planning_session_id: saved.planning_session_id,
            unchecked_fixes: saved.unchecked_fixes,
            steps: saved.steps,
            started_at: saved.started_at,
            launch_access: saved.launch_access,
            status: RunStatus::Waiting {
                held: saved.held,
                reason: WaitReason::YourTurn,
            },
            started_by: if saved.person_started || saved.agent.is_some() {
                StartedBy::Person(saved.agent)
            } else {
                StartedBy::Workflow
            },
            switch: saved.switch_to.map(|workflow| QueuedSwitch {
                workflow,
                node: saved.switch_to_node,
                launch_access: saved.switch_to_launch_access,
            }),
            note: None,
        };
        let work = saved
            .active_state_action
            .map_or(Work::Step, |rule_id| Work::StateAction {
                rule_id,
                comment_ids: saved.comment_ids,
            });
        let ended = |outcome| RunStatus::Ended {
            held: saved.held,
            outcome,
            at: saved.finished_at.unwrap_or(saved.started_at),
        };
        run.status = match saved.state {
            StreamRunState::Ready | StreamRunState::Running => {
                run.note = saved.detail;
                if saved.state == StreamRunState::Ready {
                    RunStatus::Ready(work)
                } else {
                    RunStatus::Running(work)
                }
            }
            StreamRunState::NeedsYou => RunStatus::Waiting {
                held: saved.held,
                reason: match saved.detail {
                    detail if saved.asked_about_close => WaitReason::PullRequestClosed(detail),
                    Some(detail) => WaitReason::Stopped(detail),
                    None => run.resting_reason(),
                },
            },
            // `CLOSED` is how the saved shape tells this ending apart.
            StreamRunState::Finished if saved.detail.as_deref() == Some(CLOSED) => {
                ended(Outcome::StreamClosed)
            }
            StreamRunState::Finished => ended(Outcome::Finished(saved.detail)),
            StreamRunState::Replaced => ended(Outcome::Replaced(saved.detail)),
        };
        run
    }
}

/// What the tracked facts mean for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Destination {
    Stay,
    Move(String),
    Finish,
    /// The branch changed after review passed: return to this `ReviewClean`
    /// check step so the workflow re-evaluates and continues its review loop.
    ReturnToReview(String),
    /// The pull request closed without merging, and the run leaves through a
    /// Closed port to this end step.
    LeaveClosed(String),
    AskAboutClose,
    /// The pull request it asked about was reopened, so the step starts over.
    Reopened,
    /// An automatic step ran for this many minutes, its limit.
    TimedOut(u32),
}

impl StreamRun {
    pub(super) fn new(
        stream_id: StreamId,
        approved: ApprovedWorkflow,
        node: Option<&str>,
        now: Timestamp,
    ) -> Self {
        let mut run = Self {
            id: StreamRunId::generate(),
            stream_id,
            workflow_id: approved.definition.id,
            revision: approved.revision,
            definition: approved.definition,
            cursor: None,
            state_action_fingerprints: BTreeMap::new(),
            visit: 0,
            origin: RunOrigin::Default,
            planning_session_id: None,
            unchecked_fixes: None,
            steps: Vec::new(),
            started_at: now,
            launch_access: LaunchAccess::Standard,
            status: RunStatus::Waiting {
                held: false,
                reason: WaitReason::YourTurn,
            },
            started_by: StartedBy::Workflow,
            switch: None,
            note: None,
        };
        if let Some(node) = node {
            run.enter(node);
        } else {
            run.visit = 1;
        }
        run
    }

    pub const fn state(&self) -> StreamRunState {
        match &self.status {
            RunStatus::Ready(_) => StreamRunState::Ready,
            RunStatus::Running(_) => StreamRunState::Running,
            RunStatus::Waiting { .. } => StreamRunState::NeedsYou,
            RunStatus::Ended {
                outcome: Outcome::Replaced(_),
                ..
            } => StreamRunState::Replaced,
            RunStatus::Ended { .. } => StreamRunState::Finished,
        }
    }

    /// Why it's waiting, or how it ended.
    pub fn detail(&self) -> Option<&str> {
        match &self.status {
            RunStatus::Waiting {
                reason: WaitReason::Stopped(detail),
                ..
            } => Some(detail.as_str()),
            RunStatus::Waiting {
                reason: WaitReason::PullRequestClosed(detail),
                ..
            }
            | RunStatus::Ended {
                outcome: Outcome::Finished(detail) | Outcome::Replaced(detail),
                ..
            } => detail.as_deref(),
            RunStatus::Ended {
                outcome: Outcome::StreamClosed,
                ..
            } => Some(CLOSED),
            RunStatus::Ready(_) | RunStatus::Running(_) | RunStatus::Waiting { .. } => None,
        }
        .or(self.note.as_deref())
    }

    /// Adds something to show that isn't a reason the run stopped.
    pub(super) fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    /// A person stopped it. Nothing starts until they continue.
    pub const fn held(&self) -> bool {
        matches!(
            self.status,
            RunStatus::Waiting { held: true, .. } | RunStatus::Ended { held: true, .. }
        )
    }

    /// A person started the current step.
    pub const fn person_started(&self) -> bool {
        matches!(self.started_by, StartedBy::Person(_))
    }

    /// The agent the person chose for the current step.
    pub(crate) const fn agent(&self) -> Option<&StepAgent> {
        match &self.started_by {
            StartedBy::Person(agent) => agent.as_ref(),
            StartedBy::Workflow => None,
        }
    }

    pub const fn finished_at(&self) -> Option<Timestamp> {
        match self.status {
            RunStatus::Ended { at, .. } => Some(at),
            RunStatus::Ready(_) | RunStatus::Running(_) | RunStatus::Waiting { .. } => None,
        }
    }

    /// The workflow to switch to once the current step ends.
    pub fn switch_to(&self) -> Option<&ApprovedWorkflow> {
        self.switch.as_ref().map(|switch| &*switch.workflow)
    }

    const fn work(&self) -> Option<&Work> {
        match &self.status {
            RunStatus::Ready(work) | RunStatus::Running(work) => Some(work),
            RunStatus::Waiting { .. } | RunStatus::Ended { .. } => None,
        }
    }

    /// The state-action rule currently running (or queued to run), if any.
    pub fn active_state_action(&self) -> Option<&str> {
        match self.work() {
            Some(Work::StateAction { rule_id, .. }) => Some(rule_id),
            Some(Work::Step) | None => None,
        }
    }

    /// The comments a person selected for the current state action.
    pub(super) fn comment_ids(&self) -> &[ReviewCommentId] {
        match self.work() {
            Some(Work::StateAction { comment_ids, .. }) => comment_ids,
            Some(Work::Step) | None => &[],
        }
    }

    /// The running state action or Flow step, or an empty id for neither.
    pub(super) fn step_id(&self) -> String {
        self.active_state_action()
            .or(self.cursor.as_deref())
            .unwrap_or_default()
            .to_owned()
    }

    pub(super) const fn asked_about_close(&self) -> bool {
        matches!(
            self.status,
            RunStatus::Waiting {
                reason: WaitReason::PullRequestClosed(_),
                ..
            }
        )
    }

    /// Whether it ended by leaving through a Closed port.
    pub(super) fn ended_at_closed_exit(&self) -> bool {
        matches!(
            &self.status,
            RunStatus::Ended {
                outcome: Outcome::Finished(Some(detail)),
                ..
            } if detail == CLOSED_WITHOUT_MERGING
        )
    }

    pub(super) const fn ended_with_stream(&self) -> bool {
        matches!(
            self.status,
            RunStatus::Ended {
                outcome: Outcome::StreamClosed,
                ..
            }
        )
    }

    /// Whether the run is paused on a failed or interrupted Flow agent step
    /// that can be retried via `ContinueStreamRun { choice: Start { agent: None } }`.
    pub(crate) fn is_retryable_flow_agent_step(&self) -> bool {
        self.state() == StreamRunState::NeedsYou
            && matches!(
                self.cursor_node().map(|node| &node.body),
                Some(NodeBody::AgentTask { .. })
            )
            && self.steps.last().is_some_and(|step| {
                Some(step.node_id.as_str()) == self.cursor.as_deref()
                    && matches!(
                        step.status,
                        StreamStepStatus::Failed | StreamStepStatus::Interrupted
                    )
            })
    }

    pub(super) fn active_state_rule(&self) -> Option<&StateActionRule> {
        self.active_state_action()
            .and_then(|rule_id| state_action_rule(&self.definition, rule_id))
    }

    /// The step currently active: the running/queued state action if set,
    /// otherwise the Flow cursor node.
    pub(super) fn active_node(&self) -> Result<Option<&WorkflowNode>, CoreError> {
        if let Some(rule_id) = self.active_state_action() {
            return state_action_rule(&self.definition, rule_id)
                .map(|rule| Some(&rule.node))
                .ok_or_else(|| CoreError::invalid("This run points to a missing state action."));
        }
        let Some(cursor) = self.cursor.as_deref() else {
            return Ok(None);
        };
        self.definition
            .nodes
            .iter()
            .find(|node| node.id == cursor)
            .map(Some)
            .ok_or_else(|| CoreError::invalid("This run points to a missing step."))
    }

    pub(super) fn node(&self) -> Result<&WorkflowNode, CoreError> {
        self.active_node()?
            .ok_or_else(|| CoreError::invalid("This workflow has no current step."))
    }

    pub(crate) fn cursor_node(&self) -> Option<&WorkflowNode> {
        let cursor = self.cursor.as_deref()?;
        self.definition.nodes.iter().find(|node| node.id == cursor)
    }

    pub(super) fn stage(&self) -> Option<WorkflowStage> {
        let cursor = self.cursor.as_deref()?;
        place(&self.definition, cursor).map(|place| place.stage)
    }

    pub(crate) const fn is_active(&self) -> bool {
        !matches!(self.status, RunStatus::Ended { .. })
    }

    /// Whether a manual session moved this run into Build and it is waiting for
    /// the person (or workflow suggestions) to move it on.
    pub(super) const fn is_manual_build(&self) -> bool {
        matches!(
            self.status,
            RunStatus::Waiting {
                reason: WaitReason::ManualBuild,
                ..
            }
        )
    }

    /// Why it waits here when nothing went wrong, from its recorded steps.
    fn resting_reason(&self) -> WaitReason {
        let manual_build = self.stage() == Some(WorkflowStage::Build)
            && self.target("next").is_some()
            && self.steps.last().is_some_and(|step| {
                self.cursor.as_deref() == Some(step.node_id.as_str())
                    && step.visit == self.visit
                    && step.status == StreamStepStatus::Succeeded
                    && step.session_id.is_some()
            });
        if manual_build {
            WaitReason::ManualBuild
        } else {
            WaitReason::YourTurn
        }
    }

    /// Reminds the person to run checks against automatic fixes that weren't
    /// seen passing them, before they do `what`.
    pub(super) fn unchecked_reminder(&self, what: &str) -> Option<String> {
        self.unchecked_fixes.map(|provider| {
            format!(
                "MergeTray didn't see checks pass on automatic {} fixes. Run your repository checks before {what}.",
                provider.name()
            )
        })
    }

    /// What the person sees at a step waiting for them that has nothing else
    /// to say: at the pull request, a reminder about unchecked fixes.
    pub(super) fn handoff_reminder(&self) -> Option<String> {
        if self.state() != StreamRunState::NeedsYou || self.detail().is_some() {
            return None;
        }
        let what = match self.node().ok().map(|node| &node.body) {
            Some(NodeBody::YourTurn {
                task: PersonTask::OpenPullRequest,
            }) => "opening the pull request",
            Some(NodeBody::YourTurn {
                task: PersonTask::UpdatePullRequest,
            }) => "updating the pull request",
            _ => return None,
        };
        self.unchecked_reminder(what)
    }

    pub(super) fn running_step(&mut self) -> Option<&mut StreamStep> {
        self.steps
            .last_mut()
            .filter(|step| step.status == StreamStepStatus::Running)
    }

    fn set_status(&mut self, status: RunStatus) {
        self.status = status;
        self.note = None;
    }

    /// Waits at this step with nothing wrong.
    pub(super) fn rest(&mut self, held: bool) {
        let reason = self.resting_reason();
        self.set_status(RunStatus::Waiting { held, reason });
    }

    /// Waits for a person, saying why.
    pub(super) fn needs_you(&mut self, detail: impl Into<String>) {
        self.wait(self.held(), detail.into());
    }

    /// Waits, and starts nothing until a person continues.
    pub(super) fn hold(&mut self, detail: impl Into<String>) {
        self.wait(true, detail.into());
    }

    fn wait(&mut self, held: bool, detail: String) {
        let reason = if self.asked_about_close() {
            WaitReason::PullRequestClosed(Some(detail))
        } else {
            WaitReason::Stopped(detail)
        };
        self.set_status(RunStatus::Waiting { held, reason });
    }

    /// A person is continuing it.
    pub(super) fn release(&mut self) {
        if let RunStatus::Waiting { held, .. } = &mut self.status {
            *held = false;
        }
    }

    /// Drops the reason it stopped, unless its pull request is closed. Returns
    /// whether there was one.
    pub(super) fn clear_stopped(&mut self) -> bool {
        let stopped = matches!(
            self.status,
            RunStatus::Waiting {
                reason: WaitReason::Stopped(_),
                ..
            }
        );
        if stopped {
            self.rest(self.held());
        }
        stopped
    }

    /// Interrupts any running step and holds the run.
    pub(super) fn stop(&mut self, now: Timestamp) {
        self.end_step(
            StreamStepStatus::Interrupted,
            Some("Stopped.".to_owned()),
            now,
        );
        self.hold(STOPPED);
    }

    pub(super) fn time_out(&mut self, minutes: u32, now: Timestamp) {
        let detail = format!("Stopped: it reached its limit of {minutes} minutes.");
        self.end_step(StreamStepStatus::Interrupted, Some(detail.clone()), now);
        self.needs_you(detail);
    }

    pub(super) fn ask_about_close(&mut self, now: Timestamp) {
        let detail = CLOSED_WITHOUT_MERGING;
        self.end_step(StreamStepStatus::Interrupted, Some(detail.to_owned()), now);
        self.set_status(RunStatus::Waiting {
            held: self.held(),
            reason: WaitReason::PullRequestClosed(Some(format!("{detail} Reopen it to continue."))),
        });
    }

    /// The end step a closed pull request leads to: the current step's
    /// Closed port or, elsewhere in the Pull request stage, the Closed port of
    /// the stage's starting step. `None` asks the person instead.
    fn closed_exit(&self) -> Option<String> {
        let exit = |from: &str| {
            self.definition
                .edges
                .iter()
                .find(|edge| edge.from == from && edge.port == CLOSED_PORT)
                .map(|edge| edge.to.as_str())
        };
        let cursor = self.cursor.as_deref()?;
        let to = exit(cursor).or_else(|| {
            (self.stage() == Some(WorkflowStage::PullRequest))
                .then(|| starting_node(&self.definition, WorkflowStage::PullRequest))
                .flatten()
                .and_then(exit)
        })?;
        self.definition
            .nodes
            .iter()
            .any(|node| node.id == to && matches!(node.body, NodeBody::End { .. }))
            .then(|| to.to_owned())
    }

    /// Ends the run at `end` because its pull request closed without merging.
    pub(super) fn leave_closed(&mut self, end: &str, now: Timestamp) {
        let detail = CLOSED_WITHOUT_MERGING.to_owned();
        self.end_step(StreamStepStatus::Interrupted, Some(detail.clone()), now);
        self.cursor = Some(end.to_owned());
        self.visit = self.visit.saturating_add(1);
        self.end(Outcome::Finished(Some(detail)), now);
    }

    /// Waits for a person at the same step after its pull request is
    /// reopened. A step the close interrupted may have done some of its work,
    /// so it never starts again on its own.
    pub(super) fn reopened(&mut self) -> Result<(), CoreError> {
        self.visit = self.visit.saturating_add(1);
        self.rest(self.held());
        let interrupted = self.steps.last().is_some_and(|step| {
            self.cursor.as_deref() == Some(step.node_id.as_str())
                && step.status == StreamStepStatus::Interrupted
        });
        if interrupted {
            let label = self
                .active_node()?
                .map_or("this step", |node| node.label.as_str());
            self.needs_you(format!(
                "The pull request was reopened during “{label}”. Check what it did, then run it again."
            ));
        }
        Ok(())
    }

    /// Arrives at a step without starting it.
    pub(super) fn enter(&mut self, node_id: &str) {
        let automatic = place(&self.definition, node_id).is_some_and(|place| place.automatic);
        let ends = self
            .definition
            .nodes
            .iter()
            .any(|node| node.id == node_id && matches!(node.body, NodeBody::End { .. }));
        self.cursor = Some(node_id.to_owned());
        self.visit = self.visit.saturating_add(1);
        self.started_by = StartedBy::Workflow;
        let held = self.held();
        if !held && (automatic || ends) {
            self.set_status(RunStatus::Ready(Work::Step));
        } else {
            self.rest(held);
        }
    }

    /// Moves to an approved step and waits unless the person chose to start it.
    pub(super) fn move_to(
        &mut self,
        node_id: &str,
        agent: Option<StepAgent>,
        start: bool,
    ) -> Result<(), CoreError> {
        let node = self
            .definition
            .nodes
            .iter()
            .find(|node| node.id == node_id && self.cursor.as_deref() != Some(node.id.as_str()))
            .ok_or_else(|| CoreError::invalid("Choose a different step in this workflow."))?;
        let start = start || agent.is_some();
        if start && !matches!(node.body, NodeBody::AgentTask { .. }) {
            return Err(CoreError::invalid("This step isn't an agent task."));
        }
        self.enter(node_id);
        if start {
            self.start_by_person(agent);
        } else {
            // Waits at this step only. Later steps start as usual.
            self.rest(self.held());
        }
        Ok(())
    }

    /// Makes the current step ready to run as one the person started.
    pub(super) fn start_by_person(&mut self, agent: Option<StepAgent>) {
        self.started_by = StartedBy::Person(agent);
        self.set_status(RunStatus::Ready(Work::Step));
    }

    /// Starts the step they're waiting at, or starts it again.
    pub(super) fn restart_by_person(&mut self, agent: Option<StepAgent>) {
        self.visit = self.visit.saturating_add(1);
        self.start_by_person(agent);
    }

    pub(super) fn start_state_action_by_person(
        &mut self,
        rule_id: String,
        comment_ids: Vec<ReviewCommentId>,
        agent: Option<StepAgent>,
    ) {
        self.visit = self.visit.saturating_add(1);
        self.started_by = StartedBy::Person(agent);
        self.set_status(RunStatus::Ready(Work::StateAction {
            rule_id,
            comment_ids,
        }));
    }

    /// Claims an automatic state action for this occurrence of its condition.
    pub(super) fn claim_state_action(
        &mut self,
        rule_id: String,
        fingerprint: String,
        now: Timestamp,
    ) {
        let _previous = self
            .state_action_fingerprints
            .insert(rule_id.clone(), fingerprint);
        self.visit = self.visit.saturating_add(1);
        self.started_by = StartedBy::Workflow;
        self.run(
            Work::StateAction {
                rule_id,
                comment_ids: Vec::new(),
            },
            now,
        );
    }

    /// Records a step that ended without the workflow running it.
    fn record(&mut self, status: StreamStepStatus, session_id: Option<SessionId>, now: Timestamp) {
        self.steps.push(StreamStep {
            node_id: self.step_id(),
            visit: self.visit,
            status,
            automatic: false,
            session_id,
            previous_turn_id: None,
            port: None,
            findings: Vec::new(),
            detail: None,
            started_at: now,
            finished_at: Some(now),
        });
    }

    pub(super) fn record_skipped(&mut self, now: Timestamp) {
        self.record(StreamStepStatus::Skipped, None, now);
    }

    /// Records that Planning is done, with its session.
    pub(super) fn record_planned(&mut self, now: Timestamp) {
        self.record(StreamStepStatus::Succeeded, self.planning_session_id, now);
    }

    /// Whether this run is calmly parked at a step after a `ReviewClean` check
    /// in its current stage, and which check step it should return to when the
    /// branch changes after review passed.
    pub(crate) fn review_check_for_rework(&self) -> Option<String> {
        if !matches!(
            self.status,
            RunStatus::Waiting {
                held: false,
                reason: WaitReason::YourTurn,
            }
        ) {
            return None;
        }
        let cursor = self.cursor.as_deref()?;
        let stage = self.stage()?;
        if !self.is_post_review_step(cursor, stage) {
            return None;
        }
        for node in &self.definition.nodes {
            if place(&self.definition, &node.id).is_none_or(|p| p.stage != stage) {
                continue;
            }
            let NodeBody::Check { checks } = &node.body else {
                continue;
            };
            let clean_ports: Vec<&str> = checks
                .iter()
                .filter(|check| check.fact == super::WorkflowFact::ReviewClean)
                .map(|check| check.id.as_str())
                .collect();
            if clean_ports.is_empty() {
                continue;
            }
            // Guard against a custom graph where `otherwise` routes straight
            // back to a post-review step, which would oscillate without reviewing.
            let otherwise_reenters_post_review = self.definition.edges.iter().any(|edge| {
                edge.from == node.id
                    && edge.port == "otherwise"
                    && self.is_post_review_step(&edge.to, stage)
            });
            if otherwise_reenters_post_review {
                continue;
            }
            let starts: Vec<&str> = self
                .definition
                .edges
                .iter()
                .filter(|edge| edge.from == node.id && clean_ports.contains(&edge.port.as_str()))
                .map(|edge| edge.to.as_str())
                .collect();
            if self.reaches_in_post_review(starts, cursor, stage, &node.id) {
                return Some(node.id.clone());
            }
        }
        None
    }

    fn is_post_review_step(&self, node_id: &str, stage: WorkflowStage) -> bool {
        let Some(placed) = place(&self.definition, node_id) else {
            return false;
        };
        if placed.stage != stage || placed.starts_stage {
            return false;
        }
        self.definition
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .is_some_and(|node| {
                !matches!(
                    node.body,
                    NodeBody::Check { .. }
                        | NodeBody::End { .. }
                        | NodeBody::Planning
                        | NodeBody::YourTurn {
                            task: PersonTask::RespondToPullRequest,
                        }
                        | NodeBody::AgentTask {
                            purpose: Some(
                                crate::prompts::AgentTaskKind::LocalReview
                                    | crate::prompts::AgentTaskKind::AddressComments,
                            ),
                            ..
                        }
                )
            })
    }

    fn reaches_in_post_review(
        &self,
        starts: Vec<&str>,
        target: &str,
        stage: WorkflowStage,
        check_id: &str,
    ) -> bool {
        let mut seen = std::collections::HashSet::new();
        let mut queue: std::collections::VecDeque<&str> = starts.into_iter().collect();
        while let Some(current) = queue.pop_front() {
            if current == check_id || !seen.insert(current) {
                continue;
            }
            if !self.is_post_review_step(current, stage) {
                continue;
            }
            if current == target {
                return true;
            }
            for (edge, next) in self.definition.next_steps(current) {
                if edge.port != "failed" {
                    queue.push_back(next);
                }
            }
        }
        false
    }

    /// Leaves Planning for a build that `session_id` is doing outside the
    /// workflow.
    pub(super) fn enter_manual_build(
        &mut self,
        session_id: SessionId,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        self.record_planned(now);
        self.follow("build")?;
        self.record(StreamStepStatus::Succeeded, Some(session_id), now);
        self.rest(self.held());
        Ok(())
    }

    /// Claims the ready step, before any of its work.
    pub(super) fn claim(&mut self, now: Timestamp) -> Result<(), CoreError> {
        let RunStatus::Ready(work) = &self.status else {
            return Err(CoreError::invalid("This workflow has nothing to start."));
        };
        self.run(work.clone(), now);
        Ok(())
    }

    fn run(&mut self, work: Work, now: Timestamp) {
        self.set_status(RunStatus::Running(work));
        self.steps.push(StreamStep {
            node_id: self.step_id(),
            visit: self.visit,
            status: StreamStepStatus::Running,
            automatic: !self.person_started(),
            session_id: None,
            previous_turn_id: None,
            port: None,
            findings: Vec::new(),
            detail: None,
            started_at: now,
            finished_at: None,
        });
    }

    /// Ends the running step, if any, and waits there until the run moves.
    pub(super) fn end_step(
        &mut self,
        status: StreamStepStatus,
        detail: Option<String>,
        now: Timestamp,
    ) {
        if let Some(step) = self.running_step() {
            step.status = status;
            step.detail = detail;
            step.finished_at = Some(now);
            self.set_status(RunStatus::Waiting {
                held: false,
                reason: WaitReason::YourTurn,
            });
        }
    }

    pub(super) fn target(&self, port: &str) -> Option<String> {
        let cursor = self.cursor.as_deref()?;
        self.definition
            .edges
            .iter()
            .find(|edge| edge.from == cursor && edge.port == port)
            .map(|edge| edge.to.clone())
    }

    /// Leaves the current step, recording the connection on its latest visit.
    pub(super) fn follow(&mut self, port: &str) -> Result<(), CoreError> {
        let target = self
            .target(port)
            .ok_or_else(|| CoreError::invalid("That choice doesn't lead anywhere."))?;
        self.leave_for(port, &target);
        Ok(())
    }

    /// Goes to `target`, recording `port` as the way out.
    pub(super) fn leave_for(&mut self, port: &str, target: &str) {
        if let Some(step) = self.steps.last_mut() {
            step.port = Some(port.to_owned());
        }
        self.enter(target);
    }

    /// Applies how the running step ended.
    pub(super) fn complete(
        &mut self,
        status: StreamStepStatus,
        detail: Option<String>,
        now: Timestamp,
    ) -> Result<(), CoreError> {
        let rule = self.active_state_rule().cloned();
        let label = self.node()?.label.clone();
        self.end_step(status, detail.clone(), now);
        if let Some(rule) = rule {
            if status == StreamStepStatus::Succeeded
                && let Some(target) = rule.then_node
            {
                self.enter(&target);
                return Ok(());
            }
            self.visit = self.visit.saturating_add(1);
            self.started_by = StartedBy::Workflow;
            if status == StreamStepStatus::Succeeded {
                return Ok(());
            }
        } else {
            let port = match status {
                StreamStepStatus::Succeeded => Some("next"),
                StreamStepStatus::Failed => Some("failed"),
                StreamStepStatus::Running
                | StreamStepStatus::Interrupted
                | StreamStepStatus::Skipped => None,
            };
            if let Some(port) = port.filter(|port| self.target(port).is_some()) {
                return self.follow(port);
            }
        }
        self.needs_you(detail.unwrap_or_else(|| format!("“{label}” didn't finish.")));
        Ok(())
    }

    fn end(&mut self, outcome: Outcome, now: Timestamp) {
        self.switch = None;
        self.set_status(RunStatus::Ended {
            held: self.held(),
            outcome,
            at: now,
        });
    }

    /// Ends the run at its end step.
    pub(super) fn finish(&mut self, now: Timestamp) {
        self.end_step(StreamStepStatus::Succeeded, None, now);
        self.end(Outcome::Finished(None), now);
    }

    /// Ends the run at Done because its pull request merged.
    pub(super) fn merged(&mut self, detail: &str, now: Timestamp) {
        let detail = detail.to_owned();
        self.end_step(StreamStepStatus::Interrupted, Some(detail.clone()), now);
        if !self
            .cursor_node()
            .is_some_and(|node| matches!(node.body, NodeBody::End { .. }))
            && let Some(done) = starting_node(&self.definition, WorkflowStage::Done).or_else(|| {
                self.definition
                    .nodes
                    .iter()
                    .find(|node| matches!(node.body, NodeBody::End { .. }))
                    .map(|node| node.id.as_str())
            })
        {
            self.cursor = Some(done.to_owned());
            self.visit = self.visit.saturating_add(1);
        }
        self.end(Outcome::Finished(Some(detail)), now);
    }

    /// Ends the run because its stream closed. A step still running may have
    /// done some of its work.
    pub(super) fn close(&mut self, now: Timestamp) {
        self.end_step(StreamStepStatus::Interrupted, Some(CLOSED.to_owned()), now);
        self.end(Outcome::StreamClosed, now);
    }

    pub(super) fn replace(&mut self, detail: String, now: Timestamp) {
        self.end(Outcome::Replaced(Some(detail)), now);
    }

    /// Switches to `workflow` once the current step ends.
    pub(super) fn queue_switch(&mut self, workflow: ApprovedWorkflow, node: Option<String>) {
        self.switch = Some(QueuedSwitch {
            workflow: Box::new(workflow),
            node,
            launch_access: self
                .switch
                .as_ref()
                .map_or(LaunchAccess::Standard, |switch| switch.launch_access),
        });
    }

    /// The queued switch, if it's to this workflow.
    pub(super) fn switch_to_mut(&mut self, workflow_id: WorkflowId) -> Option<&mut QueuedSwitch> {
        self.switch
            .as_mut()
            .filter(|switch| switch.workflow.definition.id == workflow_id)
    }

    pub(super) const fn take_switch(&mut self) -> Option<QueuedSwitch> {
        self.switch.take()
    }

    /// Where the tracked facts put this run.
    pub(super) fn destination(
        &self,
        tracking: Tracking,
        now: Timestamp,
    ) -> Result<Destination, CoreError> {
        if !self.is_active() {
            return Ok(Destination::Stay);
        }
        let place = self
            .cursor
            .as_deref()
            .and_then(|cursor| place(&self.definition, cursor));
        let starting = || {
            starting_node(&self.definition, WorkflowStage::PullRequest)
                .map_or(Destination::Stay, |node| Destination::Move(node.to_owned()))
        };
        // Merged locally, it finishes, as it would when a pull request merges.
        if tracking.merged_locally && tracking.pull.is_none() {
            return Ok(Destination::Finish);
        }
        Ok(match tracking.pull {
            Some(PullRequestState::Merged) => Destination::Finish,
            Some(PullRequestState::Closed) if !self.asked_about_close() => self
                .closed_exit()
                .map_or(Destination::AskAboutClose, Destination::LeaveClosed),
            // A running step finishes first.
            Some(PullRequestState::Open)
                if self.state() != StreamRunState::Running
                    && self.active_state_action().is_none()
                    && tracking.stage == Some(WorkflowStage::PullRequest)
                    && self.stage().is_some_and(|stage| {
                        !matches!(stage, WorkflowStage::PullRequest | WorkflowStage::Done)
                    }) =>
            {
                starting()
            }
            // The pull request has everything, so there's nothing to update.
            Some(PullRequestState::Open)
                if self.state() == StreamRunState::NeedsYou
                    && place.is_some_and(|place| place.while_changed)
                    && tracking.stage == Some(WorkflowStage::PullRequest)
                    && tracking.detailed != Some(StreamWorkflowStage::Revise) =>
            {
                starting()
            }
            Some(PullRequestState::Open) if self.asked_about_close() => Destination::Reopened,
            _ if tracking.reworked => self
                .review_check_for_rework()
                .map_or(Destination::Stay, Destination::ReturnToReview),
            _ => self
                .time_limit_passed(now)?
                .map_or(Destination::Stay, Destination::TimedOut),
        })
    }

    /// Only automatic agent steps have a limit. A person watches their own.
    fn time_limit_passed(&self, now: Timestamp) -> Result<Option<u32>, CoreError> {
        let Some(step) = self.steps.last().filter(|step| {
            self.state() == StreamRunState::Running
                && step.status == StreamStepStatus::Running
                && step.automatic
        }) else {
            return Ok(None);
        };
        if !self
            .active_node()?
            .is_some_and(|node| matches!(node.body, NodeBody::AgentTask { .. }))
        {
            return Ok(None);
        }
        let minutes = self
            .active_state_rule()
            .and_then(|rule| rule.time_limit_minutes)
            .or_else(|| {
                self.cursor
                    .as_deref()
                    .and_then(|cursor| place(&self.definition, cursor))
                    .and_then(|place| place.time_limit_minutes)
            })
            .unwrap_or(DEFAULT_TIME_LIMIT_MINUTES);
        let deadline = step.started_at.plus_millis(i64::from(minutes) * 60_000);
        Ok((now >= deadline).then_some(minutes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Core;
    use crate::tools::env::ToolPaths;
    use crate::workflows::attached::approved;

    /// Saved runs, SQL that reads `run_json`, and the interface all rely on
    /// this shape, including what older versions left behind.
    #[test]
    fn a_saved_run_keeps_its_shape() {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let next = approved(
            &core.lock().unwrap(),
            WorkflowId::parse("00000000-0000-7002-8000-000000000001").unwrap(),
        )
        .unwrap()
        .unwrap();
        let run = StreamRun::new(
            StreamId::generate(),
            next.clone(),
            Some("build"),
            Timestamp::from_millis(900),
        );
        let base = serde_json::to_value(run).unwrap();
        let step = |status: &str| {
            serde_json::json!([{
                "nodeId": "build", "visit": 1, "status": status, "automatic": false,
                "sessionId": SessionId::generate(), "port": null, "findings": [],
                "detail": null, "startedAt": 900, "finishedAt": null,
            }])
        };
        let agent = serde_json::json!({ "provider": "codex", "model": null, "effort": null });
        for changes in [
            serde_json::json!({}),
            serde_json::json!({ "state": "ready", "personStarted": true, "agent": agent }),
            serde_json::json!({ "state": "ready", "detail": "Waiting for the agent." }),
            serde_json::json!({
                "state": "running", "steps": step("running"),
                "activeStateAction": "checks", "commentIds": [ReviewCommentId::generate()],
                "personStarted": true, "switchTo": next, "switchToNode": "review",
                "switchToLaunchAccess": "forbid_full_access",
            }),
            // Waiting: a manual build, then after a failure, a stop, and a close.
            serde_json::json!({ "steps": step("succeeded") }),
            serde_json::json!({
                "steps": step("failed"), "detail": "It failed.",
                "personStarted": true, "agent": agent,
            }),
            serde_json::json!({ "detail": "Stopped.", "held": true }),
            serde_json::json!({ "held": true }),
            serde_json::json!({ "detail": "It was closed.", "askedAboutClose": true }),
            // An upgrade that removed a step cleared the reason and kept the rest.
            serde_json::json!({ "askedAboutClose": true, "switchTo": next }),
            serde_json::json!({ "state": "finished", "finishedAt": 950 }),
            serde_json::json!({
                "state": "finished", "finishedAt": 950, "detail": CLOSED, "held": true,
            }),
            serde_json::json!({
                "state": "replaced", "finishedAt": 950, "detail": "Switched to “Manual”.",
            }),
        ] {
            let mut saved = base.clone();
            for (key, value) in changes.as_object().unwrap() {
                saved[key] = value.clone();
            }
            let run: StreamRun = serde_json::from_value(saved.clone()).unwrap();
            assert_eq!(serde_json::to_value(run).unwrap(), saved, "{changes}");
        }
    }

    fn semi_automatic_approved() -> ApprovedWorkflow {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        approved(
            &core.lock().unwrap(),
            WorkflowId::parse("00000000-0000-7002-8000-000000000002").unwrap(),
        )
        .unwrap()
        .unwrap()
    }

    #[test]
    fn review_check_for_rework_identifies_post_review_steps() {
        let semi = semi_automatic_approved();
        let now = Timestamp::from_millis(1_000);
        let at = |cursor: &str| {
            let mut run = StreamRun::new(StreamId::generate(), semi.clone(), Some(cursor), now);
            run.rest(false);
            run
        };

        assert_eq!(
            at("open-pr").review_check_for_rework().as_deref(),
            Some("check")
        );
        assert_eq!(
            at("prepare-pr").review_check_for_rework().as_deref(),
            Some("check")
        );
        assert_eq!(
            at("update-pr").review_check_for_rework().as_deref(),
            Some("pr-check")
        );
        for cursor in [
            "planning",
            "build",
            "review",
            "check",
            "fix",
            "respond",
            "pr-review",
            "pr-check",
            "pr-fix",
            "merged",
        ] {
            assert_eq!(at(cursor).review_check_for_rework(), None, "{cursor}");
        }

        let mut held = at("open-pr");
        held.hold(STOPPED);
        assert_eq!(held.review_check_for_rework(), None);

        let mut stopped = at("open-pr");
        stopped.needs_you("Something failed.");
        assert_eq!(stopped.review_check_for_rework(), None);

        let mut ready = at("prepare-pr");
        ready.enter("prepare-pr");
        assert_eq!(ready.state(), StreamRunState::Ready);
        assert_eq!(ready.review_check_for_rework(), None);

        let mut bad = semi;
        for edge in &mut bad.definition.edges {
            if edge.from == "check" && edge.port == "otherwise" {
                edge.to = "open-pr".to_owned();
            }
        }
        let mut run = StreamRun::new(StreamId::generate(), bad, Some("open-pr"), now);
        run.rest(false);
        assert_eq!(run.review_check_for_rework(), None);
    }

    #[test]
    fn return_to_review_destination_respects_merge_and_pull_request_priority() {
        let semi = semi_automatic_approved();
        let now = Timestamp::from_millis(1_000);
        let at = |cursor: &str| {
            let mut run = StreamRun::new(StreamId::generate(), semi.clone(), Some(cursor), now);
            run.rest(false);
            run
        };
        let reworked = Tracking {
            stage: None,
            detailed: None,
            decision: None,
            pull: None,
            merged_locally: false,
            reworked: true,
        };
        let open_pr = |detailed| Tracking {
            stage: Some(WorkflowStage::PullRequest),
            detailed: Some(detailed),
            pull: Some(PullRequestState::Open),
            ..reworked
        };

        assert_eq!(
            at("open-pr").destination(reworked, now).unwrap(),
            Destination::ReturnToReview("check".to_owned())
        );
        assert_eq!(
            at("open-pr")
                .destination(
                    Tracking {
                        merged_locally: true,
                        ..reworked
                    },
                    now
                )
                .unwrap(),
            Destination::Finish
        );
        assert_eq!(
            at("open-pr")
                .destination(open_pr(StreamWorkflowStage::PullRequest), now)
                .unwrap(),
            Destination::Move("respond".to_owned())
        );
        assert_eq!(
            at("update-pr")
                .destination(open_pr(StreamWorkflowStage::Revise), now)
                .unwrap(),
            Destination::ReturnToReview("pr-check".to_owned())
        );
        assert_eq!(
            at("update-pr")
                .destination(open_pr(StreamWorkflowStage::PullRequest), now)
                .unwrap(),
            Destination::Move("respond".to_owned())
        );
    }
}
