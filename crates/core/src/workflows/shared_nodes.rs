//! Nodes that several workflows can use. A workflow only stores which one a
//! step uses and what it overrides. The node's current settings are filled in
//! when the workflow loads, and when a step in a stream starts.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension as _, Row, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{NodeBody, Workflow, WorkflowDefinition, WorkflowNode, WorkflowState, store};
use crate::actions::{ActionOutcome, Actor};
use crate::db;
use crate::error::CoreError;
use crate::ids::{ActionId, SharedNodeId, TaskDefinitionId, WorkflowId};
use crate::prompts::{AgentTaskKind, PromptSettings};
use crate::service::{Core, MAX_TITLE_CHARS};
use crate::sessions::{ExecutionPolicy, SessionProvider};
use crate::time::Timestamp;

/// What a workflow can change about a shared node. Anything else needs a
/// workflow-only copy, so a node means the same thing everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum NodeSetting {
    Agent,
    Model,
    Effort,
    Approval,
}

/// A step's link to its shared node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedUse {
    pub node_id: SharedNodeId,
    /// The node's revision when the workflow was loaded.
    pub revision: u32,
    /// Settings that don't follow the node here.
    pub overrides: Vec<NodeSetting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedNodeSettings {
    pub name: String,
    pub purpose: Option<AgentTaskKind>,
    pub provider: Option<SessionProvider>,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub approval_level: Option<crate::sessions::ApprovalLevel>,
    pub instructions: String,
    pub prompt: Option<PromptSettings>,
    pub task_definition_id: Option<TaskDefinitionId>,
    pub execution_policy: ExecutionPolicy,
    pub result_schema: Option<String>,
    pub outputs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedNode {
    pub id: SharedNodeId,
    pub revision: u32,
    pub settings: SharedNodeSettings,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub archived_at: Option<Timestamp>,
}

/// A workflow that uses a node, and what it overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedNodeUse {
    pub workflow_id: WorkflowId,
    pub workflow_name: String,
    pub step_id: String,
    pub state: WorkflowState,
    pub overrides: Vec<NodeSetting>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedNodeView {
    pub node: SharedNode,
    pub used_by: Vec<SharedNodeUse>,
}

const COLUMNS: &str = "id, revision, settings_json, created_at, updated_at, archived_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<SharedNode> {
    Ok(SharedNode {
        id: row.get(0)?,
        revision: row.get(1)?,
        settings: db::json_column(row, 2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        archived_at: row.get(5)?,
    })
}

fn all(conn: &Connection) -> Result<Vec<SharedNode>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM shared_nodes ORDER BY created_at, id"
    ))?;
    Ok(statement
        .query_map([], from_row)?
        .collect::<Result<_, _>>()?)
}

pub(crate) fn load(conn: &Connection, id: SharedNodeId) -> Result<Option<SharedNode>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM shared_nodes WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()?)
}

/// Fills in a step's settings from its shared node, except what it overrides.
pub(crate) fn fill(node: &mut WorkflowNode, shared: &SharedNode) {
    let Some(link) = &mut node.shared else {
        return;
    };
    link.revision = shared.revision;
    let settings = &shared.settings;
    let NodeBody::AgentTask {
        prompt,
        task_definition_id,
        purpose,
        instructions,
        provider,
        execution_policy,
        approval_level,
        model,
        effort,
        result_schema,
        outputs,
        ..
    } = &mut node.body
    else {
        return;
    };
    node.label.clone_from(&settings.name);
    prompt.clone_from(&settings.prompt);
    *task_definition_id = settings.task_definition_id;
    *purpose = settings.purpose;
    instructions.clone_from(&settings.instructions);
    execution_policy.clone_from(&settings.execution_policy);
    result_schema.clone_from(&settings.result_schema);
    outputs.clone_from(&settings.outputs);
    let own = |setting| link.overrides.contains(&setting);
    if !own(NodeSetting::Agent) {
        *provider = settings.provider;
    }
    // Model, effort, and approval level belong to one explicit agent, so
    // another agent — or Default agent (None) — uses its own default.
    let same_explicit_agent = provider.is_some() && *provider == settings.provider;
    if !own(NodeSetting::Model) {
        *model = settings.model.clone().filter(|_| same_explicit_agent);
    }
    if !own(NodeSetting::Effort) {
        *effort = settings.effort.clone().filter(|_| same_explicit_agent);
    }
    if !own(NodeSetting::Approval) {
        *approval_level = settings.approval_level.filter(|_| same_explicit_agent);
    }
}

/// Fills in every linked step. One whose node is gone keeps what it last had.
pub(super) fn fill_all<'a>(
    conn: &Connection,
    definitions: impl IntoIterator<Item = &'a mut WorkflowDefinition>,
) -> Result<(), CoreError> {
    let nodes: HashMap<_, _> = all(conn)?.into_iter().map(|node| (node.id, node)).collect();
    for step in definitions
        .into_iter()
        .flat_map(WorkflowDefinition::all_nodes_mut)
    {
        let shared = step
            .shared
            .as_ref()
            .and_then(|link| nodes.get(&link.node_id));
        if let Some(shared) = shared {
            fill(step, shared);
        }
    }
    Ok(())
}

/// Checks a definition about to be saved. A changed agent, model or effort
/// becomes an override. Any other change to a linked step is refused, since
/// the shared node would undo it.
pub(super) fn check_links(
    conn: &Connection,
    definition: &mut WorkflowDefinition,
) -> Result<(), CoreError> {
    for step in definition.all_nodes_mut() {
        let Some(link) = step.shared.clone() else {
            continue;
        };
        let shared = load(conn, link.node_id)?
            .ok_or_else(|| CoreError::not_found("Shared node", &link.node_id))?;
        if shared.archived_at.is_some() {
            return Err(CoreError::invalid(format!(
                "“{}” is archived and cannot be used.",
                shared.settings.name
            )));
        }
        if link.revision != shared.revision {
            return Err(CoreError::invalid(format!(
                "“{}” changed since you opened this workflow. Reload it, then try again.",
                shared.settings.name
            )));
        }
        let mut filled = step.clone();
        fill(&mut filled, &shared);
        let (
            NodeBody::AgentTask {
                provider,
                model,
                effort,
                approval_level,
                ..
            },
            NodeBody::AgentTask {
                provider: shared_provider,
                model: shared_model,
                effort: shared_effort,
                approval_level: shared_approval_level,
                ..
            },
        ) = (&step.body, &mut filled.body)
        else {
            return Err(CoreError::invalid("Only an agent step can be shared."));
        };
        let mut overrides = link.overrides;
        let same_agent = provider == shared_provider;
        for (setting, changed) in [
            (NodeSetting::Agent, !same_agent),
            // Changing only the agent leaves the node's own model, effort, and
            // approval level in an editor, or clears them to None. Nobody chose
            // those for the new agent unless they picked a different value.
            (
                NodeSetting::Model,
                agent_setting_changed(
                    same_agent,
                    model.as_ref(),
                    shared_model.as_ref(),
                    shared.settings.model.as_ref(),
                ),
            ),
            (
                NodeSetting::Effort,
                agent_setting_changed(
                    same_agent,
                    effort.as_ref(),
                    shared_effort.as_ref(),
                    shared.settings.effort.as_ref(),
                ),
            ),
            (
                NodeSetting::Approval,
                agent_setting_changed(
                    same_agent,
                    approval_level.as_ref(),
                    shared_approval_level.as_ref(),
                    shared.settings.approval_level.as_ref(),
                ),
            ),
        ] {
            if changed && !overrides.contains(&setting) {
                overrides.push(setting);
            }
        }
        *shared_provider = *provider;
        shared_model.clone_from(model);
        shared_effort.clone_from(effort);
        *shared_approval_level = *approval_level;
        if filled != *step {
            return Err(CoreError::invalid(format!(
                "“{}” is shared. Edit it in Nodes, or make a workflow-only copy.",
                shared.settings.name
            )));
        }
        step.shared = Some(SharedUse { overrides, ..link });
        fill(step, &shared);
    }
    Ok(())
}

fn agent_setting_changed<T: PartialEq>(
    same_agent: bool,
    value: Option<&T>,
    filled_value: Option<&T>,
    shared_value: Option<&T>,
) -> bool {
    if same_agent {
        value != filled_value
    } else {
        value.is_some() && value != shared_value
    }
}

fn check_settings(conn: &Connection, settings: &mut SharedNodeSettings) -> Result<(), CoreError> {
    settings.name = settings.name.trim().to_owned();
    if settings.name.is_empty() {
        return Err(CoreError::invalid("A node needs a name."));
    }
    if settings.name.chars().count() > MAX_TITLE_CHARS {
        return Err(CoreError::invalid(format!(
            "Names are limited to {MAX_TITLE_CHARS} characters."
        )));
    }
    if settings.instructions.trim().is_empty() && settings.task_definition_id.is_none() {
        return Err(CoreError::invalid("A node needs instructions."));
    }
    let default_agent = crate::settings::default_agent(conn)?;
    super::actions::check_agent_settings(
        &super::actions::AgentSettings {
            label: None,
            provider: settings.provider,
            model: settings.model.as_deref(),
            effort: settings.effort.as_deref(),
            approval_level: settings.approval_level,
            execution_policy: &settings.execution_policy,
            result_schema: settings.result_schema.as_deref(),
            fallback_schema: None,
            outputs: &settings.outputs,
            // A task's own schema is checked with each workflow that uses the node.
            check_schema_and_outputs: settings.result_schema.is_some()
                || settings.task_definition_id.is_none(),
            continues_session: false,
        },
        default_agent,
    )
}

fn update_uses(
    conn: &Connection,
    node_id: SharedNodeId,
    now: Timestamp,
) -> Result<Vec<Workflow>, CoreError> {
    let mut updated = Vec::new();
    for mut workflow in store::all(conn)? {
        if !workflow.definition.all_nodes().any(|step| {
            step.shared
                .as_ref()
                .is_some_and(|link| link.node_id == node_id)
        }) {
            continue;
        }
        if workflow.definition.attached.is_some() {
            // A shared-node edit cannot turn on a legacy workflow draft.
            let publish = workflow.state == WorkflowState::Enabled
                && super::attached_view::approved_revision(conn, workflow.definition.id)?
                    == Some(workflow.revision);
            if publish {
                super::actions::runnable(conn, &workflow.definition).map_err(|error| {
                    CoreError::invalid(format!(
                        "Make a workflow-only copy of this step in “{}” before saving the shared node. {error}",
                        workflow.definition.name
                    ))
                })?;
            }
            workflow.revision = workflow.revision.saturating_add(1);
            workflow.updated_at = now;
            store::update(conn, &workflow)?;
            if publish {
                super::attached::save_approval(conn, &workflow, now)?;
            }
            updated.push(workflow);
        } else if workflow.state == WorkflowState::Enabled {
            super::actions::runnable(conn, &workflow.definition).map_err(|error| {
                CoreError::invalid(format!(
                    "“{}” uses this node and couldn't run with it. Pause that workflow to save this. {error}",
                    workflow.definition.name
                ))
            })?;
        }
    }
    Ok(updated)
}

pub(super) fn uses_of(workflows: &[Workflow], node_id: SharedNodeId) -> Vec<SharedNodeUse> {
    workflows
        .iter()
        .flat_map(|workflow| {
            workflow.definition.all_nodes().filter_map(|step| {
                step.shared
                    .as_ref()
                    .filter(|link| link.node_id == node_id)
                    .map(|link| SharedNodeUse {
                        workflow_id: workflow.definition.id,
                        workflow_name: workflow.definition.name.clone(),
                        step_id: step.id.clone(),
                        state: workflow.state,
                        overrides: link.overrides.clone(),
                    })
            })
        })
        .collect()
}

pub(super) fn affects_full_access(
    conn: &Connection,
    workflows: &[Workflow],
    node_id: SharedNodeId,
    proposed: &SharedNode,
) -> Result<bool, CoreError> {
    let linked = |step: &WorkflowNode| {
        step.shared
            .as_ref()
            .is_some_and(|link| link.node_id == node_id)
    };
    for workflow in workflows {
        let current = &workflow.definition;
        if !current.all_nodes().any(linked) {
            continue;
        }
        let mut next = current.clone();
        for step in next.all_nodes_mut().filter(|step| linked(step)) {
            fill(step, proposed);
        }
        if current.uses_full_access(conn)? || next.uses_full_access(conn)? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Core {
    /// Every non-archived shared node once, with the workflows that use it.
    pub fn shared_nodes(&self) -> Result<Vec<SharedNodeView>, CoreError> {
        let conn = self.lock()?;
        let workflows = store::all(&conn)?;
        Ok(all(&conn)?
            .into_iter()
            .filter(|node| node.archived_at.is_none())
            .map(|node| {
                let used_by = uses_of(&workflows, node.id);
                SharedNodeView { node, used_by }
            })
            .collect())
    }

    /// Inspects a single shared node (including archived ones) and its referencing workflows.
    pub fn shared_node(&self, node_id: SharedNodeId) -> Result<SharedNodeView, CoreError> {
        let conn = self.lock()?;
        let node =
            load(&conn, node_id)?.ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
        let workflows = store::all(&conn)?;
        let used_by = uses_of(&workflows, node.id);
        Ok(SharedNodeView { node, used_by })
    }

    /// Previews the impact of editing a shared node without writing anything.
    pub(crate) fn preview_shared_node_edit(
        &self,
        node_id: SharedNodeId,
        expected_revision: u32,
        mut settings: SharedNodeSettings,
    ) -> Result<serde_json::Value, CoreError> {
        let conn = self.lock()?;
        check_settings(&conn, &mut settings)?;
        let node =
            load(&conn, node_id)?.ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
        if node.archived_at.is_some() {
            return Err(CoreError::invalid(
                "Archived shared nodes cannot be edited.",
            ));
        }
        if expected_revision != node.revision {
            return Err(CoreError::invalid(
                "This node changed since you opened it. Reload it, then try again.",
            ));
        }
        let workflows = store::all(&conn)?;
        let used_by = uses_of(&workflows, node.id);
        let proposed = SharedNode {
            revision: node.revision.saturating_add(1),
            settings: settings.clone(),
            ..node.clone()
        };
        let uses_full_access = affects_full_access(&conn, &workflows, node.id, &proposed)?;
        let requires_approval = uses_full_access
            || used_by
                .iter()
                .any(|usage| usage.state == WorkflowState::Enabled);
        let diff = super::person::changes(
            &serde_json::to_value(&node.settings)?,
            &serde_json::to_value(&settings)?,
        );
        Ok(serde_json::json!({
            "dryRun": true,
            "nodeId": node.id,
            "currentRevision": node.revision,
            "nextRevision": node.revision.saturating_add(1),
            "requiresApproval": requires_approval,
            "usesFullAccess": uses_full_access,
            "changes": diff,
            "affectedWorkflows": used_by,
        }))
    }

    /// Creates a shared node, or changes it everywhere it's used. Steps that
    /// are already running keep what they started with.
    pub(crate) fn save_shared_node(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        actor: Actor,
        node_id: Option<SharedNodeId>,
        expected_revision: Option<u32>,
        mut settings: SharedNodeSettings,
    ) -> Result<ActionOutcome, CoreError> {
        check_settings(tx, &mut settings)?;
        let now = self.now();
        let node = match node_id {
            None => SharedNode {
                id: SharedNodeId::generate(),
                revision: 1,
                settings,
                created_at: now,
                updated_at: now,
                archived_at: None,
            },
            Some(node_id) => {
                let node = load(tx, node_id)?
                    .ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
                if node.archived_at.is_some() {
                    return Err(CoreError::invalid(
                        "Archived shared nodes cannot be edited.",
                    ));
                }
                if expected_revision != Some(node.revision) {
                    return Err(CoreError::invalid(
                        "This node changed since you opened it. Reload it, then try again.",
                    ));
                }
                let proposed = SharedNode {
                    revision: node.revision.saturating_add(1),
                    settings,
                    updated_at: now,
                    ..node
                };
                let mut used_by_enabled = false;
                for workflow in store::all(tx)? {
                    let current = workflow.definition;
                    let linked = |step: &WorkflowNode| {
                        step.shared
                            .as_ref()
                            .is_some_and(|link| link.node_id == node_id)
                    };
                    if !current.all_nodes().any(linked) {
                        continue;
                    }
                    used_by_enabled |= workflow.state == WorkflowState::Enabled;
                    if actor != Actor::Human {
                        let mut next = current.clone();
                        for step in next.all_nodes_mut().filter(|step| linked(step)) {
                            fill(step, &proposed);
                        }
                        crate::policy::require_workflow_edit_access(
                            tx, id, actor, &current, &next,
                        )?;
                    }
                }
                if used_by_enabled {
                    super::person::require(
                        tx,
                        id,
                        "edit a shared node used by an enabled workflow",
                    )?;
                }
                proposed
            }
        };
        let _rows = tx.execute(
            "INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at, archived_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET revision = excluded.revision,
                settings_json = excluded.settings_json, updated_at = excluded.updated_at,
                archived_at = excluded.archived_at",
            params![
                node.id,
                node.revision,
                serde_json::to_string(&node.settings)?,
                node.created_at,
                node.updated_at,
                node.archived_at,
            ],
        )?;
        let updated_workflows = update_uses(tx, node.id, now)?;
        Ok(ActionOutcome::SharedNodeSaved {
            node: Box::new(node),
            updated_workflows,
        })
    }

    /// Archives an unused shared node permanently.
    pub(crate) fn archive_shared_node(
        &self,
        id: ActionId,
        node_id: SharedNodeId,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        self.commit(id, |tx| {
            let node = load(tx, node_id)?
                .ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
            if node.archived_at.is_some() {
                return Err(CoreError::invalid("This shared node is already archived."));
            }
            let workflows = store::all(tx)?;
            if uses_of(&workflows, node_id)
                .iter()
                .any(|usage| usage.state != WorkflowState::Archived)
            {
                return Err(CoreError::invalid(
                    "This shared node is still used by an unarchived workflow. Unlink or archive those workflows first.",
                ));
            }
            let archived = SharedNode {
                updated_at: now,
                archived_at: Some(now),
                ..node
            };
            let _rows = tx.execute(
                "UPDATE shared_nodes SET archived_at = ?2, updated_at = ?3 WHERE id = ?1",
                params![archived.id, archived.archived_at, archived.updated_at],
            )?;
            Ok(ActionOutcome::SharedNodeArchived {
                node: Box::new(archived),
            })
        })
    }
}
