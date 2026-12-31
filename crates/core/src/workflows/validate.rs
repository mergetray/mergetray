//! What stops a definition from being a runnable workflow, as pure functions
//! of the definition.

use std::collections::{HashMap, HashSet, VecDeque};

use super::{
    NodeBody, WaitUntil, WorkflowDefinition, WorkflowProblem, WorkflowTarget, WorkflowTriggerSource,
};
use crate::readiness::PR_CONDITIONS;
use crate::stream_workflow::WorkflowStage;
use crate::time::Timestamp;
use crate::workflows::schedule::Calculator;

/// A way out of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Port {
    pub id: String,
    pub label: String,
    /// A port a run must be able to follow. When an optional port is
    /// unconnected, Failed fails the run and Closed asks the person.
    pub required: bool,
}

fn port(id: &str, label: &str, required: bool) -> Port {
    Port {
        id: id.to_owned(),
        label: label.to_owned(),
        required,
    }
}

/// The way out of a pull request step when its pull request is closed
/// without merging. It leads to an end: a closed pull request has nothing
/// left to work on.
pub(crate) const CLOSED_PORT: &str = "closed";

/// The ports a step can leave through, in display order.
pub(crate) fn output_ports(body: &NodeBody) -> Vec<Port> {
    match body {
        NodeBody::Trigger { .. } => vec![port("next", "Fired", true)],
        NodeBody::AgentTask { .. } => vec![
            port("next", "Finished", true),
            port("failed", "Failed", false),
        ],
        NodeBody::DirectAction { .. } => {
            vec![port("next", "Done", true), port("failed", "Failed", false)]
        }
        NodeBody::Wait { .. } => vec![port("next", "Then", true)],
        NodeBody::Branch { conditions } => conditions
            .iter()
            .map(|condition| port(&condition.id, &condition.label, true))
            .chain([port("otherwise", "Otherwise", true)])
            .collect(),
        NodeBody::HumanReview { choices, .. } => choices
            .iter()
            .map(|choice| port(&choice.id, &choice.label, true))
            .collect(),
        NodeBody::Planning => vec![port("build", "Build", true)],
        NodeBody::Check { checks } => checks
            .iter()
            .map(|check| port(&check.id, &check.label, true))
            .chain([port("otherwise", "Otherwise", true)])
            .collect(),
        NodeBody::YourTurn {
            task: super::PersonTask::RespondToPullRequest,
        } => vec![
            port("merged", "Merged", true),
            port(CLOSED_PORT, "Closed", false),
        ],
        NodeBody::YourTurn {
            task: super::PersonTask::UpdatePullRequest,
        } => vec![
            port("next", "Done", true),
            port(CLOSED_PORT, "Closed", false),
        ],
        NodeBody::YourTurn { .. } => vec![port("next", "Done", true)],
        NodeBody::End { .. } => Vec::new(),
    }
}

/// Variables a step adds for the steps after it.
fn provided_variables(body: &NodeBody) -> &[String] {
    match body {
        NodeBody::Trigger { bindings, .. } => bindings,
        NodeBody::AgentTask { outputs, .. } => outputs,
        NodeBody::HumanReview {
            answer_variable, ..
        } => answer_variable.as_slice(),
        NodeBody::DirectAction { .. }
        | NodeBody::Wait { .. }
        | NodeBody::Branch { .. }
        | NodeBody::Planning
        | NodeBody::Check { .. }
        | NodeBody::YourTurn { .. }
        | NodeBody::End { .. } => &[],
    }
}

/// Every variable available to a step: what each step before it provides, in graph order.
pub(crate) fn variables_before<'a>(
    definition: &'a WorkflowDefinition,
    node_id: &str,
) -> Vec<&'a str> {
    let Some(trigger) = definition
        .nodes
        .iter()
        .find(|node| matches!(node.body, NodeBody::Trigger { .. }))
    else {
        return Vec::new();
    };
    let reachable = reachable_from(definition, &trigger.id);
    let all: HashSet<&str> = definition
        .nodes
        .iter()
        .flat_map(|node| provided_variables(&node.body).iter().map(String::as_str))
        .collect();
    let mut before: HashMap<&str, HashSet<&str>> =
        reachable.iter().map(|id| (*id, all.clone())).collect();
    let _previous = before.insert(&trigger.id, HashSet::new());
    loop {
        let mut changed = false;
        for node in definition
            .nodes
            .iter()
            .filter(|node| node.id != trigger.id && reachable.contains(node.id.as_str()))
        {
            let mut available = all.clone();
            for edge in definition
                .edges
                .iter()
                .filter(|edge| edge.to == node.id && reachable.contains(edge.from.as_str()))
            {
                let mut incoming = before.get(edge.from.as_str()).cloned().unwrap_or_default();
                if edge.port != "failed"
                    && let Some(parent) = definition
                        .nodes
                        .iter()
                        .find(|parent| parent.id == edge.from)
                {
                    incoming.extend(provided_variables(&parent.body).iter().map(String::as_str));
                }
                available.retain(|name| incoming.contains(name));
            }
            if before.get(node.id.as_str()) != Some(&available) {
                let _previous = before.insert(&node.id, available);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let available = before.get(node_id);
    let mut variables = Vec::new();
    for node in &definition.nodes {
        for variable in provided_variables(&node.body) {
            if available.is_some_and(|names| names.contains(variable.as_str()))
                && !variables.contains(&variable.as_str())
            {
                variables.push(variable);
            }
        }
    }
    variables
}

/// Unique placeholder names, using the renderer's grammar.
pub(crate) fn placeholders(text: &str) -> Vec<&str> {
    let mut names = Vec::new();
    for (_, name) in super::template::placeholders(text) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn reachable_from<'a>(definition: &'a WorkflowDefinition, start: &'a str) -> HashSet<&'a str> {
    let mut seen = HashSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some(current) = queue.pop_front() {
        for (_, to) in definition.next_steps(current) {
            if seen.insert(to) {
                queue.push_back(to);
            }
        }
    }
    seen
}

/// Whether a cycle exists that passes through no pacing step. Peels off steps
/// nothing unpaced leads to; whatever can't be peeled sits on such a cycle.
fn has_hot_loop(definition: &WorkflowDefinition) -> bool {
    let mut waiting_on: HashMap<&str, usize> = definition
        .nodes
        .iter()
        .filter(|node| {
            !matches!(
                node.body,
                NodeBody::AgentTask { .. }
                    | NodeBody::Wait { .. }
                    | NodeBody::HumanReview { .. }
                    | NodeBody::Planning
                    | NodeBody::YourTurn { .. }
            )
        })
        .map(|node| (node.id.as_str(), 0))
        .collect();
    let unpaced: Vec<_> = definition
        .edges
        .iter()
        .filter(|edge| {
            waiting_on.contains_key(edge.from.as_str()) && waiting_on.contains_key(edge.to.as_str())
        })
        .collect();
    for edge in &unpaced {
        if let Some(count) = waiting_on.get_mut(edge.to.as_str()) {
            *count = count.saturating_add(1);
        }
    }
    let mut free: Vec<&str> = waiting_on
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut peeled = 0_usize;
    while let Some(id) = free.pop() {
        peeled = peeled.saturating_add(1);
        for edge in unpaced.iter().filter(|edge| edge.from == id) {
            if let Some(count) = waiting_on.get_mut(edge.to.as_str()) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    free.push(&edge.to);
                }
            }
        }
    }
    peeled < waiting_on.len()
}

fn workflow_problem(message: &str) -> WorkflowProblem {
    WorkflowProblem {
        node_id: None,
        message: message.to_owned(),
    }
}

fn node_problem(node_id: &str, message: String) -> WorkflowProblem {
    WorkflowProblem {
        node_id: Some(node_id.to_owned()),
        message,
    }
}

fn check_trigger_and_edges(definition: &WorkflowDefinition, problems: &mut Vec<WorkflowProblem>) {
    let triggers: Vec<_> = definition
        .nodes
        .iter()
        .filter(|node| matches!(node.body, NodeBody::Trigger { .. }))
        .collect();
    if triggers.is_empty() {
        problems.push(workflow_problem("Add a trigger to start the workflow."));
    }
    for extra in triggers.iter().skip(1) {
        problems.push(node_problem(
            &extra.id,
            "A workflow has one trigger. Remove this one.".to_owned(),
        ));
    }
    let by_id: HashMap<_, _> = definition
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    for edge in &definition.edges {
        if by_id
            .get(edge.to.as_str())
            .is_some_and(|target| matches!(target.body, NodeBody::Trigger { .. }))
        {
            problems.push(node_problem(
                &edge.from,
                "Nothing can lead back into the trigger.".to_owned(),
            ));
        }
        if let Some(source) = by_id.get(edge.from.as_str())
            && !output_ports(&source.body)
                .iter()
                .any(|port| port.id == edge.port)
        {
            problems.push(node_problem(
                &source.id,
                format!("“{}” is not a port of this step.", edge.port),
            ));
        }
    }
    if let Some(trigger) = triggers.first() {
        let reachable = reachable_from(definition, &trigger.id);
        for node in &definition.nodes {
            if !reachable.contains(node.id.as_str()) {
                problems.push(node_problem(
                    &node.id,
                    "Not connected to the trigger.".to_owned(),
                ));
            }
        }
    }
}

fn check_ports(definition: &WorkflowDefinition, problems: &mut Vec<WorkflowProblem>) {
    for node in &definition.nodes {
        for port in output_ports(&node.body) {
            if port.required
                && !definition
                    .edges
                    .iter()
                    .any(|edge| edge.from == node.id && edge.port == port.id)
            {
                problems.push(node_problem(
                    &node.id,
                    format!("Connect “{}” to the next step.", port.label),
                ));
            }
        }
    }
}

fn check_closed_exits(definition: &WorkflowDefinition, problems: &mut Vec<WorkflowProblem>) {
    for edge in definition
        .edges
        .iter()
        .filter(|edge| edge.port == CLOSED_PORT)
    {
        let leads_to_end = definition
            .nodes
            .iter()
            .any(|node| node.id == edge.to && matches!(node.body, NodeBody::End { .. }));
        let from_pull_request_step = definition.nodes.iter().any(|node| {
            node.id == edge.from
                && output_ports(&node.body)
                    .iter()
                    .any(|port| port.id == CLOSED_PORT)
        });
        if from_pull_request_step && !leads_to_end {
            problems.push(node_problem(
                &edge.from,
                "Connect “Closed” to an end step.".to_owned(),
            ));
        }
    }
}

fn check_facts(checks: &[super::FactCheck], node_id: &str, problems: &mut Vec<WorkflowProblem>) {
    let mut ids = HashSet::new();
    if checks.is_empty()
        || !checks
            .iter()
            .all(|check| check.id != "otherwise" && ids.insert(check.id.as_str()))
    {
        problems.push(node_problem(
            node_id,
            "Add at least one fact, each with its own id.".to_owned(),
        ));
    }
}

fn check_session_from(
    definition: &WorkflowDefinition,
    node_id: &str,
    continue_session: Option<bool>,
    session_from: Option<&str>,
    problems: &mut Vec<WorkflowProblem>,
) {
    let Some(source_id) = session_from else {
        return;
    };
    if continue_session == Some(true) {
        problems.push(node_problem(
            node_id,
            "Choose either a step's session or the latest session.".to_owned(),
        ));
    }
    match definition.nodes.iter().find(|other| other.id == source_id) {
        None => problems.push(node_problem(
            node_id,
            "The step whose session this uses no longer exists.".to_owned(),
        )),
        Some(other) if !matches!(other.body, NodeBody::AgentTask { .. } | NodeBody::Planning) => {
            problems.push(node_problem(
                node_id,
                "Only Planning or an agent task has a session to reuse.".to_owned(),
            ));
        }
        Some(_) => {}
    }
}

fn check_step(
    definition: &WorkflowDefinition,
    node: &super::WorkflowNode,
    problems: &mut Vec<WorkflowProblem>,
) {
    match &node.body {
        NodeBody::AgentTask {
            task_definition_id,
            instructions,
            prompt,
            continue_session,
            session_from,
            ..
        } => {
            if task_definition_id.is_none() && instructions.trim().is_empty() {
                problems.push(node_problem(
                    &node.id,
                    "Choose a task or write instructions.".to_owned(),
                ));
            }
            check_session_from(
                definition,
                &node.id,
                *continue_session,
                session_from.as_deref(),
                problems,
            );
            let available = variables_before(definition, &node.id);
            for name in placeholders(instructions) {
                if prompt.as_ref().is_some_and(|p| p.plain_text)
                    && !definition.binds_trigger_variables()
                {
                    continue;
                }
                if prompt.as_ref().is_some_and(|p| {
                    p.parameters
                        .iter()
                        .any(|parameter| parameter.as_str() == name)
                }) {
                    continue;
                }
                if !available.contains(&name) {
                    problems.push(node_problem(
                        &node.id,
                        format!("“{{{{{name}}}}}” is not provided by any earlier step."),
                    ));
                }
            }
        }
        NodeBody::Branch { conditions } => {
            if conditions.is_empty() {
                problems.push(node_problem(
                    &node.id,
                    "Add at least one condition.".to_owned(),
                ));
            }
            let mut ids = HashSet::new();
            if !conditions.iter().all(|condition| {
                !condition.id.is_empty()
                    && condition.id != "otherwise"
                    && ids.insert(condition.id.as_str())
            }) {
                problems.push(node_problem(
                    &node.id,
                    "Each condition needs its own id.".to_owned(),
                ));
            }
            let available = variables_before(definition, &node.id);
            for condition in conditions {
                if condition.variable.trim().is_empty() {
                    problems.push(node_problem(
                        &node.id,
                        format!("“{}” needs a variable to look at.", condition.label),
                    ));
                } else if !available.contains(&condition.variable.as_str()) {
                    problems.push(node_problem(
                        &node.id,
                        format!(
                            "“{}” is not provided by any earlier step.",
                            condition.variable
                        ),
                    ));
                }
            }
        }
        NodeBody::HumanReview { choices, .. } => check_choices(choices, &node.id, problems),
        NodeBody::Wait { until } => check_wait(*until, &node.id, problems),
        NodeBody::Trigger { source, .. } => check_source(source, &node.id, problems),
        NodeBody::Check { checks } => check_facts(checks, &node.id, problems),
        NodeBody::End {
            resolve_stream: true,
            handoff: Some(_),
            ..
        } => {
            problems.push(node_problem(
                &node.id,
                "An end step can't mark the stream done and hand off to a workflow.".to_owned(),
            ));
        }
        NodeBody::DirectAction { .. }
        | NodeBody::Planning
        | NodeBody::YourTurn { .. }
        | NodeBody::End { .. } => {}
    }
}

fn check_choices(choices: &[super::ReviewChoice], node: &str, problems: &mut Vec<WorkflowProblem>) {
    if choices.is_empty() {
        problems.push(node_problem(
            node,
            "Give the reviewer at least one choice.".to_owned(),
        ));
    }
    let mut ids = HashSet::new();
    if !choices
        .iter()
        .all(|choice| !choice.id.is_empty() && ids.insert(choice.id.as_str()))
    {
        problems.push(node_problem(
            node,
            "Each choice needs its own id.".to_owned(),
        ));
    }
    if choices.iter().any(|choice| choice.label.trim().is_empty()) {
        problems.push(node_problem(node, "Give every choice a label.".to_owned()));
    }
}

fn check_wait(until: WaitUntil, node_id: &str, problems: &mut Vec<WorkflowProblem>) {
    let message = match until {
        WaitUntil::Duration { minutes: 0 } => "Wait at least one minute.",
        WaitUntil::Webhook { trigger_id: None } => "Choose a webhook trigger.",
        WaitUntil::PrCondition { rule } if !PR_CONDITIONS.contains(&rule) => {
            "Choose a supported PR condition."
        }
        WaitUntil::Duration { .. } | WaitUntil::Webhook { .. } | WaitUntil::PrCondition { .. } => {
            return;
        }
    };
    problems.push(node_problem(node_id, message.to_owned()));
}

fn check_source(
    source: &WorkflowTriggerSource,
    node_id: &str,
    problems: &mut Vec<WorkflowProblem>,
) {
    let message = match source {
        WorkflowTriggerSource::Webhook { trigger_id: None } => {
            "Choose a webhook trigger.".to_owned()
        }
        WorkflowTriggerSource::PrCondition { rule } if !PR_CONDITIONS.contains(rule) => {
            "Choose a supported PR condition.".to_owned()
        }
        WorkflowTriggerSource::Schedule {
            schedule,
            time_zone,
        } => {
            // Only the schedule itself is in question, so any anchor will do.
            match Calculator::new(schedule, time_zone, Timestamp::from_millis(0)) {
                Ok(_calculator) => return,
                Err(error) => error.to_string(),
            }
        }
        WorkflowTriggerSource::Webhook { .. }
        | WorkflowTriggerSource::PrCondition { .. }
        | WorkflowTriggerSource::PullRequestMerged
        | WorkflowTriggerSource::MergeQueueRejected
        | WorkflowTriggerSource::Manual
        | WorkflowTriggerSource::PersonStarted { .. } => return,
    };
    problems.push(node_problem(node_id, message));
}

/// Steps with no way on to an end, such as a wait that only leads to itself.
fn check_can_finish(definition: &WorkflowDefinition, problems: &mut Vec<WorkflowProblem>) {
    let mut finishes: HashSet<&str> = definition
        .nodes
        .iter()
        .filter(|node| matches!(node.body, NodeBody::End { .. }))
        .map(|node| node.id.as_str())
        .collect();
    let mut queue: VecDeque<&str> = finishes.iter().copied().collect();
    while let Some(current) = queue.pop_front() {
        for edge in definition.edges.iter().filter(|edge| edge.to == current) {
            if finishes.insert(edge.from.as_str()) {
                queue.push_back(&edge.from);
            }
        }
    }
    for node in &definition.nodes {
        if !finishes.contains(node.id.as_str()) {
            problems.push(node_problem(
                &node.id,
                "Runs that reach this step can't finish.".to_owned(),
            ));
        }
    }
}

fn place_problem(
    attached: &super::AttachedWorkflow,
    node: &super::WorkflowNode,
    place: &super::AttachedNode,
) -> Option<&'static str> {
    match &node.body {
        NodeBody::Planning if place.automatic => Some("Planning always waits for you."),
        NodeBody::Planning if place.stage != WorkflowStage::Planning => {
            Some("Planning belongs in the Planning stage.")
        }
        NodeBody::Planning if attached.start.as_deref() != Some(node.id.as_str()) => {
            Some("Planning is the first step. Remove this one.")
        }
        NodeBody::End { .. } if place.stage != WorkflowStage::Done => {
            Some("An end belongs in the Done stage.")
        }
        NodeBody::End {
            handoff: Some(_), ..
        } => Some("Only routines can hand off to a stream workflow."),
        NodeBody::YourTurn { .. } if place.automatic => Some("This is always your turn."),
        NodeBody::YourTurn {
            task: super::PersonTask::OpenPullRequest,
        } if place.stage == WorkflowStage::PullRequest => {
            Some("Opening the pull request belongs before the Pull request stage.")
        }
        NodeBody::YourTurn {
            task: super::PersonTask::RespondToPullRequest | super::PersonTask::UpdatePullRequest,
        } if place.stage != WorkflowStage::PullRequest => {
            Some("This step belongs in the Pull request stage.")
        }
        NodeBody::Check { .. } if !place.automatic => Some("Checks always run on their own."),
        NodeBody::AgentTask { .. }
        | NodeBody::DirectAction { .. }
        | NodeBody::Check { .. }
        | NodeBody::YourTurn { .. }
            if matches!(place.stage, WorkflowStage::Planning | WorkflowStage::Done) =>
        {
            Some("Put this step between Planning and Done.")
        }
        NodeBody::AgentTask {
            prompt:
                None
                | Some(crate::prompts::PromptSettings {
                    result_schema: None,
                    ..
                }),
            task_definition_id: None,
            result_schema: None,
            continue_session: None | Some(false),
            ..
        }
        | NodeBody::AgentTask {
            prompt:
                None
                | Some(crate::prompts::PromptSettings {
                    result_schema: None,
                    ..
                }),
            task_definition_id: None,
            purpose: Some(crate::prompts::AgentTaskKind::PreparePullRequest),
            continue_session: None | Some(false),
            ..
        }
        | NodeBody::DirectAction {
            action:
                super::DirectActionKind::MarkStreamDone | super::DirectActionKind::RetireWorktree,
        }
        | NodeBody::Planning
        | NodeBody::Check { .. }
        | NodeBody::YourTurn { .. }
        | NodeBody::End { .. } => None,
        NodeBody::Trigger { .. } => {
            Some("This workflow starts when it's attached. Remove the trigger.")
        }
        NodeBody::AgentTask { .. }
        | NodeBody::DirectAction { .. }
        | NodeBody::Wait { .. }
        | NodeBody::Branch { .. }
        | NodeBody::HumanReview { .. } => {
            Some("Workflows attached to a stream can't use this step yet.")
        }
    }
}

/// Each step's place in an attached workflow, and whether it can be there.
fn check_places(
    definition: &WorkflowDefinition,
    attached: &super::AttachedWorkflow,
    problems: &mut Vec<WorkflowProblem>,
) {
    let mut starts: std::collections::BTreeMap<WorkflowStage, usize> =
        std::collections::BTreeMap::new();
    for node in &definition.nodes {
        let Some(place) = attached.nodes.get(&node.id) else {
            problems.push(node_problem(&node.id, "Choose a stage.".to_owned()));
            continue;
        };
        let count = starts.entry(place.stage).or_default();
        *count = count.saturating_add(usize::from(place.starts_stage));
        if let Some(problem) = place_problem(attached, node, place) {
            problems.push(node_problem(&node.id, problem.to_owned()));
        }
        if place.time_limit_minutes == Some(0) {
            problems.push(node_problem(
                &node.id,
                "The time limit must be at least one minute.".to_owned(),
            ));
        }
    }
    for (stage, count) in &starts {
        if *count != 1 {
            problems.push(workflow_problem(&format!(
                "{} needs one starting step.",
                stage.name()
            )));
        }
    }
    if !starts.contains_key(&WorkflowStage::PullRequest) {
        for node in &definition.nodes {
            if matches!(
                node.body,
                NodeBody::YourTurn {
                    task: super::PersonTask::OpenPullRequest,
                }
            ) {
                problems.push(node_problem(
                    &node.id,
                    "Add a Pull request stage so the workflow can continue after the pull request opens."
                        .to_owned(),
                ));
            }
        }
    }
    if attached.start.as_deref().is_none_or(|start| {
        !definition
            .nodes
            .iter()
            .any(|node| node.id == start && matches!(node.body, NodeBody::Planning))
    }) {
        problems.push(workflow_problem("Start the workflow with Planning."));
    }
}

fn check_state_actions(
    definition: &WorkflowDefinition,
    attached: &super::AttachedWorkflow,
    problems: &mut Vec<WorkflowProblem>,
) {
    let flow_ids: HashSet<&str> = definition
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    let mut rule_ids = HashSet::new();
    for rule in &attached.state_actions {
        if rule.id.trim().is_empty() {
            problems.push(workflow_problem("A state action needs an id."));
        } else if !rule_ids.insert(rule.id.as_str()) {
            problems.push(node_problem(
                &rule.id,
                "Two state actions share an id.".to_owned(),
            ));
        } else if flow_ids.contains(rule.id.as_str()) {
            problems.push(node_problem(
                &rule.id,
                "A state action can't share an id with a flow step.".to_owned(),
            ));
        }
        if !super::STATE_ACTION_RULES.contains(&rule.state) {
            problems.push(node_problem(
                &rule.id,
                "Choose a supported stream or pull request state.".to_owned(),
            ));
        }
        if rule.time_limit_minutes == Some(0) {
            problems.push(node_problem(
                &rule.id,
                "The time limit must be at least one minute.".to_owned(),
            ));
        }
        if let Some(target) = &rule.then_node {
            if attached.start.as_deref() == Some(target.as_str()) {
                problems.push(node_problem(
                    &rule.id,
                    "A state action can't continue back into Planning.".to_owned(),
                ));
            } else if !flow_ids.contains(target.as_str()) {
                problems.push(node_problem(
                    &rule.id,
                    "Choose a flow step that exists in this workflow.".to_owned(),
                ));
            }
        }
        if rule.node.id != rule.id {
            problems.push(node_problem(
                &rule.id,
                "A state action's step id must match its rule id.".to_owned(),
            ));
        }
        if rule.node.label.trim().is_empty() {
            problems.push(node_problem(&rule.id, "Name this state action.".to_owned()));
        }
        if matches!(
            &rule.node.body,
            NodeBody::AgentTask {
                prompt: None
                    | Some(crate::prompts::PromptSettings {
                        result_schema: None,
                        ..
                    }),
                task_definition_id: None,
                result_schema: None,
                continue_session: None | Some(false),
                ..
            }
        ) {
            check_step(definition, &rule.node, problems);
        } else {
            problems.push(node_problem(
                &rule.id,
                "State actions must be agent steps without a structured result or latest-session continuation.".to_owned(),
            ));
        }
    }
}

/// Whether steps that run on their own could loop without reaching a person
/// or a limit. Peels off steps no remaining connection leads to; whatever
/// can't be peeled is on such a loop.
fn has_unlimited_loop(definition: &WorkflowDefinition, attached: &super::AttachedWorkflow) -> bool {
    let mut remaining: HashSet<&str> = attached
        .nodes
        .iter()
        .filter(|(_, place)| place.automatic)
        .map(|(id, _)| id.as_str())
        .collect();
    // A limit covers its own connection, not where it goes when it stops.
    let unlimited: Vec<_> = definition
        .nodes
        .iter()
        .flat_map(|node| definition.next_steps(&node.id))
        .filter(|(edge, to)| *to != edge.to || !attached.loops.contains_key(&edge.id))
        .map(|(edge, to)| (edge.from.as_str(), to))
        .collect();
    loop {
        let led_to: HashSet<&str> = unlimited
            .iter()
            .filter(|(from, _)| remaining.contains(from))
            .map(|(_, to)| *to)
            .collect();
        let before = remaining.len();
        remaining.retain(|id| led_to.contains(id));
        if remaining.len() == before {
            return !remaining.is_empty();
        }
    }
}

fn check_loops(
    definition: &WorkflowDefinition,
    attached: &super::AttachedWorkflow,
    problems: &mut Vec<WorkflowProblem>,
) {
    if has_unlimited_loop(definition, attached) {
        problems.push(workflow_problem(
            "Set a round limit on each loop that runs on its own.",
        ));
    }
    for (id, limit) in &attached.loops {
        // Only checks count rounds.
        let from_check = definition.edges.iter().any(|edge| {
            edge.id == *id
                && definition
                    .nodes
                    .iter()
                    .any(|node| node.id == edge.from && matches!(node.body, NodeBody::Check { .. }))
        });
        if !from_check {
            problems.push(workflow_problem(
                "A round limit belongs on a connection out of a check.",
            ));
        }
        if limit.max_rounds == 0 {
            problems.push(workflow_problem("A round limit must be at least one."));
        }
        // Going back to where it was going anyway would ignore the limit.
        let goes_nowhere = limit.on_stop.as_ref().is_some_and(|step| {
            attached.start.as_deref() == Some(step.as_str())
                || !definition.nodes.iter().any(|node| node.id == *step)
                || definition
                    .edges
                    .iter()
                    .any(|edge| edge.id == *id && (edge.to == *step || edge.from == *step))
        });
        if goes_nowhere {
            problems.push(workflow_problem(
                "Choose another step for a loop to go to when it stops.",
            ));
        }
    }
}

/// What's particular to a workflow attached to streams: it may have a Flow
/// canvas (starting in Planning, with one starting step per stage), State →
/// Action rules, or both.
fn validate_attached(
    definition: &WorkflowDefinition,
    attached: &super::AttachedWorkflow,
) -> Vec<WorkflowProblem> {
    let mut problems = Vec::new();
    let has_flow = attached.start.is_some() || !definition.nodes.is_empty();
    if !has_flow && attached.state_actions.is_empty() {
        problems.push(workflow_problem("Add flow steps or state actions."));
        return problems;
    }
    check_state_actions(definition, attached, &mut problems);
    if !has_flow {
        if !definition.edges.is_empty() {
            problems.push(workflow_problem(
                "Remove edges when there are no flow steps.",
            ));
        }
        return problems;
    }
    check_places(definition, attached, &mut problems);
    check_loops(definition, attached, &mut problems);
    for edge in &definition.edges {
        let source = definition.nodes.iter().find(|node| node.id == edge.from);
        if source.is_some_and(|node| {
            !output_ports(&node.body)
                .iter()
                .any(|port| port.id == edge.port)
        }) {
            problems.push(node_problem(
                &edge.from,
                format!("“{}” is not a port of this step.", edge.port),
            ));
        }
        if attached.start.as_deref() == Some(edge.to.as_str()) {
            problems.push(node_problem(
                &edge.from,
                "Nothing can lead back into Planning.".to_owned(),
            ));
        }
    }
    let mut reachable: HashSet<&str> = attached
        .start
        .as_deref()
        .map_or_else(HashSet::new, |start| reachable_from(definition, start));
    for rule in &attached.state_actions {
        if let Some(target) = rule.then_node.as_deref()
            && definition.nodes.iter().any(|node| node.id == target)
        {
            reachable.extend(reachable_from(definition, target));
        }
    }
    for node in &definition.nodes {
        // A run can also begin at a stage's starting step or from a state action handoff.
        if !reachable.contains(node.id.as_str())
            && !attached
                .nodes
                .get(&node.id)
                .is_some_and(|place| place.starts_stage)
        {
            problems.push(node_problem(
                &node.id,
                "Not connected to the workflow.".to_owned(),
            ));
        }
    }
    check_ports(definition, &mut problems);
    check_closed_exits(definition, &mut problems);
    if has_hot_loop(definition) {
        problems.push(workflow_problem(
            "A loop needs an agent task so it can't spin.",
        ));
    }
    for node in &definition.nodes {
        check_step(definition, node, &mut problems);
    }
    if problems.is_empty() {
        check_can_finish(definition, &mut problems);
    }
    problems
}

/// Steps that need a stream's Workflow (its stages, or its worktree).
fn attached_only(body: &NodeBody) -> bool {
    matches!(
        body,
        NodeBody::Planning | NodeBody::Check { .. } | NodeBody::YourTurn { .. }
    )
}

/// Everything that stops this definition from being a runnable workflow.
pub fn validate(definition: &WorkflowDefinition) -> Vec<WorkflowProblem> {
    if let Some(attached) = &definition.attached {
        return validate_attached(definition, attached);
    }
    let mut problems: Vec<WorkflowProblem> = definition
        .nodes
        .iter()
        .filter(|node| attached_only(&node.body))
        .map(|node| {
            node_problem(
                &node.id,
                "Only workflows attached to a stream have this step.".to_owned(),
            )
        })
        .collect();
    if definition.overall_duration_minutes == Some(0) {
        problems.push(workflow_problem(
            "Overall duration must be at least one minute.",
        ));
    }
    if definition.failure_policy == super::WorkflowFailurePolicy::RetryUntilDeadline
        && definition.overall_duration_minutes.is_none()
    {
        problems.push(workflow_problem(
            "Retry until deadline needs an overall duration.",
        ));
    }
    let person_started = definition.nodes.iter().any(|node| {
        matches!(
            node.body,
            NodeBody::Trigger {
                source: WorkflowTriggerSource::PersonStarted { .. },
                ..
            }
        )
    });
    if definition.repository_ids.is_empty() && !person_started {
        problems.push(workflow_problem("Choose a repository."));
    }
    if matches!(definition.target, WorkflowTarget::Stream { .. })
        && definition.repository_ids.len() > 1
    {
        problems.push(workflow_problem(
            "A fixed stream needs a single repository.",
        ));
    }
    if definition.target == WorkflowTarget::TriggerStream
        && !definition.nodes.iter().any(|node| {
            matches!(
                node.body,
                NodeBody::Trigger {
                    source: WorkflowTriggerSource::PullRequestMerged
                        | WorkflowTriggerSource::MergeQueueRejected
                        | WorkflowTriggerSource::PrCondition { .. }
                        | WorkflowTriggerSource::PersonStarted { .. }
                        | WorkflowTriggerSource::Manual,
                    ..
                }
            )
        })
    {
        problems.push(workflow_problem(
            "The selected stream needs a person, PR event, or PR condition trigger.",
        ));
    }
    if person_started && definition.target != WorkflowTarget::TriggerStream {
        problems.push(workflow_problem(
            "A person-started rule workflow must run in the selected stream.",
        ));
    }
    check_trigger_and_edges(definition, &mut problems);
    check_ports(definition, &mut problems);
    if !definition
        .nodes
        .iter()
        .any(|node| matches!(node.body, NodeBody::End { .. }))
    {
        problems.push(workflow_problem("Add an end so runs can finish."));
    }
    if has_hot_loop(definition) {
        problems.push(workflow_problem(
            "A loop needs an agent task, a wait, or a human review step so it can't spin.",
        ));
    }
    for node in &definition.nodes {
        if node.max_iterations == Some(0) {
            problems.push(node_problem(
                &node.id,
                "Iteration limit must be at least one.".to_owned(),
            ));
        }
        check_step(definition, node, &mut problems);
    }
    // An unfinished drawing has already been told what to connect.
    if problems.is_empty() {
        check_can_finish(definition, &mut problems);
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::super::{
        BranchCondition, ConditionOperator, EndOutcome, NodeBody, WaitUntil, WorkflowDefinition,
        WorkflowEdge, WorkflowNode, WorkflowProblem, WorkflowTarget, WorkflowTriggerSource,
    };
    use super::*;
    use crate::ids::{RepositoryId, WorkflowId};
    use crate::sessions::ExecutionPolicy;
    use crate::workflows::Schedule;

    fn definition(nodes: Vec<WorkflowNode>, edges: Vec<WorkflowEdge>) -> WorkflowDefinition {
        WorkflowDefinition {
            id: WorkflowId::generate(),
            name: "Test".to_owned(),
            repository_ids: vec![RepositoryId::generate()],
            target: WorkflowTarget::NewStream,
            failure_policy: super::super::WorkflowFailurePolicy::default(),
            memory_enabled: true,
            requires_review: false,
            overall_duration_minutes: None,
            attached: None,
            nodes,
            edges,
        }
    }

    fn node(id: &str, body: NodeBody) -> WorkflowNode {
        WorkflowNode {
            id: id.to_owned(),
            label: id.to_owned(),
            max_iterations: None,
            shared: None,
            body,
        }
    }

    fn trigger() -> WorkflowNode {
        node(
            "t",
            NodeBody::Trigger {
                source: WorkflowTriggerSource::Schedule {
                    schedule: Schedule::Interval { minutes: 60 },
                    time_zone: "UTC".to_owned(),
                },
                bindings: vec!["issue_id".to_owned()],
            },
        )
    }

    fn agent_with(instructions: &str) -> WorkflowNode {
        node(
            "a",
            NodeBody::AgentTask {
                approval_level: None,
                prompt: None,
                task_definition_id: None,
                instructions: instructions.to_owned(),
                purpose: None,
                provider: None,
                continue_session: Some(false),
                session_from: None,
                execution_policy: ExecutionPolicy::Ordinary,
                model: None,
                effort: None,
                result_schema: None,
                outputs: vec!["disposition".to_owned()],
            },
        )
    }

    fn agent() -> WorkflowNode {
        agent_with("Look at {{issue_id}}")
    }

    fn end() -> WorkflowNode {
        node(
            "e",
            NodeBody::End {
                outcome: EndOutcome::Succeeded,
                resolve_stream: true,
                handoff: None,
            },
        )
    }

    fn wait() -> WorkflowNode {
        node(
            "w",
            NodeBody::Wait {
                until: WaitUntil::Duration { minutes: 5 },
            },
        )
    }

    fn branch() -> WorkflowNode {
        node(
            "b",
            NodeBody::Branch {
                conditions: vec![condition("c1", "Keep going", "disposition")],
            },
        )
    }

    fn condition(id: &str, label: &str, variable: &str) -> BranchCondition {
        BranchCondition {
            id: id.to_owned(),
            label: label.to_owned(),
            variable: variable.to_owned(),
            operator: ConditionOperator::Equals,
            value: "continue".to_owned(),
        }
    }

    fn edge(from: &str, port: &str, to: &str) -> WorkflowEdge {
        WorkflowEdge {
            id: format!("{from}:{port}->{to}"),
            from: from.to_owned(),
            port: port.to_owned(),
            to: to.to_owned(),
        }
    }

    fn problem(node_id: Option<&str>, message: &str) -> WorkflowProblem {
        WorkflowProblem {
            node_id: node_id.map(ToOwned::to_owned),
            message: message.to_owned(),
        }
    }

    const HOT_LOOP: &str =
        "A loop needs an agent task, a wait, or a human review step so it can't spin.";

    #[test]
    fn refuses_an_unpaced_branch_loop_even_with_an_agent_before_it() {
        let problems = validate(&definition(
            vec![trigger(), agent(), branch(), end()],
            vec![
                edge("t", "next", "a"),
                edge("a", "next", "b"),
                edge("b", "c1", "b"),
                edge("b", "otherwise", "e"),
            ],
        ));
        assert!(problems.contains(&problem(None, HOT_LOOP)));
    }

    #[test]
    fn says_when_a_step_cannot_reach_an_end() {
        let looping = node(
            "b",
            NodeBody::Branch {
                conditions: vec![condition("c1", "Keep going", "issue_id")],
            },
        );
        let problems = validate(&definition(
            vec![trigger(), looping, wait(), end()],
            vec![
                edge("t", "next", "b"),
                edge("b", "c1", "w"),
                edge("b", "otherwise", "e"),
                edge("w", "next", "w"),
            ],
        ));
        assert_eq!(
            problems,
            [problem(
                Some("w"),
                "Runs that reach this step can't finish."
            )]
        );
    }

    #[test]
    fn outputs_must_be_set_on_every_path_before_use() {
        let mut a = agent_with("Use {{disposition}}");
        let graph = definition(
            vec![trigger(), a.clone(), wait(), end()],
            vec![
                edge("t", "next", "a"),
                edge("a", "next", "w"),
                edge("w", "next", "a"),
                edge("a", "failed", "e"),
            ],
        );
        assert!(!variables_before(&graph, "a").contains(&"disposition"));
        assert!(
            validate(&graph)
                .iter()
                .any(|p| p.message.contains("disposition"))
        );
        if let NodeBody::AgentTask { instructions, .. } = &mut a.body {
            instructions.clear();
        }
        let graph = definition(
            vec![trigger(), branch(), a, end()],
            vec![
                edge("t", "next", "b"),
                edge("b", "c1", "a"),
                edge("b", "otherwise", "e"),
                edge("a", "next", "e"),
            ],
        );
        assert!(!variables_before(&graph, "e").contains(&"disposition"));
        assert!(variables_before(&graph, "e").contains(&"issue_id"));
    }

    #[test]
    fn finds_placeholders() {
        assert_eq!(placeholders("{{a}} {{ b }} {{a}}"), ["a", "b"]);
        assert_eq!(placeholders("{{{c}}} {{ {{d}}"), ["c", "d"]);
        assert!(placeholders("{{1a}} {{a b}} {{}} {a} {{é}} {{open").is_empty());
    }

    fn attached_place(stage: WorkflowStage, starts_stage: bool) -> super::super::AttachedNode {
        super::super::AttachedNode {
            stage,
            starts_stage,
            automatic: false,
            while_changed: false,
            time_limit_minutes: None,
        }
    }

    #[test]
    fn checks_person_task_stages_in_attached_workflows() {
        let mut graph = definition(
            vec![
                node("planning", NodeBody::Planning),
                node(
                    "open-pr",
                    NodeBody::YourTurn {
                        task: super::super::PersonTask::OpenPullRequest,
                    },
                ),
                node(
                    "update-pr",
                    NodeBody::YourTurn {
                        task: super::super::PersonTask::UpdatePullRequest,
                    },
                ),
                node(
                    "respond",
                    NodeBody::YourTurn {
                        task: super::super::PersonTask::RespondToPullRequest,
                    },
                ),
                node(
                    "merged",
                    NodeBody::End {
                        outcome: EndOutcome::Succeeded,
                        resolve_stream: false,
                        handoff: None,
                    },
                ),
            ],
            vec![
                edge("planning", "build", "update-pr"),
                edge("update-pr", "next", "respond"),
                edge("respond", "merged", "open-pr"),
                edge("open-pr", "next", "merged"),
            ],
        );
        graph.target = WorkflowTarget::TriggerStream;
        graph.attached = Some(super::super::AttachedWorkflow {
            start: Some("planning".to_owned()),
            nodes: [
                (
                    "planning".to_owned(),
                    attached_place(WorkflowStage::Planning, true),
                ),
                (
                    "update-pr".to_owned(),
                    attached_place(WorkflowStage::LocalReview, true),
                ),
                (
                    "respond".to_owned(),
                    attached_place(WorkflowStage::Build, true),
                ),
                (
                    "open-pr".to_owned(),
                    attached_place(WorkflowStage::PullRequest, true),
                ),
                (
                    "merged".to_owned(),
                    attached_place(WorkflowStage::Done, true),
                ),
            ]
            .into_iter()
            .collect(),
            loops: std::collections::BTreeMap::new(),
            state_actions: Vec::new(),
        });

        let problems = validate(&graph);
        assert!(
            problems
                .iter()
                .any(|p| p.node_id.as_deref() == Some("open-pr")),
            "expected problem on open-pr in PullRequest stage, got {problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.node_id.as_deref() == Some("update-pr")),
            "expected problem on update-pr outside PullRequest stage, got {problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|p| p.node_id.as_deref() == Some("respond")),
            "expected problem on respond outside PullRequest stage, got {problems:?}"
        );
    }

    /// Planning, then Update the pull request, then a `task` step whose
    /// Closed port leads to `closed_to`.
    fn closed_exit_graph(
        task: super::super::PersonTask,
        closed_to: Option<&str>,
    ) -> WorkflowDefinition {
        let end = |resolve_stream| NodeBody::End {
            outcome: EndOutcome::Succeeded,
            resolve_stream,
            handoff: None,
        };
        let out = if task == super::super::PersonTask::RespondToPullRequest {
            "merged"
        } else {
            "next"
        };
        let mut edges = vec![
            edge("planning", "build", "update"),
            edge("update", "next", "pr"),
            edge("pr", out, "merged"),
        ];
        if let Some(to) = closed_to {
            edges.push(edge("pr", "closed", to));
        }
        let mut graph = definition(
            vec![
                node("planning", NodeBody::Planning),
                node(
                    "update",
                    NodeBody::YourTurn {
                        task: super::super::PersonTask::UpdatePullRequest,
                    },
                ),
                node("pr", NodeBody::YourTurn { task }),
                node("merged", end(false)),
                node("closed", end(true)),
            ],
            edges,
        );
        graph.target = WorkflowTarget::TriggerStream;
        graph.attached = Some(super::super::AttachedWorkflow {
            start: Some("planning".to_owned()),
            nodes: [
                ("planning", attached_place(WorkflowStage::Planning, true)),
                ("update", attached_place(WorkflowStage::PullRequest, true)),
                ("pr", attached_place(WorkflowStage::PullRequest, false)),
                ("merged", attached_place(WorkflowStage::Done, true)),
                ("closed", attached_place(WorkflowStage::Done, false)),
            ]
            .into_iter()
            .map(|(id, place)| (id.to_owned(), place))
            .collect(),
            loops: std::collections::BTreeMap::new(),
            state_actions: Vec::new(),
        });
        graph
    }

    #[test]
    fn pull_request_steps_have_an_optional_closed_port_that_ends_the_run() {
        for task in [
            super::super::PersonTask::RespondToPullRequest,
            super::super::PersonTask::UpdatePullRequest,
        ] {
            let ports = output_ports(&NodeBody::YourTurn { task });
            let closed = ports.iter().find(|port| port.id == "closed").unwrap();
            assert_eq!((closed.label.as_str(), closed.required), ("Closed", false));
            assert_eq!(
                validate(&closed_exit_graph(task, Some("closed"))),
                [],
                "{task:?}"
            );
            // Unconnected, a closed pull request asks the person, as before.
            let mut unconnected = closed_exit_graph(task, None);
            unconnected.edges.push(edge("update", "closed", "closed"));
            assert_eq!(validate(&unconnected), [], "{task:?}");
            // A closed pull request can't do more work, so the port ends the run.
            let mut wrong = closed_exit_graph(task, Some("update"));
            wrong.edges.push(edge("update", "closed", "closed"));
            assert_eq!(
                validate(&wrong),
                [problem(Some("pr"), "Connect “Closed” to an end step.")],
                "{task:?}"
            );
        }
        let open = output_ports(&NodeBody::YourTurn {
            task: super::super::PersonTask::OpenPullRequest,
        });
        assert!(open.iter().all(|port| port.id != "closed"));
    }

    #[test]
    fn open_pull_request_requires_a_pull_request_stage() {
        let mut graph = definition(
            vec![
                node("planning", NodeBody::Planning),
                node(
                    "open-pr",
                    NodeBody::YourTurn {
                        task: super::super::PersonTask::OpenPullRequest,
                    },
                ),
                node(
                    "merged",
                    NodeBody::End {
                        outcome: EndOutcome::Succeeded,
                        resolve_stream: false,
                        handoff: None,
                    },
                ),
            ],
            vec![
                edge("planning", "build", "open-pr"),
                edge("open-pr", "next", "merged"),
            ],
        );
        graph.target = WorkflowTarget::TriggerStream;
        graph.attached = Some(super::super::AttachedWorkflow {
            start: Some("planning".to_owned()),
            nodes: [
                (
                    "planning".to_owned(),
                    attached_place(WorkflowStage::Planning, true),
                ),
                (
                    "open-pr".to_owned(),
                    attached_place(WorkflowStage::LocalReview, true),
                ),
                (
                    "merged".to_owned(),
                    attached_place(WorkflowStage::Done, true),
                ),
            ]
            .into_iter()
            .collect(),
            loops: std::collections::BTreeMap::new(),
            state_actions: Vec::new(),
        });

        let problems = validate(&graph);
        assert!(
            problems
                .iter()
                .any(|p| p.node_id.as_deref() == Some("open-pr")),
            "expected problem on open-pr without a PullRequest stage, got {problems:?}"
        );
    }
}
