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

use super::{WorkflowState, store};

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
    ) -> Result<ApprovalId, CoreError> {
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
        if let Some(command) = change.command
            && let Value::Object(object) = &mut request
        {
            let _previous = object.insert("command".to_owned(), Value::String(command));
        }
        self.sessions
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
            Action::EnableWorkflow { workflow_id } => {
                let workflow = store::require(conn, *workflow_id)?;
                let verb = if workflow.state == WorkflowState::Paused {
                    "Resume"
                } else {
                    "Turn on"
                };
                Ok(Self {
                    reason: format!("{verb} {}?", workflow.definition.name),
                    command: None,
                    before: json!(workflow),
                    preview: json!(workflow.definition),
                })
            }
            Action::EditWorkflow { definition, .. } => {
                let workflow = store::require(conn, definition.id)?;
                Ok(Self {
                    reason: format!("Edit {}?", workflow.definition.name),
                    command: None,
                    before: json!(workflow),
                    preview: changes(&json!(workflow.definition), &json!(definition)),
                })
            }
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

    fn shared_node(
        conn: &Connection,
        node_id: crate::ids::SharedNodeId,
        settings: &super::SharedNodeSettings,
    ) -> Result<Self, CoreError> {
        let node = super::shared_nodes::load(conn, node_id)?
            .ok_or_else(|| CoreError::not_found("Shared node", &node_id))?;
        let workflows = store::all(conn)?;
        let affected = super::shared_nodes::uses_of(&workflows, node_id);
        Ok(Self {
            reason: format!("Edit shared node {}?", node.settings.name),
            command: None,
            before: json!({"node": node, "workflows": affected}),
            preview: json!({
                "change": changes(&json!(node.settings), &json!(settings)),
                "affectedWorkflows": affected,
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
