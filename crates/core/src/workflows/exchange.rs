//! Portable YAML export and import for workflows.
//!
//! Exporting resolves shared nodes into their steps and strips machine-local
//! references (workflow ID, repository IDs, local streams, webhook trigger IDs,
//! legacy task definitions, and specific workflow handoffs) so the resulting
//! YAML can be shared with teammates as a self-contained file.
//!
//! Importing parses that YAML and creates a new draft workflow with a fresh ID.

use serde::{Deserialize, Serialize};

use super::{
    AttachedWorkflow, NodeBody, WaitUntil, WorkflowDefinition, WorkflowEdge, WorkflowFailurePolicy,
    WorkflowHandoff, WorkflowNode, WorkflowTarget, WorkflowTriggerSource, actions,
    memory_enabled_by_default, store,
};
use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{ActionId, WorkflowId};
use crate::prompts::PromptSettings;
use crate::service::Core;
use crate::tasks::TaskDefinition;

/// Current portable workflow YAML format version.
const EXPORT_VERSION: u32 = 1;

/// Maximum size of an exported or imported workflow YAML document (1 MiB).
const MAX_WORKFLOW_YAML_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkflowExport {
    version: u32,
    name: String,
    target: WorkflowTarget,
    #[serde(default)]
    failure_policy: WorkflowFailurePolicy,
    #[serde(default = "memory_enabled_by_default")]
    memory_enabled: bool,
    #[serde(default)]
    requires_review: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    overall_duration_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attached: Option<AttachedWorkflow>,
    #[serde(default)]
    nodes: Vec<WorkflowNode>,
    #[serde(default)]
    edges: Vec<WorkflowEdge>,
}

/// Strips machine-local references so a workflow is self-contained and safe to
/// share across machines.
///
/// Assumes `shared_nodes::fill_all` has already run on `definition` when
/// exporting from the database, so clearing `node.shared` embeds each shared
/// node's resolved settings directly into the step.
fn sanitize_for_portability(definition: &mut WorkflowDefinition, tasks: &[TaskDefinition]) {
    definition.repository_ids.clear();
    if matches!(definition.target, WorkflowTarget::Stream { .. }) {
        definition.target = WorkflowTarget::NewStream;
    }
    for node in definition.all_nodes_mut() {
        node.shared = None;
        match &mut node.body {
            NodeBody::AgentTask {
                prompt,
                task_definition_id,
                instructions,
                execution_policy,
                result_schema,
                ..
            } => {
                if let Some(task_id) = task_definition_id.take()
                    && let Some(task) = tasks.iter().find(|candidate| candidate.id == task_id)
                {
                    if instructions.trim().is_empty() {
                        instructions.clone_from(&task.template);
                    }
                    if prompt.is_none() {
                        execution_policy.clone_from(&task.execution_policy);
                        *prompt = Some(PromptSettings {
                            context: None,
                            plain_text: task.plain_text,
                            parameters: task.parameters.clone(),
                            result_schema: task.result_schema.clone(),
                        });
                    }
                    if result_schema.is_none() {
                        *result_schema = task.result_schema.as_ref().map(ToString::to_string);
                    }
                }
            }
            NodeBody::Trigger {
                source: WorkflowTriggerSource::Webhook { trigger_id },
                ..
            }
            | NodeBody::Wait {
                until: WaitUntil::Webhook { trigger_id },
            } => {
                *trigger_id = None;
            }
            NodeBody::End { handoff, .. } => {
                if matches!(handoff, Some(WorkflowHandoff::Workflow { .. })) {
                    *handoff = None;
                }
            }
            NodeBody::Trigger { .. }
            | NodeBody::DirectAction { .. }
            | NodeBody::Wait { .. }
            | NodeBody::Branch { .. }
            | NodeBody::HumanReview { .. }
            | NodeBody::Planning
            | NodeBody::Check { .. }
            | NodeBody::YourTurn { .. } => {}
        }
    }
}

impl Core {
    /// Serializes a saved workflow as a portable YAML document.
    pub fn export_workflow(&self, workflow_id: WorkflowId) -> Result<String, CoreError> {
        let conn = self.lock()?;
        // `store::require` fills in every linked shared node's current settings.
        let mut definition = store::require(&conn, workflow_id)?.definition;
        let tasks = crate::tasks::load_definitions(&conn)?;
        sanitize_for_portability(&mut definition, &tasks);

        let export = WorkflowExport {
            version: EXPORT_VERSION,
            name: definition.name,
            target: definition.target,
            failure_policy: definition.failure_policy,
            memory_enabled: definition.memory_enabled,
            requires_review: definition.requires_review,
            overall_duration_minutes: definition.overall_duration_minutes,
            attached: definition.attached,
            nodes: definition.nodes,
            edges: definition.edges,
        };
        let yaml = serde_yaml_ng::to_string(&export).map_err(|error| {
            CoreError::invalid(format!("Could not export workflow YAML: {error}"))
        })?;
        if yaml.len() > MAX_WORKFLOW_YAML_BYTES {
            return Err(CoreError::invalid("Workflow YAML is too large to export."));
        }
        Ok(yaml)
    }

    /// Parses a portable workflow YAML document and saves it as a new draft.
    pub(crate) fn import_workflow(
        &self,
        id: ActionId,
        yaml: &str,
    ) -> Result<ActionOutcome, CoreError> {
        if yaml.trim().is_empty() {
            return Err(CoreError::invalid(
                "Paste or choose workflow YAML to import.",
            ));
        }
        if yaml.len() > MAX_WORKFLOW_YAML_BYTES {
            return Err(CoreError::invalid("Workflow YAML is too large to import."));
        }
        let export: WorkflowExport = serde_yaml_ng::from_str(yaml)
            .map_err(|error| CoreError::invalid(format!("Invalid workflow YAML: {error}")))?;
        if export.version != EXPORT_VERSION {
            return Err(CoreError::invalid(format!(
                "Unsupported workflow export version {}.",
                export.version
            )));
        }
        let mut definition = WorkflowDefinition {
            id: WorkflowId::generate(),
            name: export.name,
            repository_ids: Vec::new(),
            target: export.target,
            failure_policy: export.failure_policy,
            memory_enabled: export.memory_enabled,
            requires_review: export.requires_review,
            overall_duration_minutes: export.overall_duration_minutes,
            attached: export.attached,
            nodes: export.nodes,
            edges: export.edges,
        };
        sanitize_for_portability(&mut definition, &[]);
        let definition = actions::well_formed(&definition)?;
        self.commit(id, |tx| self.insert_workflow_draft(tx, id, definition))
    }
}
