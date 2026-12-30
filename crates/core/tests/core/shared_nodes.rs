//! Shared nodes: each one's settings are kept once, and used wherever a
//! workflow places it.

use mergetray_core::ids::WorkflowId;
use mergetray_core::sessions::SessionProvider;
use mergetray_core::workflows::{
    NodeBody, NodeSetting, SharedNodeSettings, SharedNodeView, WorkflowDefinition, WorkflowState,
};

use super::*;

fn node(h: &Harness, name: &str, rule_text: &str) -> SharedNodeView {
    h.core
        .shared_nodes()
        .unwrap()
        .into_iter()
        .find(|view| {
            view.node.settings.name == name && view.node.settings.instructions.contains(rule_text)
        })
        .unwrap()
}

fn definition(h: &Harness, id: WorkflowId) -> WorkflowDefinition {
    h.core.workflow(id).unwrap().workflow.definition
}

/// The first step linked to `shared_id` in this workflow.
fn linked_step(
    definition: &mut WorkflowDefinition,
    shared_id: mergetray_core::ids::SharedNodeId,
) -> &mut mergetray_core::workflows::WorkflowNode {
    definition
        .nodes
        .iter_mut()
        .find(|node| {
            node.shared
                .as_ref()
                .is_some_and(|link| link.node_id == shared_id)
        })
        .unwrap()
}

fn save(
    h: &Harness,
    view: &SharedNodeView,
    settings: SharedNodeSettings,
) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::SaveSharedNode {
        node_id: Some(view.node.id),
        expected_revision: Some(view.node.revision),
        settings,
    })
}

fn edit(h: &Harness, definition: WorkflowDefinition) -> Result<ActionOutcome, CoreError> {
    let expected_revision = h.core.workflow(definition.id).unwrap().workflow.revision;
    h.dispatch(Action::EditWorkflow {
        expected_revision,
        definition,
    })
}

#[test]
fn editing_a_shared_node_changes_it_everywhere_it_is_used() {
    let h = harness();
    let review = node(&h, "Agent review", "");
    let mut settings = review.node.settings.clone();
    settings.instructions = "Review it my way.".to_owned();
    settings.provider = Some(SessionProvider::Codex);
    settings.model = Some("small".to_owned());
    let _saved = save(&h, &review, settings.clone()).unwrap();
    for used in &review.used_by {
        let mut definition = definition(&h, used.workflow_id);
        let NodeBody::AgentTask {
            instructions,
            model,
            ..
        } = &linked_step(&mut definition, review.node.id).body
        else {
            panic!("expected an agent step")
        };
        assert_eq!(instructions, "Review it my way.");
        assert_eq!(model.as_deref(), Some("small"));
    }
    // An old editor can't undo it, and it can't be left without a prompt.
    assert!(save(&h, &review, settings.clone()).is_err());
    let current = node(&h, "Agent review", "my way");
    settings.instructions = "  ".to_owned();
    assert!(save(&h, &current, settings).is_err());
}

#[test]
fn an_overridden_setting_stops_following_and_the_rest_still_follow() {
    let h = harness();
    let review = node(&h, "Agent review", "");
    let mut settings = review.node.settings.clone();
    settings.provider = Some(SessionProvider::Codex);
    let _saved = save(&h, &review, settings).unwrap();
    let mut used_ids: Vec<WorkflowId> = Vec::new();
    for used in &review.used_by {
        if used.state == WorkflowState::Enabled && !used_ids.contains(&used.workflow_id) {
            used_ids.push(used.workflow_id);
        }
    }
    let [first, second] = [used_ids[0], used_ids[1]];
    let mut changed = definition(&h, first);
    for step in &mut changed.nodes {
        if step
            .shared
            .as_ref()
            .is_some_and(|link| link.node_id == review.node.id)
            && let NodeBody::AgentTask { model, .. } = &mut step.body
        {
            *model = Some("cheap".to_owned());
        }
    }
    let _edited = edit(&h, changed).unwrap();

    let overridden = node(&h, "Agent review", "");
    let uses = |id| {
        overridden
            .used_by
            .iter()
            .find(|used| used.workflow_id == id)
            .unwrap()
            .overrides
            .clone()
    };
    assert_eq!(uses(first), [NodeSetting::Model]);
    assert!(uses(second).is_empty());

    let mut settings = overridden.node.settings.clone();
    settings.model = Some("large".to_owned());
    settings.effort = Some("high".to_owned());
    let _saved = save(&h, &overridden, settings).unwrap();
    let placed = |id| {
        let mut definition = definition(&h, id);
        match &linked_step(&mut definition, review.node.id).body {
            NodeBody::AgentTask { model, effort, .. } => (model.clone(), effort.clone()),
            other => panic!("unexpected {other:?}"),
        }
    };
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(placed(first), (some("cheap"), some("high")));
    assert_eq!(placed(second), (some("large"), some("high")));

    // Resetting it follows the shared node again.
    let mut reset = definition(&h, first);
    for step in &mut reset.nodes {
        if step
            .shared
            .as_ref()
            .is_some_and(|link| link.node_id == review.node.id)
        {
            step.shared.as_mut().unwrap().overrides.clear();
            if let NodeBody::AgentTask { model, .. } = &mut step.body {
                *model = some("large");
            }
        }
    }
    let _edited = edit(&h, reset).unwrap();
    assert_eq!(placed(first), (some("large"), some("high")));
}

/// The refusal names the workflow it would break, and is logged.
fn assert_refused_for(h: &Harness, refused: &CoreError, workflow: &str) {
    let message = refused.to_string();
    assert!(message.contains(workflow), "{message}");
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "save_shared_node");
    assert_eq!(record.status, ActionStatus::Failed);
}

fn unlink_shared_node_from_attached(h: &Harness, node_id: mergetray_core::ids::SharedNodeId) {
    for attached in h.core.attached_workflows().unwrap() {
        let mut unlinked = attached.definition;
        let mut changed = false;
        for step in &mut unlinked.nodes {
            if step
                .shared
                .as_ref()
                .is_some_and(|link| link.node_id == node_id)
            {
                step.shared = None;
                changed = true;
            }
        }
        // Agent review on the pull request runs a linked copy of the review step.
        if let Some(attached) = &mut unlinked.attached {
            for rule in &mut attached.state_actions {
                if rule
                    .node
                    .shared
                    .as_ref()
                    .is_some_and(|link| link.node_id == node_id)
                {
                    rule.node.shared = None;
                    changed = true;
                }
            }
        }
        if changed {
            let _saved = edit(h, unlinked).unwrap();
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end verification of shared-node edit guard across attached workflows and routines"
)]
fn a_node_edit_that_breaks_an_enabled_workflow_is_refused() {
    let h = harness();
    let review = node(&h, "Agent review", "");
    let mut settings = review.node.settings.clone();
    settings.result_schema = Some(
        r#"{"type":"object","properties":{"verdict":{"type":"string"}},"required":["verdict"],"additionalProperties":false}"#
            .to_owned(),
    );
    settings.outputs = vec!["verdict".to_owned()];
    // Enabled attached workflows that link this node reject structured results.
    let refused = save(&h, &review, settings.clone()).unwrap_err();
    let remedy = "workflow-only copy of this step in “Manual”";
    assert!(refused.to_string().contains(remedy), "{refused}");
    unlink_shared_node_from_attached(&h, review.node.id);
    let _saved = save(&h, &review, settings).unwrap();

    // Create an enabled routine linked to the shared node and branching on `verdict`.
    let repo_fixture = h.register_clone("shared-branch");
    let created = match h
        .dispatch(Action::CreateWorkflow {
            repository_id: Some(repo_fixture.repository),
            time_zone: "UTC".to_owned(),
        })
        .unwrap()
    {
        ActionOutcome::WorkflowSaved { workflow } => workflow,
        other => panic!("unexpected {other:?}"),
    };
    let id = created.definition.id;
    let current_review = node(&h, "Agent review", "");
    let mut branching = created.definition;
    branching.name = "Branching routine".to_owned();
    branching.nodes = vec![
        branching.nodes[0].clone(),
        mergetray_core::workflows::WorkflowNode {
            id: "step".to_owned(),
            label: current_review.node.settings.name.clone(),
            max_iterations: None,
            shared: Some(mergetray_core::workflows::SharedUse {
                node_id: current_review.node.id,
                revision: current_review.node.revision,
                overrides: Vec::new(),
            }),
            body: NodeBody::AgentTask {
                prompt: current_review.node.settings.prompt.clone(),
                task_definition_id: current_review.node.settings.task_definition_id,
                purpose: current_review.node.settings.purpose,
                instructions: current_review.node.settings.instructions.clone(),
                provider: current_review.node.settings.provider,
                continue_session: None,
                session_from: None,
                execution_policy: current_review.node.settings.execution_policy.clone(),
                approval_level: None,
                model: current_review.node.settings.model.clone(),
                effort: current_review.node.settings.effort.clone(),
                result_schema: current_review.node.settings.result_schema.clone(),
                outputs: current_review.node.settings.outputs.clone(),
            },
        },
        mergetray_core::workflows::WorkflowNode {
            id: "branch".to_owned(),
            label: "Branch".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::Branch {
                conditions: vec![mergetray_core::workflows::BranchCondition {
                    id: "set".to_owned(),
                    label: "Set".to_owned(),
                    variable: "verdict".to_owned(),
                    operator: mergetray_core::workflows::ConditionOperator::IsSet,
                    value: String::new(),
                }],
            },
        },
        branching.nodes[1].clone(),
    ];
    branching.edges = vec![
        mergetray_core::workflows::WorkflowEdge {
            id: "e1".to_owned(),
            from: "trigger".to_owned(),
            port: "next".to_owned(),
            to: "step".to_owned(),
        },
        mergetray_core::workflows::WorkflowEdge {
            id: "e2".to_owned(),
            from: "step".to_owned(),
            port: "next".to_owned(),
            to: "branch".to_owned(),
        },
        mergetray_core::workflows::WorkflowEdge {
            id: "branch-set".to_owned(),
            from: "branch".to_owned(),
            port: "set".to_owned(),
            to: "end".to_owned(),
        },
        mergetray_core::workflows::WorkflowEdge {
            id: "branch-otherwise".to_owned(),
            from: "branch".to_owned(),
            port: "otherwise".to_owned(),
            to: "end".to_owned(),
        },
    ];
    let name = branching.name.clone();
    let _edited = edit(&h, branching).unwrap();
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();

    let current = node(&h, "Agent review", "");
    let mut settings = current.node.settings.clone();
    // Nothing reports the verdict any more.
    settings.result_schema = None;
    settings.outputs.clear();
    let refused = save(&h, &current, settings.clone()).unwrap_err();
    assert_refused_for(&h, &refused, &name);
    assert_eq!(
        node(&h, "Agent review", "").node.revision,
        current.node.revision
    );

    // Paused, it can be left incomplete.
    let _paused = h
        .dispatch(Action::PauseWorkflow { workflow_id: id })
        .unwrap();
    let _saved = save(&h, &current, settings).unwrap();
}

#[test]
fn saving_a_shared_node_reports_updated_attached_workflows() {
    let h = harness();
    let review = node(&h, "Agent review", "");
    let manual_before = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|workflow| workflow.definition.name == "Manual")
        .unwrap();

    let mut settings = review.node.settings.clone();
    settings.instructions = "Updated review instructions.".to_owned();
    let outcome = save(&h, &review, settings).unwrap();
    let ActionOutcome::SharedNodeSaved {
        node: saved_node,
        updated_workflows,
    } = outcome
    else {
        panic!("expected SharedNodeSaved, got {outcome:?}");
    };

    let manual_after = updated_workflows
        .iter()
        .find(|workflow| workflow.definition.id == manual_before.definition.id)
        .expect("Manual should be reported as updated");
    assert_eq!(manual_after.revision, manual_before.revision + 1);

    // Using the returned revision lets the open editor save its workflow edit
    // without reopening, while the old revision is still rejected as stale.
    let mut edited = manual_after.definition.clone();
    edited.name = "Manual (customized)".to_owned();
    let stale = h
        .dispatch(Action::EditWorkflow {
            expected_revision: manual_before.revision,
            definition: edited.clone(),
        })
        .unwrap_err();
    assert!(stale.to_string().contains("another editor"), "{stale}");

    let ActionOutcome::WorkflowSaved { workflow } = h
        .dispatch(Action::EditWorkflow {
            expected_revision: manual_after.revision,
            definition: edited,
        })
        .unwrap()
    else {
        panic!("expected WorkflowSaved");
    };
    assert_eq!(workflow.definition.name, "Manual (customized)");
    assert!(workflow.definition.nodes.iter().any(|step| {
        step.shared.as_ref().is_some_and(|link| {
            link.node_id == saved_node.id && link.revision == saved_node.revision
        })
    }));
}

#[test]
fn shared_node_approval_level_propagates_and_supports_step_override() {
    use mergetray_core::sessions::{ApprovalLevel, SessionProvider};
    use mergetray_core::workflows::NodeSetting;

    let h = harness();
    let review = node(&h, "Agent review", "");

    // Approval level requires choosing an agent on the shared node.
    let mut missing_agent = review.node.settings.clone();
    missing_agent.provider = None;
    missing_agent.approval_level = Some(ApprovalLevel::AntigravityFullAccess);
    let err = save(&h, &review, missing_agent).unwrap_err();
    assert!(err.to_string().contains("Choose an agent"), "{err}");

    // Setting provider + Full access on the shared node propagates to linked workflows.
    let mut settings = review.node.settings.clone();
    settings.provider = Some(SessionProvider::Antigravity);
    settings.approval_level = Some(ApprovalLevel::AntigravityFullAccess);
    let ActionOutcome::SharedNodeSaved {
        updated_workflows, ..
    } = save(&h, &review, settings).unwrap()
    else {
        panic!("expected SharedNodeSaved");
    };
    let manual = updated_workflows
        .iter()
        .find(|w| w.definition.name == "Manual")
        .expect("Manual updated");
    let review_step = manual
        .definition
        .nodes
        .iter()
        .find(|step| {
            step.shared
                .as_ref()
                .is_some_and(|link| link.node_id == review.node.id)
        })
        .expect("linked review step");
    match &review_step.body {
        NodeBody::AgentTask {
            provider,
            approval_level,
            ..
        } => {
            assert_eq!(*provider, Some(SessionProvider::Antigravity));
            assert_eq!(*approval_level, Some(ApprovalLevel::AntigravityFullAccess));
        }
        other => panic!("unexpected body {other:?}"),
    }

    // Overriding the step's approval level records NodeSetting::Approval and survives shared saves.
    let mut edited = manual.definition.clone();
    let step = edited
        .nodes
        .iter_mut()
        .find(|step| step.id == review_step.id)
        .unwrap();
    if let NodeBody::AgentTask { approval_level, .. } = &mut step.body {
        *approval_level = Some(ApprovalLevel::AntigravityAuto);
    }
    let ActionOutcome::WorkflowSaved { workflow: saved_wf } = edit(&h, edited).unwrap() else {
        panic!("expected WorkflowSaved");
    };
    let overridden = saved_wf
        .definition
        .nodes
        .iter()
        .find(|step| step.id == review_step.id)
        .unwrap();
    assert!(
        overridden
            .shared
            .as_ref()
            .unwrap()
            .overrides
            .contains(&NodeSetting::Approval)
    );

    let refreshed_node = node(&h, "Agent review", "");
    let mut updated_settings = refreshed_node.node.settings.clone();
    updated_settings.instructions = "Updated shared review instructions.".to_owned();
    let _saved = save(&h, &refreshed_node, updated_settings).unwrap();

    let reloaded = h.core.workflow(manual.definition.id).unwrap().workflow;
    let reloaded_step = reloaded
        .definition
        .nodes
        .iter()
        .find(|step| step.id == review_step.id)
        .unwrap();
    match &reloaded_step.body {
        NodeBody::AgentTask { approval_level, .. } => {
            assert_eq!(*approval_level, Some(ApprovalLevel::AntigravityAuto));
        }
        other => panic!("unexpected body {other:?}"),
    }
}

#[test]
fn copying_an_archived_workflow_cannot_revive_an_archived_node() {
    let h = harness();
    let review = node(&h, "Agent review", "");
    let ActionOutcome::WorkflowSaved { workflow } = h
        .dispatch(Action::CopyWorkflow {
            workflow_id: review.used_by.first().unwrap().workflow_id,
        })
        .unwrap()
    else {
        panic!("expected a copy");
    };
    let workflow_id = workflow.definition.id;
    let _archived = h.dispatch(Action::ArchiveWorkflow { workflow_id }).unwrap();
    unlink_shared_node_from_attached(&h, review.node.id);
    let _node = h
        .dispatch(Action::ArchiveSharedNode {
            node_id: review.node.id,
        })
        .unwrap();
    let error = h
        .dispatch(Action::CopyWorkflow { workflow_id })
        .unwrap_err();
    assert!(error.to_string().contains("is archived"), "{error}");
}

fn for_each_linked(
    def: &mut WorkflowDefinition,
    shared_id: mergetray_core::ids::SharedNodeId,
    mut update: impl FnMut(&mut mergetray_core::workflows::WorkflowNode),
) {
    for step in &mut def.nodes {
        if step
            .shared
            .as_ref()
            .is_some_and(|link| link.node_id == shared_id)
        {
            update(step);
        }
    }
    if let Some(attached) = &mut def.attached {
        for rule in &mut attached.state_actions {
            if rule
                .node
                .shared
                .as_ref()
                .is_some_and(|link| link.node_id == shared_id)
            {
                update(&mut rule.node);
            }
        }
    }
}

fn assert_cleared_default_agent(
    h: &Harness,
    workflow_id: WorkflowId,
    shared_id: mergetray_core::ids::SharedNodeId,
) {
    let mut def = definition(h, workflow_id);
    match &linked_step(&mut def, shared_id).body {
        NodeBody::AgentTask {
            provider,
            model,
            effort,
            approval_level,
            ..
        } => {
            assert_eq!(*provider, None);
            assert_eq!(*model, None);
            assert_eq!(*effort, None);
            assert_eq!(*approval_level, None);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn overriding_a_codex_shared_node_to_default_agent_clears_model_effort_and_approval() {
    use mergetray_core::sessions::ApprovalLevel;

    let h = harness();
    let review = node(&h, "Agent review", "");
    let mut settings = review.node.settings.clone();
    settings.provider = Some(SessionProvider::Codex);
    settings.model = Some("large".to_owned());
    settings.effort = Some("high".to_owned());
    settings.approval_level = Some(ApprovalLevel::CodexAuto);
    let _saved = save(&h, &review, settings).unwrap();

    let mut used_ids: Vec<WorkflowId> = Vec::new();
    for used in &review.used_by {
        if used.state == WorkflowState::Enabled && !used_ids.contains(&used.workflow_id) {
            used_ids.push(used.workflow_id);
        }
    }
    let [first, second] = [used_ids[0], used_ids[1]];

    // Case 1: changing only `provider` to `None` (leaving stale Codex model/effort/approval)
    // records only `NodeSetting::Agent` and clears the Codex-specific fields.
    let mut first_def = definition(&h, first);
    for_each_linked(&mut first_def, review.node.id, |step| {
        if let NodeBody::AgentTask { provider, .. } = &mut step.body {
            *provider = None;
        }
    });
    let _edited = edit(&h, first_def).unwrap();

    // Case 2: changing `provider` to `None` AND clearing `model`/`effort`/`approval_level`
    // records only `NodeSetting::Agent` (no spurious `Model`/`Effort` overrides).
    let mut second_def = definition(&h, second);
    for_each_linked(&mut second_def, review.node.id, |step| {
        if let NodeBody::AgentTask {
            provider,
            model,
            effort,
            approval_level,
            ..
        } = &mut step.body
        {
            *provider = None;
            *model = None;
            *effort = None;
            *approval_level = None;
        }
    });
    let _edited = edit(&h, second_def).unwrap();

    let current = node(&h, "Agent review", "");
    for workflow_id in [first, second] {
        let uses: Vec<_> = current
            .used_by
            .iter()
            .filter(|used| used.workflow_id == workflow_id)
            .collect();
        assert!(!uses.is_empty());
        for used in uses {
            assert_eq!(used.overrides, [NodeSetting::Agent]);
        }
        assert_cleared_default_agent(&h, workflow_id, review.node.id);
    }

    // Saving a later Codex model/effort update on the shared node must not leak
    // Codex settings onto steps overridden to Default agent (`provider: None`).
    let mut updated_settings = current.node.settings.clone();
    updated_settings.model = Some("bigger".to_owned());
    updated_settings.effort = Some("medium".to_owned());
    updated_settings.approval_level = Some(ApprovalLevel::CodexAsk);
    let _saved = save(&h, &current, updated_settings).unwrap();

    for workflow_id in [first, second] {
        assert_cleared_default_agent(&h, workflow_id, review.node.id);
    }
}

#[test]
fn shared_node_observation_policy_checks_the_configured_default_agent() {
    use mergetray_core::sessions::ExecutionPolicy;
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::DefaultAgent {
                provider: SessionProvider::ClaudeCode,
            },
        })
        .unwrap();
    let policy = ExecutionPolicy::Observation {
        tools: h.core.observation_tools().unwrap(),
    };
    let mut settings = SharedNodeSettings {
        name: "Observe health".to_owned(),
        purpose: None,
        provider: None,
        model: None,
        effort: None,
        approval_level: None,
        instructions: "Check health.".to_owned(),
        prompt: None,
        task_definition_id: None,
        execution_policy: policy,
        result_schema: None,
        outputs: Vec::new(),
    };

    // Default agent is Claude Code, so `provider: None` cannot use Codex-only Observation.
    let err = h
        .dispatch(Action::SaveSharedNode {
            node_id: None,
            expected_revision: None,
            settings: settings.clone(),
        })
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Observation permissions support Codex only."),
        "{err}"
    );

    // Pinning Codex explicitly succeeds regardless of the default agent.
    settings.provider = Some(SessionProvider::Codex);
    let _saved = h
        .dispatch(Action::SaveSharedNode {
            node_id: None,
            expected_revision: None,
            settings,
        })
        .unwrap();
}
