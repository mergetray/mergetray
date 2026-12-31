//! Creating and editing a workflow and moving it through its lifecycle, and
//! the queries that read them back.

use std::collections::{BTreeMap, HashSet};

use rusqlite::Connection;

use super::validate::validate;
use super::{
    AttachedNode, AttachedWorkflow, EndOutcome, NodeBody, Workflow, WorkflowDefinition,
    WorkflowNode, WorkflowProblem, WorkflowState, WorkflowTarget, WorkflowTriggerSource,
    WorkflowView, store,
};
use crate::actions::{ActionOutcome, Actor};
use crate::workflows::{Schedule, Weekday};

use crate::db;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, RepositoryId, TriggerId, WorkflowId};
use crate::service::{Core, MAX_TITLE_CHARS};
use crate::stream_workflow::WorkflowStage;

use super::WaitUntil;

fn saved(workflow: Workflow) -> ActionOutcome {
    ActionOutcome::WorkflowSaved {
        workflow: Box::new(workflow),
    }
}

fn source_variables(
    conn: &Connection,
    source: &WorkflowTriggerSource,
) -> Result<Vec<String>, CoreError> {
    Ok(match source {
        WorkflowTriggerSource::MergeQueueRejected => [
            "pull_request_number",
            "pull_request_url",
            "head_sha",
            "merge_queue_reason",
        ]
        .map(str::to_owned)
        .to_vec(),
        WorkflowTriggerSource::PullRequestMerged | WorkflowTriggerSource::PrCondition { .. } => {
            ["pull_request_number", "pull_request_url", "head_sha"]
                .map(str::to_owned)
                .to_vec()
        }
        WorkflowTriggerSource::Webhook {
            trigger_id: Some(id),
        } => crate::workflows::helpers::trigger_variables(conn, *id)?
            .unwrap_or_default()
            .into_iter()
            .map(|variable| variable.name)
            .collect(),
        WorkflowTriggerSource::Schedule { .. }
        | WorkflowTriggerSource::Webhook { .. }
        | WorkflowTriggerSource::Manual
        | WorkflowTriggerSource::PersonStarted { .. } => Vec::new(),
    })
}

fn resolved_definition(
    conn: &Connection,
    definition: &WorkflowDefinition,
) -> Result<WorkflowDefinition, CoreError> {
    let tasks = crate::tasks::load(conn)?.definitions;
    let mut resolved = definition.clone();
    let bind_plain = definition.binds_trigger_variables();
    for node in resolved.all_nodes_mut() {
        if let NodeBody::Trigger { source, bindings } = &mut node.body
            && !matches!(source, WorkflowTriggerSource::Webhook { trigger_id: None })
        {
            *bindings = source_variables(conn, source)?;
        }
        if let NodeBody::AgentTask {
            task_definition_id,
            instructions,
            result_schema,
            outputs,
            ..
        } = &mut node.body
        {
            if let Some(task) = tasks
                .iter()
                .find(|task| Some(task.id) == *task_definition_id)
            {
                if task.plain_text && bind_plain {
                    instructions.clone_from(&task.template);
                } else {
                    instructions.clear();
                }
                if result_schema.is_none() {
                    *result_schema = task.result_schema.as_ref().map(ToString::to_string);
                }
            }
            *outputs = result_schema
                .as_deref()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
                .and_then(|schema| {
                    schema
                        .get("required")
                        .and_then(serde_json::Value::as_array)
                        .cloned()
                })
                .into_iter()
                .flatten()
                .filter_map(|value| value.as_str().map(str::to_owned))
                .collect();
        }
    }
    Ok(resolved)
}

fn problems(
    conn: &Connection,
    definition: &WorkflowDefinition,
) -> Result<Vec<WorkflowProblem>, CoreError> {
    let mut problems = validate(&resolved_definition(conn, definition)?);
    match check_references(conn, definition) {
        Ok(()) => {}
        Err(error @ (CoreError::Invalid(_) | CoreError::NotFound { .. })) => {
            problems.push(WorkflowProblem {
                node_id: None,
                message: error.to_string(),
            });
        }
        Err(error) => return Err(error),
    }
    Ok(problems)
}

fn view(
    conn: &Connection,
    workflow: Workflow,
    health: &crate::workflows::SchedulerHealth,
) -> Result<WorkflowView, CoreError> {
    let problems = problems(conn, &workflow.definition)?;
    let runs = super::runs::list(conn, workflow.definition.id)?;
    let attention_count = super::runs::attention_count(conn, workflow.definition.id)?;
    let next_due_at = conn.query_row(
        "SELECT next_due_at FROM workflows WHERE id = ?1",
        [workflow.definition.id],
        |row| row.get(0),
    )?;
    Ok(WorkflowView {
        workflow,
        problems,
        runs,
        next_due_at,
        health: health.clone(),
        attention_count,
        memory: Vec::new(),
    })
}

fn not_archived(workflow: &Workflow) -> Result<(), CoreError> {
    if workflow.state == WorkflowState::Archived {
        return Err(CoreError::invalid("This workflow is archived."));
    }
    Ok(())
}

/// A new workflow's graph: a trigger and an end, not yet connected.
fn starter(
    id: WorkflowId,
    repository_id: Option<RepositoryId>,
    time_zone: &str,
) -> WorkflowDefinition {
    let weekdays = Weekday::ALL.into_iter().take(5).collect();
    WorkflowDefinition {
        id,
        name: "Untitled routine".to_owned(),
        repository_ids: repository_id.into_iter().collect(),
        target: WorkflowTarget::NewStream,
        failure_policy: super::WorkflowFailurePolicy::default(),
        memory_enabled: true,
        requires_review: false,
        overall_duration_minutes: None,
        attached: None,
        nodes: vec![
            WorkflowNode {
                id: "trigger".to_owned(),
                label: "Trigger".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Trigger {
                    source: WorkflowTriggerSource::Schedule {
                        schedule: Schedule::Weekly {
                            days: weekdays,
                            time: "09:00".to_owned(),
                        },
                        time_zone: time_zone.to_owned(),
                    },
                    bindings: Vec::new(),
                },
            },
            WorkflowNode {
                id: "end".to_owned(),
                label: "End".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::End {
                    outcome: EndOutcome::Succeeded,
                    resolve_stream: false,
                    handoff: None,
                },
            },
        ],
        edges: Vec::new(),
    }
}

/// Checks what makes a definition a graph at all, which even a draft must be,
/// and returns it with its name cleaned up.
pub(super) fn well_formed(
    definition: &WorkflowDefinition,
) -> Result<WorkflowDefinition, CoreError> {
    let name = definition.name.trim();
    if name.is_empty() {
        return Err(CoreError::invalid("A workflow needs a name."));
    }
    if name.chars().count() > MAX_TITLE_CHARS {
        return Err(CoreError::invalid(format!(
            "Names are limited to {MAX_TITLE_CHARS} characters."
        )));
    }
    let mut nodes = HashSet::new();
    if !definition
        .nodes
        .iter()
        .all(|node| nodes.insert(node.id.as_str()))
    {
        return Err(CoreError::invalid("Two steps share an id."));
    }
    let mut ports = HashSet::new();
    let mut edge_ids = HashSet::new();
    for edge in &definition.edges {
        if !edge_ids.insert(edge.id.as_str()) {
            return Err(CoreError::invalid("Two edges share an id."));
        }
        if !nodes.contains(edge.from.as_str()) || !nodes.contains(edge.to.as_str()) {
            return Err(CoreError::invalid(
                "An edge leads from or to a step that isn't in the workflow.",
            ));
        }
        if !ports.insert((edge.from.as_str(), edge.port.as_str())) {
            return Err(CoreError::invalid(
                "A port leads to one next step, not several.",
            ));
        }
    }
    let mut repositories = HashSet::new();
    let repository_ids = definition
        .repository_ids
        .iter()
        .copied()
        .filter(|id| repositories.insert(*id))
        .collect();
    Ok(WorkflowDefinition {
        name: name.to_owned(),
        repository_ids,
        ..definition.clone()
    })
}

fn check_trigger(conn: &Connection, trigger_id: Option<TriggerId>) -> Result<(), CoreError> {
    match trigger_id {
        Some(id) if crate::triggers::store::load(conn, id)?.is_none() => {
            Err(CoreError::invalid("A chosen trigger no longer exists."))
        }
        _ => Ok(()),
    }
}

fn check_handoff_workflow(
    conn: &Connection,
    definition: &WorkflowDefinition,
    workflow_id: WorkflowId,
    node_id: Option<&str>,
) -> Result<(), CoreError> {
    let target = match store::require(conn, workflow_id) {
        Ok(target) => target,
        Err(CoreError::NotFound { .. }) => {
            return Err(CoreError::invalid("The handoff workflow no longer exists."));
        }
        Err(error) => return Err(error),
    };
    if target.definition.attached.is_none() {
        return Err(CoreError::invalid(
            "A routine can only hand off to a stream workflow.",
        ));
    }
    let approved = super::attached::approved(conn, workflow_id)?;
    let Some(approved) = approved.filter(|_| target.state == WorkflowState::Enabled) else {
        return Err(CoreError::invalid(
            "Turn the handoff workflow on before using it.",
        ));
    };
    if !definition.repository_ids.is_empty()
        && !definition
            .repository_ids
            .iter()
            .all(|&repo_id| approved.definition.matches_repository(Some(repo_id)))
    {
        return Err(CoreError::invalid(
            "The handoff workflow isn't available for this routine's repository.",
        ));
    }
    if let Some(node_id) = node_id {
        let _node = super::attached::check_handoff_node(&approved.definition, node_id)?;
    }
    Ok(())
}

/// Checks that each output a task node exposes is a required field of its
/// result schema, so the value is there whenever the task succeeds.
fn check_outputs(outputs: &[String], schema: Option<&serde_json::Value>) -> Result<(), CoreError> {
    for output in outputs {
        if !schema
            .and_then(|schema| schema.get("required"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|required| required.contains(&serde_json::Value::String(output.clone())))
        {
            return Err(CoreError::invalid(format!(
                "Output {output} is not guaranteed by this task's result schema."
            )));
        }
    }
    Ok(())
}

pub(super) struct AgentSettings<'a> {
    pub(super) label: Option<&'a str>,
    pub(super) provider: Option<crate::sessions::SessionProvider>,
    pub(super) model: Option<&'a str>,
    pub(super) effort: Option<&'a str>,
    pub(super) approval_level: Option<crate::sessions::ApprovalLevel>,
    pub(super) execution_policy: &'a crate::sessions::ExecutionPolicy,
    pub(super) result_schema: Option<&'a str>,
    pub(super) fallback_schema: Option<&'a serde_json::Value>,
    pub(super) outputs: &'a [String],
    pub(super) check_schema_and_outputs: bool,
    pub(super) continues_session: bool,
}

/// Validates agent, policy, approval, result schema, and outputs for both
/// workflow agent steps and shared nodes against the configured default agent.
pub(super) fn check_agent_settings(
    settings: &AgentSettings<'_>,
    default_agent: crate::sessions::SessionProvider,
) -> Result<(), CoreError> {
    // A model, effort, or approval level belongs to one agent, and the default
    // agent can change.
    if settings.provider.is_none()
        && (settings.model.is_some()
            || settings.effort.is_some()
            || settings.approval_level.is_some())
    {
        return Err(CoreError::invalid(match settings.label {
            Some(label) => format!(
                "Choose an agent for \u{201c}{label}\u{201d} before choosing its model, effort, or approval level."
            ),
            None => {
                "Choose an agent before choosing its model, effort, or approval level.".to_owned()
            }
        }));
    }
    let provider = settings.provider.unwrap_or(default_agent);
    crate::sessions::policy::validate(settings.execution_policy, provider)?;
    crate::sessions::approval_level::validate(
        settings.approval_level,
        provider,
        settings.execution_policy,
    )?;
    if settings.check_schema_and_outputs {
        let parsed = settings
            .result_schema
            .map(|text| {
                serde_json::from_str::<serde_json::Value>(text)
                    .map_err(|error| CoreError::invalid(format!("Invalid result schema: {error}")))
            })
            .transpose()?;
        let schema = parsed.as_ref().or(settings.fallback_schema);
        if settings.continues_session && schema.is_some() {
            return Err(CoreError::invalid(
                "Structured results need a fresh session.",
            ));
        }
        if let Some(schema) = schema {
            crate::sessions::results::validate_schema(schema)?;
        }
        check_outputs(settings.outputs, schema)?;
    }
    Ok(())
}

fn check_agent_task_reference(
    node: &WorkflowNode,
    tasks: &[crate::tasks::TaskDefinition],
    default_agent: crate::sessions::SessionProvider,
) -> Result<(), CoreError> {
    let NodeBody::AgentTask {
        task_definition_id,
        result_schema,
        outputs,
        execution_policy,
        approval_level,
        provider,
        continue_session,
        session_from,
        model,
        effort,
        ..
    } = &node.body
    else {
        return Ok(());
    };
    let selected = tasks
        .iter()
        .find(|task| Some(task.id) == *task_definition_id);
    check_agent_settings(
        &AgentSettings {
            label: Some(&node.label),
            provider: *provider,
            model: model.as_deref(),
            effort: effort.as_deref(),
            approval_level: *approval_level,
            execution_policy: selected.map_or(execution_policy, |task| &task.execution_policy),
            result_schema: result_schema.as_deref(),
            fallback_schema: selected.and_then(|task| task.result_schema.as_ref()),
            outputs,
            check_schema_and_outputs: true,
            continues_session: *continue_session == Some(true) || session_from.is_some(),
        },
        default_agent,
    )
}

/// Checks what a definition points at against what exists now. A draft can
/// point at anything; this is for one about to count as runnable.
fn check_references(conn: &Connection, definition: &WorkflowDefinition) -> Result<(), CoreError> {
    for &repository_id in &definition.repository_ids {
        if db::load_repository(conn, repository_id)?.is_none() {
            return Err(CoreError::invalid(
                "A workflow repository isn't registered anymore.",
            ));
        }
    }
    if let WorkflowTarget::Stream { stream_id } = definition.target
        && db::require_stream(conn, stream_id)?.repository_id != definition.single_repository()
    {
        return Err(CoreError::invalid(
            "The target stream is in a different repository from the workflow.",
        ));
    }
    let tasks = crate::tasks::load(conn)?.definitions;
    let default_agent = crate::settings::default_agent(conn)?;
    for node in definition.all_nodes() {
        if let NodeBody::Trigger { source, bindings } = &node.body
            && !matches!(source, WorkflowTriggerSource::Webhook { trigger_id: None })
        {
            let offered = source_variables(conn, source)?;
            if let Some(name) = bindings.iter().find(|name| !offered.contains(name)) {
                return Err(CoreError::invalid(format!(
                    "The trigger does not provide the binding {name}."
                )));
            }
        }
        check_agent_task_reference(node, &tasks, default_agent)?;

        match &node.body {
            NodeBody::Trigger {
                source: WorkflowTriggerSource::Webhook { trigger_id },
                ..
            }
            | NodeBody::Wait {
                until: WaitUntil::Webhook { trigger_id },
            } => check_trigger(conn, *trigger_id)?,
            NodeBody::AgentTask {
                task_definition_id: Some(task_id),
                ..
            } if !tasks.iter().any(|task| task.id == *task_id) => {
                return Err(CoreError::invalid("A chosen task no longer exists."));
            }
            NodeBody::End {
                handoff:
                    Some(super::WorkflowHandoff::Workflow {
                        workflow_id,
                        node_id,
                    }),
                ..
            } => check_handoff_workflow(conn, definition, *workflow_id, node_id.as_deref())?,
            NodeBody::Trigger { .. }
            | NodeBody::AgentTask { .. }
            | NodeBody::DirectAction { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::Check { .. }
            | NodeBody::YourTurn { .. }
            | NodeBody::End { .. } => {}
        }
    }
    Ok(())
}

pub(crate) fn runnable(
    conn: &Connection,
    definition: &WorkflowDefinition,
) -> Result<(), CoreError> {
    let resolved = resolved_definition(conn, definition)?;
    let problems = validate(&resolved);
    if !problems.is_empty() {
        let messages: Vec<_> = problems
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        return Err(CoreError::invalid(messages.join(" ")));
    }
    check_references(conn, definition)
}

impl Core {
    /// Every workflow with a trigger, oldest first, archived ones included.
    /// A stream lists the ones that can be attached to it. Their stages and
    /// limits would be lost in the editor this is for.
    pub fn list_workflows(&self) -> Result<Vec<WorkflowView>, CoreError> {
        let health = self.scheduler_health()?;
        let conn = self.lock()?;
        store::all(&conn)?
            .into_iter()
            .filter(|workflow| workflow.definition.attached.is_none())
            .map(|workflow| view(&conn, workflow, &health))
            .collect()
    }

    pub fn stream_workflow_runs(
        &self,
        stream_id: crate::ids::StreamId,
    ) -> Result<Vec<super::WorkflowRun>, CoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT run_json FROM workflow_runs WHERE stream_id = ?1 ORDER BY queued_at DESC, id DESC",
        )?;
        Ok(statement
            .query_map([stream_id], |row| db::json_column(row, 0))?
            .collect::<Result<_, _>>()?)
    }

    pub fn workflow(&self, workflow_id: WorkflowId) -> Result<WorkflowView, CoreError> {
        let health = self.scheduler_health()?;
        let conn = self.lock()?;
        let mut view = view(&conn, store::require(&conn, workflow_id)?, &health)?;
        view.memory = super::memory::list(&conn, workflow_id)?;
        Ok(view)
    }

    /// Validate a drawing without saving it, including references to current records.
    pub fn validate_workflow(
        &self,
        definition: &WorkflowDefinition,
    ) -> Result<Vec<WorkflowProblem>, CoreError> {
        let conn = self.lock()?;
        problems(&conn, definition)
    }

    fn record_saved(
        &self,
        tx: &Connection,
        id: ActionId,
        workflow: &Workflow,
    ) -> Result<(), CoreError> {
        db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                EventPayload::WorkflowSaved {
                    workflow_id: workflow.definition.id,
                    name: workflow.definition.name.clone(),
                },
            ),
        )
    }

    /// Moves a workflow to `state`, with its event.
    pub(super) fn change_workflow_state(
        &self,
        tx: &Connection,
        id: ActionId,
        mut workflow: Workflow,
        state: WorkflowState,
    ) -> Result<ActionOutcome, CoreError> {
        workflow.state = state;
        workflow.state_reason = None;
        workflow.updated_at = self.now();
        store::update(tx, &workflow)?;
        if state != WorkflowState::Enabled {
            let _rows = tx.execute(
                "UPDATE workflows SET next_due_at = NULL WHERE id = ?1",
                [workflow.definition.id],
            )?;
        }
        db::insert_event(
            tx,
            &self.event(
                id,
                None,
                None,
                EventPayload::WorkflowStateChanged {
                    workflow_id: workflow.definition.id,
                    name: workflow.definition.name.clone(),
                    state,
                },
            ),
        )?;
        Ok(saved(workflow))
    }

    pub(crate) fn create_workflow(
        &self,
        id: ActionId,
        repository_id: Option<RepositoryId>,
        time_zone: &str,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            if let Some(repository_id) = repository_id
                && db::load_repository(tx, repository_id)?.is_none()
            {
                return Err(CoreError::invalid("That repository isn't registered."));
            }
            self.insert_workflow_draft(
                tx,
                id,
                starter(WorkflowId::generate(), repository_id, time_zone),
            )
        })
    }

    pub(crate) fn create_attached_workflow(
        &self,
        id: ActionId,
    ) -> Result<ActionOutcome, CoreError> {
        let planning = "planning".to_owned();
        let definition = WorkflowDefinition {
            id: WorkflowId::generate(),
            name: "Untitled workflow".to_owned(),
            repository_ids: Vec::new(),
            target: WorkflowTarget::TriggerStream,
            failure_policy: super::WorkflowFailurePolicy::KeepEnabled,
            memory_enabled: false,
            requires_review: false,
            overall_duration_minutes: None,
            attached: Some(AttachedWorkflow {
                start: Some(planning.clone()),
                nodes: [(
                    planning.clone(),
                    AttachedNode {
                        stage: WorkflowStage::Planning,
                        starts_stage: true,
                        automatic: false,
                        while_changed: false,
                        time_limit_minutes: None,
                    },
                )]
                .into(),
                loops: BTreeMap::new(),
                state_actions: Vec::new(),
            }),
            nodes: vec![WorkflowNode {
                id: planning,
                label: "Planning".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Planning,
            }],
            edges: Vec::new(),
        };
        self.commit(id, |tx| self.insert_workflow_draft(tx, id, definition))
    }

    /// A draft copy, for a person to change and turn on. It has no approval
    /// of its own, whoever makes it.
    pub(crate) fn copy_workflow(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut definition = store::require(tx, workflow_id)?.definition;
            if definition.attached.is_none() {
                return Err(CoreError::invalid(
                    "Only workflows you attach to a stream can be copied.",
                ));
            }
            definition.id = WorkflowId::generate();
            super::shared_nodes::check_links(tx, &mut definition)?;
            definition.name.push_str(" copy");
            self.insert_workflow_draft(tx, id, well_formed(&definition)?)
        })
    }

    pub(super) fn insert_workflow_draft(
        &self,
        tx: &Connection,
        id: ActionId,
        definition: WorkflowDefinition,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let workflow = Workflow {
            definition,
            revision: 1,
            state: WorkflowState::Draft,
            state_reason: None,
            started_at: None,
            created_at: now,
            updated_at: now,
        };
        store::insert(tx, &workflow)?;
        self.record_saved(tx, id, &workflow)?;
        Ok(saved(workflow))
    }

    pub(crate) fn edit_workflow(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        actor: Actor,
        definition: &WorkflowDefinition,
        expected_revision: u32,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let mut workflow = store::require(tx, definition.id)?;
        not_archived(&workflow)?;
        if workflow.revision != expected_revision {
            return Err(CoreError::invalid(
                "This workflow changed in another editor. Reopen it before saving.",
            ));
        }
        let mut definition = well_formed(definition)?;
        super::shared_nodes::check_links(tx, &mut definition)?;
        if definition == workflow.definition {
            return Ok(saved(workflow));
        }
        if definition.attached.is_some() != workflow.definition.attached.is_some() {
            if workflow.state != WorkflowState::Draft {
                return Err(CoreError::invalid(
                    "A workflow that's been turned on can't change between one you attach to a stream and one with a trigger.",
                ));
            }
            crate::policy::require_workflow_kind_change(actor)?;
        }
        if workflow.state == WorkflowState::Enabled {
            if definition.attached.is_none() {
                runnable(tx, &definition).map_err(|error| {
                    CoreError::invalid(format!("Pause this workflow to save that. {error}"))
                })?;
            } else {
                runnable(tx, &definition)?;
            }
            // After validation, so a person is only asked about a change that can apply.
            crate::policy::require_workflow_edit_access(
                tx,
                id,
                actor,
                &workflow.definition,
                &definition,
            )?;
            if definition.attached.is_none() {
                super::person::require(tx, id, "make this change, or pause the workflow first")?;
            } else {
                super::person::require(tx, id, "edit this workflow")?;
            }
        } else {
            crate::policy::require_workflow_edit_access(
                tx,
                id,
                actor,
                &workflow.definition,
                &definition,
            )?;
        }
        if workflow.state == WorkflowState::Enabled
            && super::runs::source(&workflow)
                != definition.nodes.iter().find_map(|node| match &node.body {
                    NodeBody::Trigger { source, .. } => Some(source),
                    NodeBody::AgentTask { .. }
                    | NodeBody::DirectAction { .. }
                    | NodeBody::Wait { .. }
                    | NodeBody::Branch { .. }
                    | NodeBody::HumanReview { .. }
                    | NodeBody::Planning
                    | NodeBody::Check { .. }
                    | NodeBody::YourTurn { .. }
                    | NodeBody::End { .. } => None,
                })
        {
            let mut changed = workflow.clone();
            changed.definition = definition.clone();
            super::runs::reset(tx, &changed, now)?;
        }
        if workflow.definition.overall_duration_minutes.is_none()
            && definition.overall_duration_minutes.is_some()
        {
            let has_runs: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE workflow_id = ?1)",
                [definition.id],
                |row| row.get(0),
            )?;
            workflow.started_at =
                (workflow.state != WorkflowState::Draft && has_runs).then_some(now);
        }
        workflow.definition = definition;
        workflow.revision = workflow.revision.saturating_add(1);
        workflow.updated_at = now;
        store::update(tx, &workflow)?;
        if workflow.state == WorkflowState::Enabled && workflow.definition.attached.is_some() {
            super::attached::save_approval(tx, &workflow, now)?;
        }
        self.record_saved(tx, id, &workflow)?;
        Ok(saved(workflow))
    }

    /// Enables a workflow that could run, or resumes a paused one.
    pub(crate) fn enable_workflow(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        actor: Actor,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        let mut workflow = store::require(tx, workflow_id)?;
        not_archived(&workflow)?;
        if workflow.definition.attached.is_some() {
            return Err(CoreError::invalid(
                "Review this version of the workflow, then turn it on.",
            ));
        }
        if workflow.state == WorkflowState::Enabled {
            return Ok(saved(workflow));
        }
        if super::control::expired(&workflow, self.now()) {
            return Err(CoreError::invalid(
                "This workflow reached its overall deadline.",
            ));
        }
        if workflow.state == WorkflowState::Draft {
            workflow.started_at = None;
        }
        runnable(tx, &workflow.definition)?;
        crate::policy::require_workflow_enable_access(tx, id, actor, &workflow)?;
        super::person::require(tx, id, "turn this workflow on")?;
        super::runs::reset(tx, &workflow, self.now())?;
        let _rows = tx.execute(
            "UPDATE workflows SET enabled_at = ?2 WHERE id = ?1",
            rusqlite::params![workflow_id, self.now()],
        )?;
        self.change_workflow_state(tx, id, workflow, WorkflowState::Enabled)
    }

    pub(crate) fn pause_workflow(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let workflow = store::require(tx, workflow_id)?;
            if workflow.definition.attached.is_some() {
                return Err(CoreError::invalid("Stream workflows can't be paused."));
            }
            if workflow.state != WorkflowState::Enabled {
                return Err(CoreError::invalid(
                    "Only an enabled workflow can be paused.",
                ));
            }
            self.change_workflow_state(tx, id, workflow, WorkflowState::Paused)
        })
    }

    /// Stops the workflow for good, keeping its definition.
    pub(crate) fn archive_workflow(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        let workflow = store::require(tx, workflow_id)?;
        super::control::cancel_parked(tx, workflow_id, id, self.now())?;
        if workflow.state == WorkflowState::Archived {
            return Ok(saved(workflow));
        }
        if workflow.definition.attached.is_some() {
            let default_repos = super::attached_view::default_repositories(tx, workflow_id)?;
            if !default_repos.is_empty() {
                return Err(CoreError::invalid(format!(
                    "Change the default workflow for {} before archiving this workflow.",
                    default_repos.join(", "),
                )));
            }
            let active = super::attached_view::active_streams(tx, workflow_id)?;
            if active > 0 {
                return Err(CoreError::invalid(if active == 1 {
                    "Switch or finish 1 active stream using this workflow before archiving it."
                        .to_owned()
                } else {
                    format!(
                        "Switch or finish {active} active streams using this workflow before archiving it."
                    )
                }));
            }
            let sources = super::attached_view::handoff_sources(tx, workflow_id)?;
            if !sources.is_empty() {
                return Err(CoreError::invalid(format!(
                    "Change the handoff in {} before archiving this workflow.",
                    sources.join(", "),
                )));
            }
            super::person::require(tx, id, "archive this stream workflow")?;
        }
        self.change_workflow_state(tx, id, workflow, WorkflowState::Archived)
    }
}
