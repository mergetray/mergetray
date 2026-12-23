//! How streams' workflow steps started, and what it takes to have one start
//! on its own. `automation_score` decides which are worth suggesting.

use rusqlite::{Connection, params};

use super::attached::{StreamRun, StreamStep, StreamStepStatus, place, state_action_rule};
use super::attached_view::{
    approved_choices, default_review_workflow, default_workflow, manual, semi_automatic,
};
use super::{NodeBody, RepositoryWorkflowKind, WorkflowDefinition, WorkflowNode, WorkflowState};
use crate::actions::Action;
use crate::automation_score::{StepFact, StepKey, StepStart, first_starts};
use crate::db;
use crate::error::CoreError;
use crate::ids::RepositoryId;
use crate::prompts::AgentTaskKind;
use crate::sessions::{ApprovalLevel, SessionProvider};

/// How each agent step first went in each stream, leaving out the Oracle.
pub(crate) fn step_facts(
    conn: &Connection,
    repository: Option<RepositoryId>,
) -> Result<Vec<StepFact>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT r.run_json, s.repository_id FROM stream_runs r
         JOIN streams s ON s.id = r.stream_id
         WHERE s.origin != 'oracle' AND (?1 IS NULL OR s.repository_id = ?1)",
    )?;
    let rows = statement.query_map(params![repository], |row| {
        Ok((db::json_column::<StreamRun>(row, 0)?, row.get(1)?))
    })?;
    let mut facts = Vec::new();
    for row in rows {
        let (run, repository) = row?;
        facts.extend(run_facts(&run, repository));
    }
    Ok(first_starts(facts))
}

fn run_facts(run: &StreamRun, repository: Option<RepositoryId>) -> Vec<StepFact> {
    let fact = |node: &str, at, start| StepFact {
        key: StepKey {
            repository,
            workflow: run.workflow_id,
            node: node.to_owned(),
        },
        stream: run.stream_id,
        at,
        start,
    };
    let mut facts: Vec<StepFact> = run
        .steps
        .iter()
        .filter(|step| {
            find(&run.definition, &step.node_id).is_some_and(could_start_itself)
                && !built_outside(step)
        })
        .map(|step| fact(&step.node_id, step.started_at, how_it_started(step)))
        .collect();
    facts.extend(
        passed_over(run)
            .into_iter()
            .map(|node| fact(node, run.started_at, StepStart::Skipped)),
    );
    facts
}

const fn how_it_started(step: &StreamStep) -> StepStart {
    match (step.status, step.automatic) {
        (StreamStepStatus::Skipped, _) => StepStart::Skipped,
        (_, false) => StepStart::ByHand,
        (StreamStepStatus::Succeeded, true) => StepStart::Automatic,
        (
            StreamStepStatus::Running | StreamStepStatus::Failed | StreamStepStatus::Interrupted,
            true,
        ) => StepStart::Unfinished,
    }
}

/// A build in a session outside the workflow is logged as one instant.
fn built_outside(step: &StreamStep) -> bool {
    !step.automatic
        && step.status == StreamStepStatus::Succeeded
        && step.finished_at == Some(step.started_at)
}

/// Stages' first steps that the run went past without a record, such as a
/// review when the pull request was opened first. Later steps in a stage can
/// depend on what came before, so not reaching one isn't skipping it.
fn passed_over(run: &StreamRun) -> Vec<&str> {
    let Some(attached) = &run.definition.attached else {
        return Vec::new();
    };
    let reached = run.stage();
    let began = run
        .steps
        .iter()
        .filter_map(|step| place(&run.definition, &step.node_id))
        .map(|place| place.stage)
        .min();
    let (Some(reached), Some(began)) = (reached, began) else {
        return Vec::new();
    };
    attached
        .nodes
        .iter()
        .filter(|(id, place)| {
            place.starts_stage
                && began < place.stage
                && place.stage < reached
                && find(&run.definition, id).is_some_and(could_start_itself)
                && !run.steps.iter().any(|step| step.node_id == **id)
        })
        .map(|(id, _)| id.as_str())
        .collect()
}

fn find<'a>(definition: &'a WorkflowDefinition, id: &str) -> Option<&'a WorkflowNode> {
    definition.all_nodes().find(|node| node.id == id)
}

/// Whether an agent does this step and it's one to hand over. Opening a pull
/// request stays with the person, and so does Full access.
fn could_start_itself(node: &WorkflowNode) -> bool {
    matches!(
        &node.body,
        NodeBody::AgentTask { purpose, approval_level, .. }
            if *purpose != Some(AgentTaskKind::PreparePullRequest)
                && !approval_level.is_some_and(ApprovalLevel::is_full_access)
    )
}

fn starts_itself(definition: &WorkflowDefinition, id: &str) -> bool {
    place(definition, id).is_some_and(|place| place.automatic)
        || state_action_rule(definition, id).is_some_and(|rule| rule.automatic)
}

/// Whether a step a person starts by hand could start on its own instead.
pub(crate) enum Proposal {
    Offer(Box<Offer>),
    /// New streams already do it.
    Accepted,
    Impossible,
}

pub(crate) struct Offer {
    pub(crate) label: String,
    pub(crate) repository: Option<String>,
    pub(crate) action: Action,
    /// Everything the action changes, in plain words.
    pub(crate) effects: Vec<String>,
}

pub(crate) fn propose(conn: &Connection, key: &StepKey) -> Result<Proposal, CoreError> {
    let own = default_workflow(conn, key.repository)?;
    let is_default =
        own == key.workflow || default_review_workflow(conn, key.repository)? == key.workflow;
    let choices = approved_choices(conn, key.repository)?;
    let choice = |id| choices.iter().find(|choice| choice.id == id);
    if choice(key.workflow).is_some_and(|current| starts_itself(current, &key.node))
        || (!is_default && choice(own).is_some_and(|current| starts_itself(current, &key.node)))
    {
        return Ok(Proposal::Accepted);
    }
    let repository = key
        .repository
        .map(|id| db::require_repository(conn, id))
        .transpose()?;

    // Switching to a shipped workflow keeps both as they came.
    if let Some(repository) = &repository
        && own == manual()
        && key.workflow == own
        && let Some(current) = choice(own)
        && let Some(node) = find(current, &key.node)
        && let Some(semi) = choice(semi_automatic())
        && starts_itself(semi, &key.node)
    {
        return Ok(Proposal::Offer(Box::new(Offer {
            label: node.label.clone(),
            effects: switch_effects(conn, current, semi, &repository.to_string())?,
            repository: Some(repository.to_string()),
            action: Action::SetRepositoryWorkflow {
                repository_id: repository.id,
                workflow_id: semi.id,
                kind: RepositoryWorkflowKind::OwnStreams,
            },
        })));
    }

    let workflow = super::store::require(conn, key.workflow)?;
    let mut definition = workflow.definition;
    if workflow.state != WorkflowState::Enabled || !start_itself(&mut definition, &key.node) {
        return Ok(Proposal::Impossible);
    }
    let Some(node) = find(&definition, &key.node).filter(|node| could_start_itself(node)) else {
        return Ok(Proposal::Impossible);
    };
    let label = node.label.clone();
    let mut effects = vec![format!(
        "{label} starts on its own in every new stream that uses {}, in any repository.",
        definition.name
    )];
    effects.extend(checks_note(conn, &[node])?);
    match super::actions::runnable(conn, &definition) {
        Ok(()) => {}
        // Such as a loop that would never stop for a person.
        Err(CoreError::Invalid(_)) => return Ok(Proposal::Impossible),
        Err(error) => return Err(error),
    }
    Ok(Proposal::Offer(Box::new(Offer {
        label,
        repository: repository.map(|repository| repository.to_string()),
        action: Action::EditWorkflow {
            expected_revision: workflow.revision,
            definition,
        },
        effects,
    })))
}

/// Makes the step automatic. Returns whether the workflow has it.
fn start_itself(definition: &mut WorkflowDefinition, id: &str) -> bool {
    let Some(attached) = &mut definition.attached else {
        return false;
    };
    if let Some(place) = attached.nodes.get_mut(id) {
        place.automatic = true;
        return true;
    }
    if let Some(rule) = attached.state_actions.iter_mut().find(|rule| rule.id == id) {
        rule.automatic = true;
        return true;
    }
    false
}

/// What a repository's new streams do differently after switching workflows.
fn switch_effects(
    conn: &Connection,
    from: &WorkflowDefinition,
    to: &WorkflowDefinition,
    repository: &str,
) -> Result<Vec<String>, CoreError> {
    let mut effects = vec![format!(
        "New streams in {repository} use {} instead of {}.",
        to.name, from.name
    )];
    let started: Vec<&WorkflowNode> = to
        .all_nodes()
        .filter(|node| {
            matches!(node.body, NodeBody::AgentTask { .. })
                && starts_itself(to, &node.id)
                && !starts_itself(from, &node.id)
        })
        .collect();
    let labels: Vec<&str> = started.iter().map(|node| node.label.as_str()).collect();
    effects.push(format!("These start on their own: {}.", labels.join(", ")));
    if marks_done(to) && !marks_done(from) {
        effects.push("A stream is marked done when its pull request merges.".to_owned());
    }
    effects.extend(checks_note(conn, &started)?);
    Ok(effects)
}

fn marks_done(definition: &WorkflowDefinition) -> bool {
    definition.nodes.iter().any(|node| {
        matches!(
            node.body,
            NodeBody::End {
                resolve_stream: true,
                ..
            }
        )
    })
}

/// Says so when an agent that would start on its own can't run commands.
fn checks_note(conn: &Connection, nodes: &[&WorkflowNode]) -> Result<Option<String>, CoreError> {
    let default_agent = crate::settings::default_agent(conn)?;
    let limited = nodes.iter().any(|node| {
        matches!(
            &node.body,
            NodeBody::AgentTask { provider, .. }
                if matches!(
                    provider.unwrap_or(default_agent),
                    SessionProvider::ClaudeCode | SessionProvider::Pi
                )
        )
    });
    Ok(limited.then(|| {
        "Claude Code and Pi can’t run your repository’s checks in steps that start on their own."
            .to_owned()
    }))
}
