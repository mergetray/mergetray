//! Agents can draft workflows, and make less happen. Only a person changes
//! what runs on its own. Each check is in the transaction that saves the
//! change, so turning a workflow on can't slip in between.

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Action, ActionOutcome, Actor};
use crate::db;
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, ApprovalId, SessionId, TriggerId};
use crate::service::Core;
use crate::sessions::store::{self as sessions, NewApproval, StoredApproval};
use crate::sessions::{ApprovalDecision, ApprovalKind, ApprovalStatus};
use crate::triggers::{self, sources};

use super::{
    NodeBody, SharedNode, SharedNodeSettings, SharedNodeUse, WorkflowDefinition, WorkflowNode,
    WorkflowState, store,
};

pub(crate) struct WorkflowChangeProposal {
    pub(crate) approval_id: ApprovalId,
    pub(crate) reason: String,
    pub(crate) summary: Option<String>,
}

/// Refuses an action an agent session took; a person's action is allowed.
pub(crate) fn require(conn: &Connection, id: ActionId, to: &'static str) -> Result<(), CoreError> {
    let by_agent: bool = conn.query_row(
        "SELECT actor_session_id IS NOT NULL FROM actions WHERE id = ?1",
        [id],
        |row| row.get(0),
    )?;
    if by_agent {
        return Err(CoreError::WorkflowApprovalRequired(to));
    }
    Ok(())
}

/// The same, for a change to what starts a workflow that's on.
pub(crate) fn require_for_trigger(
    conn: &Connection,
    id: ActionId,
    trigger_id: TriggerId,
) -> Result<(), CoreError> {
    let starts = store::all(conn)?.into_iter().any(|workflow| {
        workflow.state == WorkflowState::Enabled && workflow.definition.uses_trigger(trigger_id)
    });
    if starts {
        require(
            conn,
            id,
            "change this trigger, or pause the workflows that use it first",
        )?;
    }
    Ok(())
}

impl Core {
    pub(crate) fn request_workflow_change(
        &self,
        session_id: SessionId,
        action: &Action,
    ) -> Result<WorkflowChangeProposal, CoreError> {
        let (turn_id, change) = {
            let conn = self.lock()?;
            let session = sessions::require_session(&conn, session_id)?;
            let turn_id = session.current_turn_id.ok_or_else(|| {
                CoreError::invalid("Ask again in an active session to request approval.")
            })?;
            (turn_id, Change::describe(&conn, action)?)
        };
        let request_id = json!({"action": action, "before": change.before});
        let mut request = json!({
            "async": true,
            "reason": change.reason,
            "configuration": change.preview,
        });
        if let Some(command) = &change.command
            && let Value::Object(object) = &mut request
        {
            let _previous = object.insert("command".to_owned(), Value::String(command.clone()));
        }
        let approval_id = self
            .sessions
            .admit_approval(&NewApproval {
                id: ApprovalId::generate(),
                session_id,
                turn_id: &turn_id,
                kind: ApprovalKind::WorkflowChange,
                rpc_request_id: &request_id,
                connection_generation: 0,
                request: &request,
                created_at: self.now(),
            })?
            .ok_or_else(|| {
                CoreError::invalid("This turn ended before approval could be requested.")
            })?;
        Ok(WorkflowChangeProposal {
            approval_id,
            reason: change.reason,
            summary: change.command,
        })
    }

    pub(crate) fn resolve_workflow_change(
        &self,
        id: ActionId,
        stored: &StoredApproval,
        decision: ApprovalDecision,
    ) -> Result<ActionOutcome, CoreError> {
        let status = match decision {
            ApprovalDecision::Accept => ApprovalStatus::Accepted,
            ApprovalDecision::Decline => ApprovalStatus::Declined,
            ApprovalDecision::AcceptForSession => {
                return Err(CoreError::invalid("Approve this change individually."));
            }
        };
        let approval = &stored.approval;
        let preview_claim = if status == ApprovalStatus::Accepted {
            let proposal: Proposal = serde_json::from_value(stored.rpc_request_id.clone())?;
            if let Action::SavePreviewSetup { stream_id, .. } = &proposal.action {
                {
                    let conn = self.lock()?;
                    if !sessions::load_approval(&conn, approval.id)?
                        .is_some_and(|row| row.approval.status == ApprovalStatus::Pending)
                    {
                        return Err(CoreError::invalid(
                            "This request was already answered or has expired.",
                        ));
                    }
                    if Change::describe(&conn, &proposal.action)?.before != proposal.before {
                        return Err(CoreError::invalid(
                            "The configuration changed since this request. Decline it and ask the agent to try again.",
                        ));
                    }
                }
                let claim = self.claim_preview_operation(*stream_id, None)?;
                self.tear_down_preview(id, *stream_id, None)?;
                Some(claim)
            } else {
                None
            }
        } else {
            None
        };
        let outcome = self.commit(id, |tx| {
            if !sessions::resolve_approval(tx, approval.id, status, Some(decision), self.now())? {
                return Err(CoreError::invalid("This request was already answered or has expired."));
            }
            if status == ApprovalStatus::Accepted {
                let proposal: Proposal = serde_json::from_value(stored.rpc_request_id.clone())?;
                if Change::describe(tx, &proposal.action)?.before != proposal.before {
                    return Err(CoreError::invalid(
                        "The configuration changed since this request. Decline it and ask the agent to try again.",
                    ));
                }
                let _applied = self.execute(id, Actor::Human, proposal.action, Some(tx), None)?;
            }
            let mut session = sessions::require_session(tx, approval.session_id)?;
            db::insert_event(tx, &self.event(id, Some(session.stream_id), None,
                EventPayload::ApprovalResolved {
                    session_id: session.id,
                    approval_id: approval.id,
                    status,
                    kind: Some(ApprovalKind::WorkflowChange),
                },
            ))?;
            session.updated_at = self.now();
            sessions::settle_state(tx, &mut session)?;
            sessions::save_session_state(tx, &session)?;
            Ok(ActionOutcome::SessionUpdated {
                stream: db::require_stream(tx, session.stream_id)?,
                session: Box::new(session),
            })
        })?;
        drop(preview_claim);
        self.sessions.changed(approval.session_id);
        if status == ApprovalStatus::Accepted {
            self.runner_signal.notify();
        }
        Ok(outcome)
    }
}

#[derive(Deserialize)]
struct Proposal {
    action: Action,
    before: Value,
}

struct Change {
    reason: String,
    command: Option<String>,
    before: Value,
    preview: Value,
}

impl Change {
    #[expect(
        clippy::wildcard_enum_match_arm,
        reason = "This approval path handles only workflow, trigger, and preview configuration changes."
    )]
    fn describe(conn: &Connection, action: &Action) -> Result<Self, CoreError> {
        match action {
            Action::EnableWorkflow { workflow_id } => Self::enable_workflow(conn, *workflow_id),
            Action::EditWorkflow { definition, .. } => Self::edit_workflow(conn, definition),
            Action::ArchiveWorkflow { workflow_id } => {
                let workflow = store::require(conn, *workflow_id)?;
                Ok(Self {
                    reason: format!("Archive {}?", workflow.definition.name),
                    command: None,
                    before: json!(workflow),
                    preview: json!(workflow.definition),
                })
            }
            Action::SaveSharedNode {
                node_id: Some(node_id),
                settings,
                ..
            } => Self::shared_node(conn, *node_id, settings),
            Action::SavePreviewSetup { stream_id, setup } => {
                Self::preview_setup(conn, *stream_id, setup)
            }
            Action::EditTrigger {
                trigger_id,
                definition,
            } => {
                let trigger = triggers::store::require(conn, *trigger_id)?;
                Self::trigger(
                    conn,
                    *trigger_id,
                    "Edit the trigger",
                    &changes(&json!(trigger.definition), &json!(definition)),
                )
            }
            Action::SaveTriggerSource {
                trigger_id,
                source_id,
                source,
            } => {
                let (verb, preview) = if let Some(source_id) = source_id {
                    let current = sources::store::require(conn, *source_id)?;
                    if current.trigger_id != *trigger_id {
                        return Err(CoreError::invalid(
                            "This source belongs to another trigger.",
                        ));
                    }
                    (
                        "Edit a source for",
                        changes(&json!(current.definition), &json!(source.definition)),
                    )
                } else {
                    ("Add a source for", json!(source.definition))
                };
                Self::trigger(
                    conn,
                    *trigger_id,
                    verb,
                    &json!({
                        "source": preview,
                        "includeExisting": source.include_existing,
                    }),
                )
            }
            Action::EnableTriggerSource { source_id } => {
                let source = sources::store::require(conn, *source_id)?;
                Self::trigger(
                    conn,
                    source.trigger_id,
                    "Resume a source for",
                    &json!(source.definition),
                )
            }
            _ => Err(CoreError::invalid("This change cannot be approved here.")),
        }
    }

    fn enable_workflow(
        conn: &Connection,
        workflow_id: crate::ids::WorkflowId,
    ) -> Result<Self, CoreError> {
        let workflow = store::require(conn, workflow_id)?;
        let uses_full_access = workflow.definition.uses_full_access(conn)?;
        let verb = if workflow.state == WorkflowState::Paused {
            "Resume"
        } else {
            "Turn on"
        };
        let reason = if uses_full_access {
            format!("{verb} {} (uses Full access)?", workflow.definition.name)
        } else {
            format!("{verb} {}?", workflow.definition.name)
        };
        Ok(Self {
            reason,
            command: uses_full_access.then(|| "- Uses Full access".to_owned()),
            before: json!({"workflow": workflow, "usesFullAccess": uses_full_access}),
            preview: json!(workflow.definition),
        })
    }

    fn edit_workflow(
        conn: &Connection,
        definition: &WorkflowDefinition,
    ) -> Result<Self, CoreError> {
        let workflow = store::require(conn, definition.id)?;
        let uses_full_access =
            workflow.definition.uses_full_access(conn)? || definition.uses_full_access(conn)?;
        let reason = if uses_full_access {
            format!("Edit {} (uses Full access)?", workflow.definition.name)
        } else {
            format!("Edit {}?", workflow.definition.name)
        };
        Ok(Self {
            reason,
            command: summarize_workflow_edit(&workflow.definition, definition, uses_full_access),
            before: json!({"workflow": workflow, "usesFullAccess": uses_full_access}),
            preview: changes(&json!(workflow.definition), &json!(definition)),
        })
    }

    fn shared_node(
        conn: &Connection,
        node_id: crate::ids::SharedNodeId,
        settings: &SharedNodeSettings,
    ) -> Result<Self, CoreError> {
        let node = super::shared_nodes::load(conn, node_id)?
            .ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
        let workflows = store::all(conn)?;
        let affected = super::shared_nodes::uses_of(&workflows, node_id);
        let proposed = SharedNode {
            revision: node.revision.saturating_add(1),
            settings: settings.clone(),
            ..node.clone()
        };
        let uses_full_access =
            super::shared_nodes::affects_full_access(conn, &workflows, node_id, &proposed)?;
        let reason = if uses_full_access {
            format!(
                "Edit shared node {} (uses Full access)?",
                node.settings.name
            )
        } else {
            format!("Edit shared node {}?", node.settings.name)
        };
        Ok(Self {
            reason,
            command: summarize_shared_node_edit(
                &node.settings,
                settings,
                &affected,
                uses_full_access,
            ),
            before: json!({"node": node, "workflows": affected, "usesFullAccess": uses_full_access}),
            preview: json!({
                "change": changes(&json!(node.settings), &json!(settings)),
                "affectedWorkflows": affected,
                "usesFullAccess": uses_full_access,
            }),
        })
    }

    fn preview_setup(
        conn: &Connection,
        stream_id: crate::ids::StreamId,
        setup: &crate::previews::PreviewSetup,
    ) -> Result<Self, CoreError> {
        let stream = db::require_stream(conn, stream_id)?;
        let repository_id = stream
            .repository_id
            .ok_or_else(|| CoreError::invalid("This stream has no repository."))?;
        let repository = db::require_repository(conn, repository_id)?;
        let current = crate::previews::repository_servers(conn, repository.id)?;
        let listed = |servers: &[(String, String, String)]| -> Value {
            servers
                .iter()
                .map(|(name, command, teardown)| {
                    json!({"name": name, "command": command, "teardownCommand": teardown})
                })
                .collect()
        };
        let before_servers: Vec<_> = current
            .iter()
            .map(|server| {
                (
                    server.name.clone(),
                    server.command.clone(),
                    server.teardown_command.clone(),
                )
            })
            .collect();
        let before = json!({
            "repositoryId": repository.id,
            "servers": listed(&before_servers),
            "previewUnavailable": repository.preview_unavailable,
        });
        let proposed: Vec<(String, String, String)> = match setup {
            crate::previews::PreviewSetup::Command {
                command,
                teardown_command,
            } => {
                let name = match current.as_slice() {
                    [only] => only.name.clone(),
                    _ => "Preview".to_owned(),
                };
                vec![(
                    name,
                    command.trim().to_owned(),
                    teardown_command.trim().to_owned(),
                )]
            }
            crate::previews::PreviewSetup::Servers { servers } => servers
                .iter()
                .map(|server| {
                    (
                        server.name.trim().to_owned(),
                        server.command.trim().to_owned(),
                        server.teardown_command.trim().to_owned(),
                    )
                })
                .collect(),
            crate::previews::PreviewSetup::Unavailable { .. } => Vec::new(),
        };
        let (reason, command, preview) = match setup {
            crate::previews::PreviewSetup::Unavailable { reason } => (
                format!("Mark preview unavailable for {repository}?"),
                None,
                json!({
                    "repository": repository.to_string(),
                    "unavailableReason": reason.trim(),
                }),
            ),
            crate::previews::PreviewSetup::Command { .. }
            | crate::previews::PreviewSetup::Servers { .. } => {
                let shown = proposed
                    .iter()
                    .map(|(name, command, teardown)| {
                        if teardown.is_empty() {
                            format!("{name}:\n{command}")
                        } else {
                            format!("{name}:\n{command}\n\nTeardown:\n{teardown}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let reason = match proposed.as_slice() {
                    [_] => format!("Save the preview server for {repository}?"),
                    _ => format!("Save {} preview servers for {repository}?", proposed.len()),
                };
                (
                    reason,
                    Some(shown),
                    json!({
                        "repository": repository.to_string(),
                        "servers": listed(&proposed),
                        "previousServers": listed(&before_servers),
                    }),
                )
            }
        };
        Ok(Self {
            reason,
            command,
            before,
            preview,
        })
    }

    fn trigger(
        conn: &Connection,
        trigger_id: TriggerId,
        verb: &str,
        preview: &Value,
    ) -> Result<Self, CoreError> {
        let trigger = triggers::store::require(conn, trigger_id)?;
        let sources: Vec<_> = sources::store::for_trigger(conn, trigger_id)?
            .into_iter()
            .map(|source| {
                json!({
                    "id": source.id,
                    "definition": source.definition,
                    "enabled": source.enabled,
                    "updatedAt": source.updated_at,
                })
            })
            .collect();
        let workflows: Vec<_> = store::all(conn)?
            .into_iter()
            .filter(|workflow| {
                workflow.state == WorkflowState::Enabled
                    && workflow.definition.uses_trigger(trigger_id)
            })
            .map(|workflow| {
                json!({
                    "id": workflow.definition.id,
                    "name": workflow.definition.name,
                    "revision": workflow.revision,
                })
            })
            .collect();
        Ok(Self {
            reason: format!("{verb} {}?", trigger.definition.name),
            command: None,
            before: json!({"trigger": trigger, "sources": sources, "workflows": workflows}),
            preview: json!({"change": preview, "enabledWorkflows": workflows}),
        })
    }
}

pub(super) fn changes(before: &Value, after: &Value) -> Value {
    let mut changed = serde_json::Map::new();
    if let (Some(before), Some(after)) = (before.as_object(), after.as_object()) {
        for key in before.keys().chain(after.keys()) {
            if before.get(key) != after.get(key) {
                let _previous = changed.insert(
                    key.clone(),
                    json!({
                        "before": before.get(key),
                        "after": after.get(key),
                    }),
                );
            }
        }
    }
    Value::Object(changed)
}

fn summarize_workflow_edit(
    before: &WorkflowDefinition,
    after: &WorkflowDefinition,
    uses_full_access: bool,
) -> Option<String> {
    let mut lines = Vec::new();
    if before.name != after.name {
        lines.push(format!(
            "- Rename \"{}\" to \"{}\"",
            before.name, after.name
        ));
    }
    if before.repository_ids != after.repository_ids {
        lines.push("- Update repositories".to_owned());
    }
    if before.target != after.target {
        lines.push("- Update target".to_owned());
    }
    if before.failure_policy != after.failure_policy
        || before.memory_enabled != after.memory_enabled
        || before.requires_review != after.requires_review
        || before.overall_duration_minutes != after.overall_duration_minutes
    {
        lines.push("- Update workflow settings".to_owned());
    }
    summarize_flow_nodes(&mut lines, before, after);
    summarize_state_actions(&mut lines, before, after);
    if before.edges != after.edges {
        lines.push("- Update flow connections".to_owned());
    }
    if before.attached.as_ref().map(|a| &a.start) != after.attached.as_ref().map(|a| &a.start) {
        lines.push("- Update start step".to_owned());
    }
    if before.attached.as_ref().map(|a| &a.loops) != after.attached.as_ref().map(|a| &a.loops) {
        lines.push("- Update loop limits".to_owned());
    }
    if uses_full_access {
        lines.push("- Uses Full access".to_owned());
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn summarize_flow_nodes(
    lines: &mut Vec<String>,
    before: &WorkflowDefinition,
    after: &WorkflowDefinition,
) {
    let before_attached = |id: &str| before.attached.as_ref().and_then(|a| a.nodes.get(id));
    let after_attached = |id: &str| after.attached.as_ref().and_then(|a| a.nodes.get(id));
    for node in &after.nodes {
        let Some(prev) = before.nodes.iter().find(|n| n.id == node.id) else {
            let auto = after_attached(&node.id).is_some_and(|meta| meta.automatic);
            let suffix = if auto { " (automatic)" } else { "" };
            lines.push(format!("- Add step \"{}\"{suffix}", node.label));
            continue;
        };
        let prev_meta = before_attached(&node.id);
        let next_meta = after_attached(&node.id);
        if prev != node || prev_meta != next_meta {
            let mut details = describe_node_changes(prev, node);
            if prev_meta.map(|m| m.automatic) != next_meta.map(|m| m.automatic) {
                let state = if next_meta.is_some_and(|m| m.automatic) {
                    "automatic on"
                } else {
                    "automatic off"
                };
                details.push(state);
            } else if prev_meta != next_meta {
                details.push("schedule");
            }
            if details.is_empty() {
                lines.push(format!("- Update step \"{}\"", node.label));
            } else {
                lines.push(format!(
                    "- Update step \"{}\": {}",
                    node.label,
                    details.join(", ")
                ));
            }
        }
    }
    for prev in &before.nodes {
        if !after.nodes.iter().any(|n| n.id == prev.id) {
            lines.push(format!("- Remove step \"{}\"", prev.label));
        }
    }
}

fn summarize_state_actions(
    lines: &mut Vec<String>,
    before: &WorkflowDefinition,
    after: &WorkflowDefinition,
) {
    let before_rules = before
        .attached
        .as_ref()
        .map_or(&[][..], |a| a.state_actions.as_slice());
    let after_rules = after
        .attached
        .as_ref()
        .map_or(&[][..], |a| a.state_actions.as_slice());
    for rule in after_rules {
        let Some(prev) = before_rules.iter().find(|r| r.id == rule.id) else {
            let suffix = if rule.automatic { " (automatic)" } else { "" };
            lines.push(format!(
                "- Add state action \"{}\"{suffix}",
                rule.node.label
            ));
            continue;
        };
        if prev == rule {
            continue;
        }
        let mut details = describe_node_changes(&prev.node, &rule.node);
        if prev.automatic != rule.automatic {
            details.push(if rule.automatic {
                "automatic on"
            } else {
                "automatic off"
            });
        }
        if prev.state != rule.state || prev.then_node != rule.then_node {
            details.push("trigger/next step");
        }
        if prev.time_limit_minutes != rule.time_limit_minutes {
            details.push("time limit");
        }
        if details.is_empty() {
            lines.push(format!("- Update state action \"{}\"", rule.node.label));
        } else {
            lines.push(format!(
                "- Update state action \"{}\": {}",
                rule.node.label,
                details.join(", ")
            ));
        }
    }
    for prev in before_rules {
        if !after_rules.iter().any(|r| r.id == prev.id) {
            lines.push(format!("- Remove state action \"{}\"", prev.node.label));
        }
    }
}

fn describe_node_changes(before: &WorkflowNode, after: &WorkflowNode) -> Vec<&'static str> {
    let mut parts = Vec::new();
    if before.label != after.label {
        parts.push("label");
    }
    if before.shared != after.shared {
        parts.push("shared node");
    }
    if before.max_iterations != after.max_iterations {
        parts.push("max iterations");
    }
    match (&before.body, &after.body) {
        (
            NodeBody::AgentTask {
                instructions: b_ins,
                provider: b_prov,
                model: b_model,
                effort: b_effort,
                approval_level: b_app,
                execution_policy: b_pol,
                continue_session: b_cont,
                session_from: b_from,
                result_schema: b_schema,
                outputs: b_out,
                ..
            },
            NodeBody::AgentTask {
                instructions: a_ins,
                provider: a_prov,
                model: a_model,
                effort: a_effort,
                approval_level: a_app,
                execution_policy: a_pol,
                continue_session: a_cont,
                session_from: a_from,
                result_schema: a_schema,
                outputs: a_out,
                ..
            },
        ) => {
            if b_ins != a_ins {
                parts.push("instructions");
            }
            if b_prov != a_prov {
                parts.push("agent");
            }
            if b_model != a_model {
                parts.push("model");
            }
            if b_effort != a_effort {
                parts.push("effort");
            }
            if b_app != a_app {
                parts.push("approval level");
            }
            if b_pol != a_pol {
                parts.push("execution policy");
            }
            if b_cont != a_cont || b_from != a_from {
                parts.push("session reuse");
            }
            if b_schema != a_schema || b_out != a_out {
                parts.push("outputs");
            }
        }
        (b, a) if b != a => parts.push("settings"),
        _ => {}
    }
    parts
}

fn summarize_shared_node_edit(
    before: &SharedNodeSettings,
    after: &SharedNodeSettings,
    affected: &[SharedNodeUse],
    uses_full_access: bool,
) -> Option<String> {
    let mut lines = Vec::new();
    let mut fields = Vec::new();
    if before.name != after.name {
        fields.push("name");
    }
    if before.instructions != after.instructions {
        fields.push("instructions");
    }
    if before.provider != after.provider {
        fields.push("agent");
    }
    if before.model != after.model {
        fields.push("model");
    }
    if before.effort != after.effort {
        fields.push("effort");
    }
    if before.approval_level != after.approval_level {
        fields.push("approval level");
    }
    if before.execution_policy != after.execution_policy {
        fields.push("execution policy");
    }
    if before.result_schema != after.result_schema || before.outputs != after.outputs {
        fields.push("outputs");
    }
    if fields.is_empty() && before != after {
        fields.push("settings");
    }
    if !fields.is_empty() {
        lines.push(format!("- Update {}", fields.join(", ")));
    }
    if !affected.is_empty() {
        let mut names: Vec<&str> = Vec::new();
        for usage in affected {
            if !names.contains(&usage.workflow_name.as_str()) {
                names.push(usage.workflow_name.as_str());
            }
        }
        lines.push(format!("- Affects: {}", names.join(", ")));
    }
    if uses_full_access {
        lines.push("- Uses Full access".to_owned());
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}
