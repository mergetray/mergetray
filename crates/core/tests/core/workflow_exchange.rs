//! Portable workflow YAML export and import.

use mergetray_core::ids::WorkflowId;
use mergetray_core::sessions::SessionProvider;
use mergetray_core::workflows::{
    EndOutcome, NodeBody, NodeSetting, SharedUse, WaitUntil, WorkflowDefinition, WorkflowEdge,
    WorkflowHandoff, WorkflowNode, WorkflowState, WorkflowTarget, WorkflowTriggerSource,
};

use super::*;

fn override_shared_model(
    def: &mut WorkflowDefinition,
    shared_id: mergetray_core::ids::SharedNodeId,
    override_model: &str,
) {
    let mut overrode = false;
    for node in &mut def.nodes {
        if node
            .shared
            .as_ref()
            .is_some_and(|link| link.node_id == shared_id)
        {
            if let Some(link) = &mut node.shared {
                link.overrides.push(NodeSetting::Model);
            }
            if let NodeBody::AgentTask { model, .. } = &mut node.body {
                *model = Some(override_model.to_owned());
                overrode = true;
            }
        }
    }
    assert!(overrode, "expected copied workflow to link shared node");
}

#[test]
fn export_and_import_attached_workflow_embeds_shared_nodes() {
    let h = harness();
    let review = h
        .core
        .shared_nodes()
        .unwrap()
        .into_iter()
        .find(|view| view.node.settings.name == "Agent review")
        .unwrap();

    let mut settings = review.node.settings.clone();
    settings.instructions = "Check invariants carefully.".to_owned();
    settings.provider = Some(SessionProvider::Codex);
    settings.model = Some("shared-model".to_owned());
    let _saved = h
        .dispatch(Action::SaveSharedNode {
            node_id: Some(review.node.id),
            expected_revision: Some(review.node.revision),
            settings,
        })
        .unwrap();

    let source_id = review.used_by[0].workflow_id;
    let ActionOutcome::WorkflowSaved { workflow: copied } = h
        .dispatch(Action::CopyWorkflow {
            workflow_id: source_id,
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };
    let mut def = copied.definition.clone();
    def.name = "Team review flow".to_owned();
    override_shared_model(&mut def, review.node.id, "override-model");
    let ActionOutcome::WorkflowSaved { workflow: edited } = h
        .dispatch(Action::EditWorkflow {
            expected_revision: copied.revision,
            definition: def,
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    // Export to YAML.
    let yaml = h.core.export_workflow(edited.definition.id).unwrap();
    assert!(yaml.contains("version: 1"), "yaml:\n{yaml}");
    assert!(
        yaml.contains("Check invariants carefully."),
        "yaml:\n{yaml}"
    );
    assert!(yaml.contains("override-model"), "yaml:\n{yaml}");
    assert!(
        !yaml.contains(&edited.definition.id.to_string()),
        "export should not include local workflow id:\n{yaml}"
    );
    assert!(
        !yaml.contains(&review.node.id.to_string()),
        "export should not include local shared node id:\n{yaml}"
    );
    assert!(
        !yaml.contains("shared:"),
        "export should strip shared links:\n{yaml}"
    );

    let ActionOutcome::WorkflowSaved { workflow: imported } =
        h.dispatch(Action::ImportWorkflow { yaml }).unwrap()
    else {
        panic!("expected workflow_saved");
    };
    assert_ne!(imported.definition.id, edited.definition.id);
    assert_eq!(imported.definition.name, "Team review flow");
    assert_eq!(imported.state, WorkflowState::Draft);
    assert_eq!(imported.revision, 1);
    assert!(imported.definition.attached.is_some());
    assert!(imported.definition.nodes.iter().all(|n| n.shared.is_none()));
    if let Some(attached) = &imported.definition.attached {
        assert!(
            attached
                .state_actions
                .iter()
                .all(|r| r.node.shared.is_none())
        );
    }

    let embedded = imported
        .definition
        .nodes
        .iter()
        .find(|node| node.label == "Agent review")
        .unwrap();
    let NodeBody::AgentTask {
        instructions,
        model,
        ..
    } = &embedded.body
    else {
        panic!("expected agent task");
    };
    assert_eq!(instructions, "Check invariants carefully.");
    assert_eq!(model.as_deref(), Some("override-model"));

    let log = h.core.action_log(10).unwrap();
    assert_eq!(log[0].kind, "import_workflow");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
}

fn routine_with_local_refs(
    workflow_id: WorkflowId,
    repo_id: RepositoryId,
    stream_id: StreamId,
    trigger_id: mergetray_core::ids::TriggerId,
    handoff_workflow_id: WorkflowId,
) -> WorkflowDefinition {
    WorkflowDefinition {
        id: workflow_id,
        name: "Release check".to_owned(),
        repository_ids: vec![repo_id],
        target: WorkflowTarget::Stream { stream_id },
        failure_policy: mergetray_core::workflows::WorkflowFailurePolicy::default(),
        memory_enabled: true,
        requires_review: false,
        overall_duration_minutes: Some(60),
        attached: None,
        nodes: vec![
            WorkflowNode {
                id: "trigger".to_owned(),
                label: "Webhook".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Trigger {
                    source: WorkflowTriggerSource::Webhook {
                        trigger_id: Some(trigger_id),
                    },
                    bindings: vec!["payload".to_owned()],
                },
            },
            WorkflowNode {
                id: "wait".to_owned(),
                label: "Wait for hook".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Wait {
                    until: WaitUntil::Webhook {
                        trigger_id: Some(trigger_id),
                    },
                },
            },
            WorkflowNode {
                id: "end_specific".to_owned(),
                label: "End specific".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::End {
                    outcome: EndOutcome::Succeeded,
                    resolve_stream: false,
                    handoff: Some(WorkflowHandoff::Workflow {
                        workflow_id: handoff_workflow_id,
                        node_id: None,
                    }),
                },
            },
            WorkflowNode {
                id: "end_default".to_owned(),
                label: "End default".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::End {
                    outcome: EndOutcome::Succeeded,
                    resolve_stream: false,
                    handoff: Some(WorkflowHandoff::RepositoryDefault),
                },
            },
        ],
        edges: vec![
            WorkflowEdge {
                id: "e1".to_owned(),
                from: "trigger".to_owned(),
                port: "out".to_owned(),
                to: "wait".to_owned(),
            },
            WorkflowEdge {
                id: "e2".to_owned(),
                from: "wait".to_owned(),
                port: "out".to_owned(),
                to: "end_specific".to_owned(),
            },
        ],
    }
}

#[test]
fn export_and_import_routine_strips_machine_local_references() {
    let mut h = harness();
    let repo_id = h.register("https://github.com/acme/demo");
    let stream_id = StreamId::generate();
    let trigger_id = mergetray_core::ids::TriggerId::generate();
    let handoff_workflow_id = h.core.attached_workflows().unwrap()[0].definition.id;

    let ActionOutcome::WorkflowSaved { workflow: created } = h
        .dispatch(Action::CreateWorkflow {
            repository_id: Some(repo_id),
            time_zone: "UTC".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let definition = routine_with_local_refs(
        created.definition.id,
        repo_id,
        stream_id,
        trigger_id,
        handoff_workflow_id,
    );

    let ActionOutcome::WorkflowSaved { workflow: saved } = h
        .dispatch(Action::EditWorkflow {
            expected_revision: created.revision,
            definition,
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let yaml = h.core.export_workflow(saved.definition.id).unwrap();
    for local_id in [
        saved.definition.id.to_string(),
        repo_id.to_string(),
        stream_id.to_string(),
        trigger_id.to_string(),
        handoff_workflow_id.to_string(),
    ] {
        assert!(
            !yaml.contains(&local_id),
            "export leaked local id {local_id}:\n{yaml}"
        );
    }

    let ActionOutcome::WorkflowSaved { workflow: imported } =
        h.dispatch(Action::ImportWorkflow { yaml }).unwrap()
    else {
        panic!("expected workflow_saved");
    };

    assert_eq!(imported.definition.name, "Release check");
    assert!(imported.definition.repository_ids.is_empty());
    assert_eq!(imported.definition.target, WorkflowTarget::NewStream);
    assert_eq!(imported.definition.overall_duration_minutes, Some(60));
    assert!(matches!(
        &imported.definition.nodes[0].body,
        NodeBody::Trigger {
            source: WorkflowTriggerSource::Webhook { trigger_id: None },
            ..
        }
    ));
    assert!(matches!(
        &imported.definition.nodes[1].body,
        NodeBody::Wait {
            until: WaitUntil::Webhook { trigger_id: None },
        }
    ));
    assert!(matches!(
        &imported.definition.nodes[2].body,
        NodeBody::End { handoff: None, .. }
    ));
    assert!(matches!(
        &imported.definition.nodes[3].body,
        NodeBody::End {
            handoff: Some(WorkflowHandoff::RepositoryDefault),
            ..
        }
    ));
}

#[test]
fn import_workflow_rejects_invalid_yaml_and_records_failure() {
    let h = harness();

    // Empty YAML.
    assert!(
        h.dispatch(Action::ImportWorkflow {
            yaml: "   ".to_owned(),
        })
        .is_err()
    );

    // Malformed YAML syntax.
    assert!(
        h.dispatch(Action::ImportWorkflow {
            yaml: "version: [unclosed".to_owned(),
        })
        .is_err()
    );

    // Unsupported export version.
    let bad_version =
        "version: 99\nname: Future\ntarget:\n  kind: new_stream\nnodes: []\nedges: []\n";
    let err = h
        .dispatch(Action::ImportWorkflow {
            yaml: bad_version.to_owned(),
        })
        .unwrap_err();
    assert!(err.to_string().contains("99"), "{err}");

    // Graph integrity failure (edge references missing node).
    let bad_graph = "\
version: 1
name: Broken graph
target:
  kind: new_stream
nodes:
  - id: a
    label: A
    body:
      kind: planning
edges:
  - id: e1
    from: a
    port: out
    to: missing
";
    assert!(
        h.dispatch(Action::ImportWorkflow {
            yaml: bad_graph.to_owned(),
        })
        .is_err()
    );

    let log = h.core.action_log(5).unwrap();
    assert_eq!(log[0].kind, "import_workflow");
    assert_eq!(log[0].status, ActionStatus::Failed);

    // Exporting an unknown workflow returns NotFound.
    assert!(matches!(
        h.core.export_workflow(WorkflowId::generate()),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn import_workflow_strips_hand_injected_shared_links_and_blocks_non_human_actors() {
    let h = harness();
    let shared_id = h.core.shared_nodes().unwrap()[0].node.id;
    let injected = format!(
        "\
version: 1
name: Hand edited
target:
  kind: new_stream
nodes:
  - id: step1
    label: Step 1
    shared:
      nodeId: {shared_id}
      revision: 1
      overrides: []
    body:
      kind: agent_task
      taskDefinitionId: null
      instructions: Do the work.
      executionPolicy:
        kind: ordinary
      model: null
      effort: null
      resultSchema: null
      outputs: []
edges: []
"
    );

    // Non-human actor is refused by policy.
    let denied = h.core.dispatch(
        Actor::Automation,
        Action::ImportWorkflow {
            yaml: injected.clone(),
        },
    );
    assert!(denied.is_err());

    // Human import succeeds and strips the injected shared link.
    let ActionOutcome::WorkflowSaved { workflow } = h
        .dispatch(Action::ImportWorkflow { yaml: injected })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };
    let _unused: Option<SharedUse> = workflow.definition.nodes[0].shared.clone();
    assert!(workflow.definition.nodes[0].shared.is_none());
}

#[test]
fn export_inlines_legacy_task_prompt_settings_for_validation() {
    let h = harness();
    let ActionOutcome::TaskDefinitionSaved { definition: task } = h
        .dispatch(Action::SaveTaskDefinition {
            id: None,
            expected_revision: None,
            name: "Stream title task".to_owned(),
            template: "Summarize {{stream_title}}.".to_owned(),
            parameters: vec![mergetray_core::tasks::TaskParameter::StreamTitle],
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            result_schema: None,
        })
        .unwrap()
    else {
        panic!("expected task_definition_saved");
    };

    let ActionOutcome::WorkflowSaved { workflow: created } = h
        .dispatch(Action::CreateWorkflow {
            repository_id: None,
            time_zone: "UTC".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let mut def = created.definition.clone();
    def.name = "Legacy task routine".to_owned();
    def.nodes.push(WorkflowNode {
        id: "task".to_owned(),
        label: "Summarize".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::AgentTask {
            prompt: None,
            task_definition_id: Some(task.id),
            purpose: None,
            instructions: String::new(),
            provider: None,
            continue_session: None,
            session_from: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            approval_level: None,
            model: None,
            effort: None,
            result_schema: None,
            outputs: Vec::new(),
        },
    });
    def.edges = vec![
        WorkflowEdge {
            id: "e1".to_owned(),
            from: "trigger".to_owned(),
            port: "out".to_owned(),
            to: "task".to_owned(),
        },
        WorkflowEdge {
            id: "e2".to_owned(),
            from: "task".to_owned(),
            port: "out".to_owned(),
            to: "end".to_owned(),
        },
    ];
    let ActionOutcome::WorkflowSaved { workflow: saved } = h
        .dispatch(Action::EditWorkflow {
            expected_revision: created.revision,
            definition: def,
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let yaml = h.core.export_workflow(saved.definition.id).unwrap();
    let ActionOutcome::WorkflowSaved { workflow: imported } =
        h.dispatch(Action::ImportWorkflow { yaml }).unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let task_node = imported
        .definition
        .nodes
        .iter()
        .find(|n| n.id == "task")
        .unwrap();
    let NodeBody::AgentTask {
        prompt,
        task_definition_id,
        instructions,
        ..
    } = &task_node.body
    else {
        panic!("expected agent task");
    };
    assert!(task_definition_id.is_none());
    assert_eq!(instructions, "Summarize {{stream_title}}.");
    let prompt = prompt.as_ref().unwrap();
    assert_eq!(
        prompt.parameters,
        vec![mergetray_core::tasks::TaskParameter::StreamTitle]
    );
    let problems = h.core.validate_workflow(&imported.definition).unwrap();
    assert!(!problems.iter().any(|p| p.message.contains("stream_title")));
}

#[test]
fn export_workflow_rejects_documents_exceeding_size_limit() {
    let h = harness();
    let ActionOutcome::WorkflowSaved { workflow: created } = h
        .dispatch(Action::CreateWorkflow {
            repository_id: None,
            time_zone: "UTC".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };
    let mut def = created.definition.clone();
    def.nodes.push(WorkflowNode {
        id: "huge".to_owned(),
        label: "Huge".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::AgentTask {
            prompt: None,
            task_definition_id: None,
            purpose: None,
            instructions: "x".repeat(1024 * 1024 + 1024),
            provider: None,
            continue_session: None,
            session_from: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            approval_level: None,
            model: None,
            effort: None,
            result_schema: None,
            outputs: Vec::new(),
        },
    });
    let ActionOutcome::WorkflowSaved { workflow: saved } = h
        .dispatch(Action::EditWorkflow {
            expected_revision: created.revision,
            definition: def,
        })
        .unwrap()
    else {
        panic!("expected workflow_saved");
    };

    let err = h.core.export_workflow(saved.definition.id).unwrap_err();
    assert!(err.to_string().contains("too large"), "{err}");
}
