//! Workflow and trigger configuration without source credentials.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Action, Actor};
use crate::error::CoreError;
use crate::ids::{RepositoryId, SharedNodeId, StreamId, TriggerId, TriggerSourceId, WorkflowId};
use crate::service::Core;
use crate::triggers::TriggerDefinition;
use crate::triggers::sources::{SourceDefinition, TriggerSourceInput};
use crate::workflows::{
    NodeBody, NodeSetting, SharedNodeSettings, SharedUse, WorkflowDefinition, shared_nodes,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourceInput {
    definition: SourceDefinition,
    #[serde(default)]
    include_existing: bool,
}

impl From<SourceInput> for TriggerSourceInput {
    fn from(input: SourceInput) -> Self {
        Self {
            definition: input.definition,
            secret: None,
            include_existing: input.include_existing,
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ListWorkflowTargets {},
    ListStreamWorkflows {},
    ListWorkflows {},
    GetWorkflow {
        workflow_id: WorkflowId,
    },
    CreateWorkflow {
        repository_id: Option<RepositoryId>,
        time_zone: String,
    },
    EditWorkflow {
        expected_revision: u32,
        definition: WorkflowDefinition,
    },
    EnableWorkflow {
        workflow_id: WorkflowId,
    },
    PauseWorkflow {
        workflow_id: WorkflowId,
    },
    ArchiveWorkflow {
        workflow_id: WorkflowId,
    },
    ListSharedNodes {},
    GetSharedNode {
        node_id: SharedNodeId,
    },
    CreateSharedNode {
        settings: SharedNodeSettings,
    },
    EditSharedNode {
        node_id: SharedNodeId,
        expected_revision: u32,
        settings: SharedNodeSettings,
        #[serde(default)]
        dry_run: bool,
    },
    ArchiveSharedNode {
        node_id: SharedNodeId,
    },
    LinkWorkflowStepToSharedNode {
        workflow_id: WorkflowId,
        expected_revision: u32,
        step_id: String,
        shared_node_id: SharedNodeId,
        #[serde(default)]
        preserve_overrides: Vec<NodeSetting>,
    },
    ListTriggers {},
    GetTrigger {
        trigger_id: TriggerId,
    },
    ListTriggerDeliveries {
        trigger_id: TriggerId,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    CreateTrigger {
        definition: TriggerDefinition,
        source: SourceInput,
    },
    EditTrigger {
        trigger_id: TriggerId,
        definition: TriggerDefinition,
    },
    DeleteTrigger {
        trigger_id: TriggerId,
    },
    SaveTriggerSource {
        trigger_id: TriggerId,
        source_id: Option<TriggerSourceId>,
        source: SourceInput,
    },
    EnableTriggerSource {
        source_id: TriggerSourceId,
    },
    PauseTriggerSource {
        source_id: TriggerSourceId,
    },
    DeleteTriggerSource {
        source_id: TriggerSourceId,
    },
}

const fn default_limit() -> u32 {
    20
}

#[expect(
    clippy::too_many_lines,
    reason = "one exhaustive dispatch covers every configuration MCP tool"
)]
pub(crate) fn call(
    core: &Core,
    actor: Actor,
    root_id: StreamId,
    scope: super::SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    let action = match request {
        Request::ListWorkflowTargets {} => {
            let mut streams = core.list_streams()?;
            if !scope.cross_stream_reads {
                let allowed = super::streams::stream_tree_ids(&streams, root_id);
                streams.retain(|summary| allowed.contains(&summary.stream.id));
            }
            return Ok(json!({"repositories": core.list_repositories()?, "streams": streams}));
        }
        Request::ListStreamWorkflows {} => {
            return Ok(serde_json::to_value(core.attached_workflows()?)?);
        }
        Request::ListWorkflows {} => {
            let mut workflows = core.list_workflows()?;
            // History stays behind get_workflow, one workflow at a time.
            for workflow in &mut workflows {
                workflow.runs.clear();
            }
            return Ok(serde_json::to_value(workflows)?);
        }
        Request::GetWorkflow { workflow_id } => {
            return get_workflow(core, root_id, scope, workflow_id);
        }
        Request::CreateWorkflow {
            repository_id,
            time_zone,
        } => Action::CreateWorkflow {
            repository_id,
            time_zone,
        },
        Request::EditWorkflow {
            expected_revision,
            definition,
        } => Action::EditWorkflow {
            expected_revision,
            definition,
        },
        Request::EnableWorkflow { workflow_id } => Action::EnableWorkflow { workflow_id },
        Request::PauseWorkflow { workflow_id } => Action::PauseWorkflow { workflow_id },
        Request::ArchiveWorkflow { workflow_id } => Action::ArchiveWorkflow { workflow_id },
        Request::ListSharedNodes {} => return Ok(serde_json::to_value(core.shared_nodes()?)?),
        Request::GetSharedNode { node_id } => {
            return Ok(serde_json::to_value(core.shared_node(node_id)?)?);
        }
        Request::CreateSharedNode { settings } => Action::SaveSharedNode {
            node_id: None,
            expected_revision: None,
            settings,
        },
        Request::EditSharedNode {
            node_id,
            expected_revision,
            settings,
            dry_run,
        } => {
            if dry_run {
                return core.preview_shared_node_edit(node_id, expected_revision, settings);
            }
            Action::SaveSharedNode {
                node_id: Some(node_id),
                expected_revision: Some(expected_revision),
                settings,
            }
        }
        Request::ArchiveSharedNode { node_id } => Action::ArchiveSharedNode { node_id },
        Request::LinkWorkflowStepToSharedNode {
            workflow_id,
            expected_revision,
            step_id,
            shared_node_id,
            preserve_overrides,
        } => link_workflow_step_to_shared_node(
            core,
            workflow_id,
            expected_revision,
            &step_id,
            shared_node_id,
            preserve_overrides,
        )?,
        Request::ListTriggers {} => return Ok(serde_json::to_value(core.list_triggers()?)?),
        Request::GetTrigger { trigger_id } => {
            let trigger = core
                .list_triggers()?
                .into_iter()
                .find(|summary| summary.trigger.id == trigger_id)
                .ok_or_else(|| CoreError::not_found("Trigger", &trigger_id))?;
            return Ok(serde_json::to_value(trigger)?);
        }
        Request::ListTriggerDeliveries { trigger_id, limit } => {
            return Ok(serde_json::to_value(
                core.trigger_deliveries(trigger_id, limit)?,
            )?);
        }
        Request::CreateTrigger { definition, source } => Action::CreateTrigger {
            definition,
            source: source.into(),
        },
        Request::EditTrigger {
            trigger_id,
            definition,
        } => Action::EditTrigger {
            trigger_id,
            definition,
        },
        Request::DeleteTrigger { trigger_id } => Action::DeleteTrigger { trigger_id },
        Request::SaveTriggerSource {
            trigger_id,
            source_id,
            source,
        } => Action::SaveTriggerSource {
            trigger_id,
            source_id,
            source: source.into(),
        },
        Request::EnableTriggerSource { source_id } => Action::EnableTriggerSource { source_id },
        Request::PauseTriggerSource { source_id } => Action::PauseTriggerSource { source_id },
        Request::DeleteTriggerSource { source_id } => Action::DeleteTriggerSource { source_id },
    };
    dispatch_action(core, actor, action)
}

fn link_workflow_step_to_shared_node(
    core: &Core,
    workflow_id: WorkflowId,
    expected_revision: u32,
    step_id: &str,
    shared_node_id: SharedNodeId,
    preserve_overrides: Vec<NodeSetting>,
) -> Result<Action, CoreError> {
    let mut definition = core.workflow(workflow_id)?.workflow.definition;
    let shared = core.shared_node(shared_node_id)?.node;
    if shared.archived_at.is_some() {
        return Err(CoreError::invalid(format!(
            "“{}” is archived and cannot be used.",
            shared.settings.name
        )));
    }
    let step = definition
        .all_nodes_mut()
        .find(|node| node.id == step_id)
        .ok_or_else(|| CoreError::not_found("Workflow step", &step_id))?;
    if !matches!(step.body, NodeBody::AgentTask { .. }) {
        return Err(CoreError::invalid(
            "Only an agent step can be linked to a shared node.",
        ));
    }
    let mut overrides = Vec::new();
    for setting in preserve_overrides {
        if !overrides.contains(&setting) {
            overrides.push(setting);
        }
    }
    step.shared = Some(SharedUse {
        node_id: shared_node_id,
        revision: shared.revision,
        overrides,
    });
    shared_nodes::fill(step, &shared);
    Ok(Action::EditWorkflow {
        expected_revision,
        definition,
    })
}

fn dispatch_action(core: &Core, actor: Actor, action: Action) -> Result<Value, CoreError> {
    if let Actor::Agent { session_id } = actor {
        match core.dispatch(actor, action.clone()) {
            Err(CoreError::WorkflowApprovalRequired(_)) => {
                let proposal = core.request_workflow_change(session_id, &action)?;
                let mut payload = json!({
                    "status": "approval_required",
                    "approvalId": proposal.approval_id,
                    "reason": proposal.reason,
                    "message": "This change has not been applied yet. Summarize the proposed changes and ask the person to approve the pending request in MergeTray.",
                });
                if let Some(summary) = proposal.summary
                    && let Value::Object(object) = &mut payload
                {
                    let _previous = object.insert("summary".to_owned(), Value::String(summary));
                }
                return Ok(payload);
            }
            result => return Ok(serde_json::to_value(result?)?),
        }
    }
    Ok(serde_json::to_value(core.dispatch(actor, action)?)?)
}

fn get_workflow(
    core: &Core,
    root_id: StreamId,
    scope: super::SessionToolScope,
    workflow_id: WorkflowId,
) -> Result<Value, CoreError> {
    let mut view = core.workflow(workflow_id)?;
    {
        let conn = core.lock()?;
        let mut visible_runs = Vec::with_capacity(view.runs.len());
        for run in view.runs {
            if super::workflow_runs::can_read_workflow_run(&conn, root_id, scope, &run)? {
                visible_runs.push(run);
            }
        }
        view.runs = visible_runs;
        let mut visible_memory = Vec::with_capacity(view.memory.len());
        for note in view.memory {
            let visible = match crate::workflows::runs::load(&conn, note.run_id) {
                Ok(run) => {
                    super::workflow_runs::can_read_workflow_run(&conn, root_id, scope, &run)?
                }
                Err(CoreError::NotFound { .. }) => false,
                Err(error) => return Err(error),
            };
            if visible {
                visible_memory.push(note);
            }
        }
        view.memory = visible_memory;
    }
    if !scope.workflow_configuration {
        for run in &mut view.runs {
            if matches!(
                run.triggering_event.as_ref().map(|event| &event.payload),
                Some(crate::events::EventPayload::ExternalEventReceived { .. })
            ) {
                run.triggering_event = None;
            }
        }
    }
    Ok(serde_json::to_value(view)?)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use crate::readiness::RuleId;

    fn person_started_rules(schema: &Value) -> Vec<String> {
        let sources = schema["$defs"]["WorkflowTriggerSource"]["oneOf"]
            .as_array()
            .expect("trigger sources");
        let person_started = sources
            .iter()
            .find(|source| source["properties"]["kind"]["const"] == "person_started")
            .expect("person_started source");
        person_started["properties"]["rule"]["enum"]
            .as_array()
            .expect("rule enum")
            .iter()
            .map(|rule| rule.as_str().expect("rule id").to_owned())
            .collect()
    }

    /// The `person_started` rule list is hand-written; the generated `RuleId`
    /// binding lists every variant, so a new rule can't be left out.
    #[test]
    fn person_started_rules_match_rule_ids() {
        let schema: Value =
            serde_json::from_str(include_str!("configuration.json")).expect("configuration.json");
        let listed = person_started_rules(&schema);
        let binding = include_str!("../../../../apps/desktop/src/bindings/RuleId.ts");
        let declared: Vec<String> = binding
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect();
        assert!(
            declared.iter().all(|rule| RuleId::parse(rule).is_some()),
            "RuleId.ts is out of date: run pnpm bindings"
        );
        assert_eq!(listed, declared);
    }
}
