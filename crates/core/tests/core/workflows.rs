//! Workflows: definitions the core owns, saved incomplete while a person
//! draws them, with durable runs driven by the automation runner.

use mergetray_core::workflows::{
    EndOutcome, NodeBody, WaitUntil, Workflow, WorkflowDefinition, WorkflowEdge, WorkflowNode,
    WorkflowState, WorkflowTarget, WorkflowTriggerSource,
};

use mergetray_core::readiness::RuleId;

use super::*;

/// The example workflows, shared with the interface's mock, each with what
/// validation says about it. `mockWorkflows.test.ts` holds the mock to this file.
const EXAMPLES: &str = include_str!("../fixtures/workflows/examples.json");

#[derive(serde::Deserialize)]
struct Example {
    definition: serde_json::Value,
    problems: serde_json::Value,
}

fn examples() -> Vec<Example> {
    serde_json::from_str(EXAMPLES).unwrap()
}

impl Harness {
    pub(super) fn create_workflow(&self, repository_id: Option<RepositoryId>) -> Workflow {
        saved(self.dispatch(Action::CreateWorkflow {
            repository_id,
            time_zone: "UTC".to_owned(),
        }))
    }

    /// Saves over whatever revision is current, for tests not about stale editors.
    /// Its agent steps become workflow-only copies, so a test can change their
    /// prompts. `shared_nodes` tests linked steps.
    pub(super) fn edit_current(&self, mut definition: WorkflowDefinition) {
        for node in &mut definition.nodes {
            node.shared = None;
        }
        if let Some(attached) = &mut definition.attached {
            for rule in &mut attached.state_actions {
                rule.node.shared = None;
            }
        }
        let expected_revision = self.core.workflow(definition.id).unwrap().workflow.revision;
        let _saved = self
            .dispatch(Action::EditWorkflow {
                expected_revision,
                definition,
            })
            .unwrap();
    }

    /// Attaches the shipped Semi-automatic workflow to a stream at Planning.
    pub(super) fn attach_semi_automatic(&self, stream_id: StreamId) {
        let choices = self.detail(stream_id).attached_workflow.choices;
        let shipped = choices
            .iter()
            .find(|choice| choice.name == "Semi-automatic")
            .unwrap();
        let _attached = self
            .dispatch(Action::AttachWorkflow {
                stream_id,
                workflow_id: shipped.workflow_id,
            })
            .unwrap();
    }

    fn workflow_action(&self, action: Action) -> Result<Workflow, CoreError> {
        match self.dispatch(action)? {
            ActionOutcome::WorkflowSaved { workflow } => Ok(*workflow),
            other => panic!("unexpected outcome {other:?}"),
        }
    }
}

fn saved(outcome: Result<ActionOutcome, CoreError>) -> Workflow {
    match outcome.unwrap() {
        ActionOutcome::WorkflowSaved { workflow } => *workflow,
        other => panic!("unexpected outcome {other:?}"),
    }
}

pub(super) fn edge(from: &str, port: &str, to: &str) -> WorkflowEdge {
    WorkflowEdge {
        id: format!("{from}:{port}->{to}"),
        from: from.to_owned(),
        port: port.to_owned(),
        to: to.to_owned(),
    }
}

/// The starter graph with its trigger led to its end: ready to enable.
pub(super) fn connected(workflow: &Workflow) -> WorkflowDefinition {
    let mut definition = workflow.definition.clone();
    let from = definition.nodes.first().unwrap().id.clone();
    let to = definition.nodes.get(1).unwrap().id.clone();
    definition.edges = vec![edge(&from, "next", &to)];
    definition
}

fn repository(h: &mut Harness) -> RepositoryId {
    h.register("https://github.com/acme/widgets.git")
}

#[test]
fn a_definition_survives_storage_exactly() {
    let mut h = harness();
    let repo = repository(&mut h);
    for example in examples() {
        let workflow = h.create_workflow(Some(repo));
        let mut definition: WorkflowDefinition =
            serde_json::from_value(example.definition.clone()).unwrap();
        // An edit reads back exactly as it was written.
        assert_eq!(
            serde_json::to_value(&definition).unwrap(),
            example.definition
        );
        definition.id = workflow.definition.id;
        definition.repository_ids = vec![repo];

        let edited = h
            .workflow_action(Action::EditWorkflow {
                expected_revision: workflow.revision,
                definition: definition.clone(),
            })
            .unwrap();

        assert_eq!(edited.definition, definition);
        let view = h.core.workflow(definition.id).unwrap();
        assert_eq!(view.workflow.definition, definition);
        // These fixtures describe pure graph checks; source guarantees are tested separately.
        assert_eq!(
            serde_json::to_value(mergetray_core::workflows::validate(&definition)).unwrap(),
            example.problems
        );
    }
}

#[test]
fn an_enabled_workflow_stays_runnable_until_it_is_paused() {
    let mut h = harness();
    let repo = repository(&mut h);
    let workflow = h.create_workflow(Some(repo));
    let workflow_id = workflow.definition.id;
    let ready = connected(&workflow);
    let _edited = h
        .workflow_action(Action::EditWorkflow {
            expected_revision: workflow.revision,
            definition: ready.clone(),
        })
        .unwrap();
    let _enabled = h
        .workflow_action(Action::EnableWorkflow { workflow_id })
        .unwrap();

    let mut broken = ready.clone();
    broken.edges.clear();
    let error = h
        .dispatch(Action::EditWorkflow {
            expected_revision: workflow.revision + 1,
            definition: broken.clone(),
        })
        .unwrap_err();
    assert!(error.to_string().contains("Pause"), "{error}");

    let mut renamed = ready;
    renamed.name = "Renamed".to_owned();
    let edited = h
        .workflow_action(Action::EditWorkflow {
            expected_revision: workflow.revision + 1,
            definition: renamed,
        })
        .unwrap();
    assert_eq!(edited.state, WorkflowState::Enabled);

    let paused = h
        .workflow_action(Action::PauseWorkflow { workflow_id })
        .unwrap();
    assert_eq!(paused.state, WorkflowState::Paused);
    let drawn = h
        .workflow_action(Action::EditWorkflow {
            expected_revision: workflow.revision + 2,
            definition: broken,
        })
        .unwrap();
    assert!(drawn.definition.edges.is_empty());
    assert_eq!(drawn.state, WorkflowState::Paused);
}

/// The newest entry is this refusal, with the message the person saw.
fn assert_refusal_logged(h: &Harness, kind: &str, error: &CoreError) {
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, kind);
    assert_eq!(record.status, ActionStatus::Failed);
    assert_eq!(record.error.as_deref(), Some(error.to_string().as_str()));
}

pub(super) fn task_node(id: &str, instructions: String) -> WorkflowNode {
    WorkflowNode {
        id: id.to_owned(),
        label: id.to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::AgentTask {
            approval_level: None,
            prompt: None,
            task_definition_id: None,
            instructions,
            purpose: None,
            provider: None,
            continue_session: Some(false),
            session_from: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            model: None,
            effort: None,
            result_schema: None,
            outputs: vec![],
        },
    }
}

pub(super) fn scheduled(h: &Harness, repo: RepositoryId, nodes: Vec<WorkflowNode>) -> WorkflowId {
    let workflow = h.create_workflow(Some(repo));
    let mut definition = connected(&workflow);
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Schedule {
            schedule: mergetray_core::workflows::Schedule::Interval { minutes: 5 },
            time_zone: "UTC".to_owned(),
        },
        bindings: vec![],
    };
    let mut previous = "trigger".to_owned();
    definition.edges.clear();
    for node in nodes {
        definition.edges.push(edge(&previous, "next", &node.id));
        previous.clone_from(&node.id);
        definition.nodes.push(node);
    }
    definition.edges.push(edge(&previous, "next", "end"));
    let id = definition.id;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    id
}

#[test]
fn workflow_agent_can_resolve_without_a_branch_and_failures_reopen_the_stream() {
    use super::external_actions::{body, tool};
    use mergetray_core::external_actions::ControlServer;
    use mergetray_core::sessions::SessionState;
    use mergetray_core::workflows::WorkflowRunStatus;

    let h = harness();
    let fixture = h.register_clone("workflow-resolve");
    let socket = h.worktrees.path().join("workflow.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    for success in [true, false] {
        let gate = h.worktrees.path().join("workflow.script");
        let script = if success {
            format!("await {}", gate.display())
        } else {
            "hang".to_owned()
        };
        let id = scheduled(&h, fixture.repository, vec![task_node("task", script)]);
        h.clock.advance_millis(5 * 60 * 1000);
        assert_eq!(h.core.run_workflows().admitted, 1);
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        let stream = run.stream_id.unwrap();
        let session_id = run.steps.last().unwrap().session_id.unwrap();
        let waiting = h.wait_for_state(session_id, SessionState::Working);
        let params = sessions::thread_start_params(&waiting.summary.session);
        let token = &external_actions::read_thread_token(&params);
        let _resolved = body(&tool(
            &socket,
            token,
            "resolve_stream",
            &serde_json::json!({}),
        ));
        assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
        if success {
            std::fs::write(&gate, "reply Complete").unwrap();
        } else {
            let _stopped = h.dispatch(Action::InterruptSession { session_id }).unwrap();
        }
        let expected = if success {
            WorkflowRunStatus::Succeeded
        } else {
            WorkflowRunStatus::Interrupted
        };
        wait_until("resolved workflow settles", || {
            let _pass = h.core.run_workflows();
            h.core.workflow(id).unwrap().runs[0].status == expected
        });
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(run.needs_attention, !success);
        assert_eq!(
            h.detail(stream).summary.stream.attention,
            if success {
                Attention::Done
            } else {
                Attention::Active
            }
        );
        let _paused = h
            .dispatch(Action::PauseWorkflow { workflow_id: id })
            .unwrap();
    }
}

#[test]
fn workflow_runner_renders_results_and_keeps_one_stream_and_durable_steps() {
    use mergetray_core::workflows::{DirectActionKind, WorkflowRunStatus};
    let h = harness();
    let fixture = h.register_clone("workflow-results");
    let mut first = task_node(
        "first",
        tasks::contract(r#"{"ok":true}"#, "completed", false),
    );
    if let NodeBody::AgentTask {
        result_schema,
        outputs,
        ..
    } = &mut first.body
    {
        *result_schema = Some(tasks::result_schema().to_string());
        *outputs = vec!["ok".to_owned()];
    }
    let id = scheduled(
        &h,
        fixture.repository,
        vec![
            first,
            task_node("second", "reply Result {{ ok }}".to_owned()),
            WorkflowNode {
                id: "done".to_owned(),
                label: "Done".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::DirectAction {
                    action: DirectActionKind::MarkStreamDone,
                },
            },
        ],
    );
    h.clock.advance_millis(5 * 60 * 1000);
    assert_eq!(h.core.run_workflows().admitted, 1);
    wait_until("workflow completes", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Succeeded
    });
    let view = h.core.workflow(id).unwrap();
    let run = &view.runs[0];
    assert_eq!(run.variables["ok"], serde_json::json!(true));
    assert_eq!(
        run.steps
            .iter()
            .map(|step| step.node_id.as_str())
            .collect::<Vec<_>>(),
        ["trigger", "first", "second", "done", "end"]
    );
    let stream = run.stream_id.unwrap();
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
    let sessions = &h.detail(stream).sessions;
    assert_eq!(sessions.len(), 2);
    let second = sessions
        .iter()
        .find(|session| session.session.title == "second")
        .unwrap();
    let Some(mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. }) =
        &second.session.task
    else {
        panic!("expected task snapshot")
    };
    assert!(snapshot.prompt.contains("Result true"));
    assert!(
        h.log("advance_workflow_run")
            .iter()
            .all(|log| log.actor == ActorKind::Automation && log.status == ActionStatus::Succeeded)
    );
    let log = h.log("set_attention");
    assert_eq!(log[0].actor, ActorKind::Automation);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(h.core.run_workflows().admitted, 0);
}

#[test]
fn task_failures_take_the_failed_port() {
    use mergetray_core::workflows::WorkflowRunStatus;
    let h = harness();
    let fixture = h.register_clone("workflow-failures");
    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "fail".to_owned())],
    );
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.edges.push(edge("task", "failed", "end"));
    h.edit_current(definition);
    h.clock.advance_millis(5 * 60 * 1000);
    wait_until("failure port reaches end", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].steps[1].status,
        mergetray_core::workflows::WorkflowStepStatus::Failed
    );
}

#[test]
fn workflow_deliveries_bind_literals_once_and_runs_survive_restart() {
    use mergetray_core::workflows::WorkflowRunStatus;
    let mut h = harness();
    let database = h.worktrees.path().join("workflows.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-events");
    let target = h.create("Bound target", Some(fixture.repository), None);
    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    let source = h.first_source(trigger.id);
    let workflow = h.create_workflow(Some(fixture.repository));
    let mut definition = connected(&workflow);
    definition.target = WorkflowTarget::Stream { stream_id: target };
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Webhook {
            trigger_id: Some(trigger.id),
        },
        bindings: vec!["alert_name".to_owned()],
    };
    definition
        .nodes
        .push(task_node("task", "reply {{ alert_name }}".to_owned()));
    definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
    let id = definition.id;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    let headers = std::collections::BTreeMap::from([(
        "Authorization".to_owned(),
        format!("Bearer {}", triggers::SECRET),
    )]);
    let body = r#"{"status":"firing","groupKey":"wf-1","alerts":[{"labels":{"alertname":"{{ literal }}"}}]}"#;
    let _delivered = h.deliver(&source, headers.clone(), body);
    let _duplicate = h.deliver(&source, headers, body);
    let _pass = h.core.run_workflows();
    wait_until("delivery workflow finishes", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    let before = h.core.workflow(id).unwrap().runs;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].stream_id, Some(target));
    let Some(mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. }) =
        h.detail(target).sessions[0].session.task.clone()
    else {
        panic!("expected task snapshot")
    };
    assert!(snapshot.prompt.contains("{{ literal }}"));
    tasks::reopen(&mut h, &database);
    assert_eq!(h.core.workflow(id).unwrap().runs, before);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 1);

    // A claimed task is interrupted, never replayed on restart.
    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("hang", "hang".to_owned())],
    );
    h.clock.advance_millis(5 * 60 * 1000);
    let _pass = h.core.run_workflows();
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].status,
        WorkflowRunStatus::Running
    );
    tasks::reopen(&mut h, &database);
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(run.status, WorkflowRunStatus::Interrupted);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 1);
}

#[test]
fn workflow_direct_actions_use_core_dispatch_and_log_effect_failures() {
    use mergetray_core::workflows::{DirectActionKind, WorkflowRunStatus};
    let h = harness();
    let fixture = h.register_clone("workflow-direct");
    let stream = h.create("PR target", Some(fixture.repository), None);
    let _pull = h.open_pr(stream, "PR target").unwrap();
    let schema = serde_json::json!({"type":"object","properties":{"comment":{"type":"string"},"reviewers":{"type":"array","items":{"type":"string"}}},"required":["comment","reviewers"],"additionalProperties":false});
    let output = serde_json::json!({"comment":"Ready for review","reviewers":["alice"]});
    let script = serde_json::json!({"schema":schema,"output":output.to_string(),"status":"completed","commentary":false});
    let mut task = task_node("task", format!("contract {script}"));
    if let NodeBody::AgentTask {
        result_schema,
        outputs,
        ..
    } = &mut task.body
    {
        *result_schema = Some(schema.to_string());
        *outputs = vec!["comment".to_owned(), "reviewers".to_owned()];
    }
    let mut nodes = vec![task];
    for (id, action) in [
        ("comment", DirectActionKind::CommentOnPullRequest),
        ("review", DirectActionKind::RequestReview),
    ] {
        nodes.push(WorkflowNode {
            id: id.to_owned(),
            label: id.to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::DirectAction { action },
        });
    }
    let id = scheduled(&h, fixture.repository, nodes);
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.target = WorkflowTarget::Stream { stream_id: stream };
    h.edit_current(definition);
    h.clock.advance_millis(5 * 60 * 1000);
    wait_until("direct PR actions finish", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    assert_eq!(
        *h.github.pull_comments.lock().unwrap(),
        [(1, "Ready for review".to_owned())]
    );
    assert_eq!(
        *h.github.review_requests.lock().unwrap(),
        [(1, vec!["alice".to_owned()])]
    );
    for kind in ["comment_on_pull_request", "request_review"] {
        let log = h.log(kind);
        assert_eq!(log[0].actor, ActorKind::Automation);
        assert_eq!(log[0].status, ActionStatus::Succeeded);
    }
    let id = scheduled(
        &h,
        fixture.repository,
        vec![WorkflowNode {
            id: "retire".to_owned(),
            label: "Retire".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::DirectAction {
                action: DirectActionKind::RetireWorktree,
            },
        }],
    );
    h.clock.advance_millis(5 * 60 * 1000);
    let _pass = h.core.run_workflows();
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].status,
        WorkflowRunStatus::Failed
    );
    let log = h.log("retire_environment");
    assert_eq!(log[0].actor, ActorKind::Automation);
    assert_eq!(log[0].status, ActionStatus::Failed);
}

#[test]
fn stuck_workflows_expire_without_consuming_the_failed_port() {
    use mergetray_core::sessions::SessionState;
    use mergetray_core::workflows::WorkflowRunStatus;
    for script in ["hang", "ask_async finish", "run git push origin HEAD"] {
        let h = harness();
        let fixture = h.register_clone("workflow-stopping");
        let first = scheduled(
            &h,
            fixture.repository,
            vec![task_node("task", script.to_owned())],
        );
        let second = scheduled(
            &h,
            fixture.repository,
            vec![task_node("task", "hang".to_owned())],
        );
        let mut definition = h.core.workflow(first).unwrap().workflow.definition;
        definition.edges.push(edge("task", "failed", "end"));
        h.edit_current(definition);
        h.clock.advance_millis(5 * 60 * 1000);
        let _pass = h.core.run_workflows();
        let run = h.core.workflow(first).unwrap().runs.remove(0);
        let session_id = run.steps.last().unwrap().session_id.unwrap();
        let expected = match script {
            "hang" => SessionState::Working,
            "ask_async finish" => SessionState::WaitingForInput,
            _ => SessionState::WaitingForApproval,
        };
        let _waiting = h.wait_for_state(session_id, expected);
        let _paused = h
            .dispatch(Action::PauseWorkflow { workflow_id: first })
            .unwrap();
        let _paused = h
            .dispatch(Action::PauseWorkflow {
                workflow_id: second,
            })
            .unwrap();
        let queued = scheduled(&h, fixture.repository, vec![]);
        h.clock.advance_millis(5 * 60 * 1000);
        let _pass = h.core.run_workflows();
        assert_eq!(
            h.core.workflow(queued).unwrap().runs[0].status,
            WorkflowRunStatus::Queued
        );
        let queued_run = h.core.workflow(queued).unwrap().runs[0].id;
        h.clock
            .advance_millis(mergetray_core::workflows::RUN_DEADLINE_MILLIS);
        let _pass = h.core.run_workflows();
        wait_until(
            &format!("expired sessions release their slots ({script})"),
            || {
                let _pass = h.core.run_workflows();
                h.core
                    .workflow(first)
                    .unwrap()
                    .runs
                    .iter()
                    .find(|current| current.id == run.id)
                    .unwrap()
                    .status
                    == WorkflowRunStatus::Interrupted
                    && h.core.workflow(queued).unwrap().runs.iter().any(|current| {
                        current.id == queued_run && current.status == WorkflowRunStatus::Succeeded
                    })
            },
        );
        let run = h
            .core
            .workflow(first)
            .unwrap()
            .runs
            .into_iter()
            .find(|current| current.id == run.id)
            .unwrap();
        assert_eq!(run.cursor, "task");
        let _stopped = h.wait_for_state(session_id, SessionState::Interrupted);
        assert_eq!(h.log("expire_workflow_run").len(), 2);
        assert!(
            h.log("expire_workflow_run")
                .iter()
                .all(|record| record.actor == ActorKind::Automation
                    && record.status == ActionStatus::Succeeded)
        );
    }
}

#[test]
fn chosen_tasks_keep_their_parameters_and_observation_policy() {
    use mergetray_core::sessions::ExecutionPolicy;
    use mergetray_core::tasks::TaskParameter;
    use mergetray_core::workflows::WorkflowRunStatus;
    let h = harness();
    let fixture = h.register_clone("workflow-task-contract");
    let stream = h.create("Target title", Some(fixture.repository), None);
    let pull = h.open_pr(stream, "Target PR").unwrap();
    let policy = ExecutionPolicy::Observation {
        tools: h.core.observation_tools().unwrap(),
    };
    let mut node = task_node("task", "reply {{stream_title}} {{pr_url}}".to_owned());
    if let NodeBody::AgentTask {
        prompt,
        execution_policy,
        ..
    } = &mut node.body
    {
        *prompt = Some(mergetray_core::prompts::PromptSettings {
            context: None,
            plain_text: false,
            parameters: vec![TaskParameter::StreamTitle, TaskParameter::PrUrl],
            result_schema: None,
        });
        *execution_policy = policy.clone();
    }
    let workflow = h.create_workflow(Some(fixture.repository));
    let mut definition = connected(&workflow);
    definition.target = WorkflowTarget::Stream { stream_id: stream };
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Schedule {
            schedule: mergetray_core::workflows::Schedule::Interval { minutes: 60 },
            time_zone: "UTC".to_owned(),
        },
        bindings: vec![],
    };
    definition.nodes.push(node);
    definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
    let id = definition.id;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    h.clock.advance_millis(HOUR);
    wait_until("chosen task completes", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    let session = h.detail(stream).sessions[0].session.clone();
    assert_eq!(session.execution_policy, policy);
    // Named after its step, not cut from the prompt.
    assert_eq!(session.title, "task");
    let params = sessions::thread_start_params(&session);
    assert_eq!(params["sandbox"], "read-only");
    let mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. } = session.task.unwrap()
    else {
        panic!("expected task snapshot")
    };
    assert_eq!(snapshot.definition.execution_policy, policy);
    assert!(snapshot.prompt.contains(&pull.snapshot.url));
    assert!(snapshot.prompt.contains("Target title"));
    assert!(!snapshot.prompt.contains("save_workflow_memory"));
    let error = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::SaveWorkflowMemory {
                session_id: session.id,
                did: "forbidden".to_owned(),
                takeaway: String::new(),
                learned: String::new(),
                next_step: None,
            },
        )
        .unwrap_err();
    assert!(error.to_string().contains("Observation sessions"));
}

#[test]
fn workflow_variables_are_derived_from_sources_and_guaranteed_results() {
    let mut h = harness();
    let repo = repository(&mut h);
    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    for (source, bindings, variable, valid) in [
        (
            WorkflowTriggerSource::PullRequestMerged,
            vec![],
            "pull_request_number",
            true,
        ),
        (
            WorkflowTriggerSource::Webhook {
                trigger_id: Some(trigger.id),
            },
            vec![],
            "alert_name",
            true,
        ),
        (
            WorkflowTriggerSource::Webhook {
                trigger_id: Some(trigger.id),
            },
            vec!["foo".to_owned()],
            "foo",
            false,
        ),
    ] {
        let workflow = h.create_workflow(Some(repo));
        let mut definition = connected(&workflow);
        definition.nodes.first_mut().unwrap().body = NodeBody::Trigger { source, bindings };
        definition
            .nodes
            .push(task_node("task", format!("reply {{{{{variable}}}}}")));
        definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
        let id = definition.id;
        h.edit_current(definition);
        assert_eq!(
            h.dispatch(Action::EnableWorkflow { workflow_id: id })
                .is_ok(),
            valid,
            "{variable}"
        );
        if variable == "alert_name" {
            let error = h
                .edit_trigger(trigger.id, triggers::named("Renamed"))
                .unwrap_err();
            assert!(error.to_string().contains("alert_name"), "{error}");
            assert_refusal_logged(&h, "edit_trigger", &error);
            assert_eq!(h.core.list_triggers().unwrap()[0].trigger, trigger);
            assert!(h.core.workflow(id).unwrap().problems.is_empty());
            let mut renamed = trigger.definition.clone();
            renamed.name = "Renamed".to_owned();
            let _renamed = h.edit_trigger(trigger.id, renamed).unwrap();
            let _paused = h
                .dispatch(Action::PauseWorkflow { workflow_id: id })
                .unwrap();
            let _edited = h
                .edit_trigger(trigger.id, triggers::named("Renamed"))
                .unwrap();
            assert!(
                h.dispatch(Action::EnableWorkflow { workflow_id: id })
                    .is_err()
            );
        }
    }
    for schema in [None, Some(tasks::result_schema().to_string())] {
        let workflow = h.create_workflow(Some(repo));
        let mut definition = connected(&workflow);
        let mut node = task_node("task", "reply output".to_owned());
        if let NodeBody::AgentTask {
            outputs,
            result_schema,
            ..
        } = &mut node.body
        {
            *outputs = vec!["foo".to_owned()];
            *result_schema = schema;
        }
        definition.nodes.push(node);
        definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
        let id = definition.id;
        h.edit_current(definition);
        let error = h
            .dispatch(Action::EnableWorkflow { workflow_id: id })
            .unwrap_err();
        assert!(error.to_string().contains("foo"), "{error}");
    }
}

#[test]
fn workflow_cancellation_stops_active_sessions_and_queued_runs() {
    use mergetray_core::workflows::WorkflowRunStatus;
    let h = harness();
    let fixture = h.register_clone("workflow-cancel");
    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "hang".to_owned())],
    );
    h.clock.advance_millis(5 * 60 * 1000);
    let _pass = h.core.run_workflows();
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    let session_id = run.steps.last().unwrap().session_id.unwrap();
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun { run_id: run.id })
        .unwrap();
    wait_until("workflow cancellation settles", || {
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Cancelled
    });
    let _interrupted = h.wait_for_state(
        session_id,
        mergetray_core::sessions::SessionState::Interrupted,
    );
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(run.cursor, "task");
    assert_eq!(h.log("cancel_workflow_run")[0].actor, ActorKind::Human);
    assert_eq!(
        h.log("cancel_workflow_run")[0].status,
        ActionStatus::Succeeded
    );
    let error = h
        .dispatch(Action::CancelWorkflowRun { run_id: run.id })
        .unwrap_err();
    assert_refusal_logged(&h, "cancel_workflow_run", &error);
    h.clock.advance_millis(5 * 60 * 1000);
    let _admitted = h
        .core
        .dispatch(
            Actor::Automation,
            Action::AdmitWorkflowRun { workflow_id: id },
        )
        .unwrap();
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun { run_id: run.id })
        .unwrap();
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].status,
        WorkflowRunStatus::Cancelled
    );
    assert!(h.core.workflow(id).unwrap().runs[0].steps.is_empty());
}

#[test]
fn archiving_a_stream_cancels_the_workflow_run_working_in_it() {
    use mergetray_core::workflows::WorkflowRunStatus;
    let h = harness();
    let fixture = h.register_clone("workflow-archive");
    let stream = h.create("Target", Some(fixture.repository), None);
    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "hang".to_owned())],
    );
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.target = WorkflowTarget::Stream { stream_id: stream };
    h.edit_current(definition);
    h.clock.advance_millis(5 * 60 * 1000);
    let _pass = h.core.run_workflows();
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(run.stream_id, Some(stream));
    let session_id = run.steps.last().unwrap().session_id.unwrap();
    let _working = h.wait_for_state(session_id, mergetray_core::sessions::SessionState::Working);

    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    wait_until("the run is cancelled", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Cancelled
    });
    let _interrupted = h.wait_for_state(
        session_id,
        mergetray_core::sessions::SessionState::Interrupted,
    );
}

fn manual_run(
    h: &Harness,
    id: WorkflowId,
    request: &str,
) -> mergetray_core::workflows::WorkflowRun {
    let ActionOutcome::WorkflowRunUpdated { run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: id,
            request_id: request.to_owned(),
        })
        .unwrap()
    else {
        panic!("expected run")
    };
    *run
}

#[test]
fn people_can_run_drafts_and_manual_triggers_once_per_request_and_retry_the_snapshot() {
    use mergetray_core::workflows::RunTrigger;
    use mergetray_core::workflows::WorkflowRunStatus;
    let h = harness();
    let fixture = h.register_clone("manual-workflow");
    let workflow = h.create_workflow(Some(fixture.repository));
    let id = workflow.definition.id;
    let error = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: id,
            request_id: "invalid".to_owned(),
        })
        .unwrap_err();
    assert!(error.to_string().contains("Connect"), "{error}");
    assert_refusal_logged(&h, "run_workflow_now", &error);
    let mut definition = connected(&workflow);
    definition.nodes[0].body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    definition.nodes.push(task_node("task", "fail".to_owned()));
    definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
    h.edit_current(definition);
    let run = manual_run(&h, id, "manual");
    assert_eq!(manual_run(&h, id, "manual").id, run.id);
    assert_eq!(run.trigger, RunTrigger::Manual);
    wait_until("draft run fails", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Failed
    });
    let original = h.core.workflow(id).unwrap().runs.remove(0);
    let mut definition = original.definition.clone();
    definition.nodes[2] = task_node("task", "reply changed".to_owned());
    h.edit_current(definition);
    let retry_action = Action::RetryWorkflowRun {
        run_id: run.id,
        request_id: "retry".to_owned(),
    };
    let ActionOutcome::WorkflowRunUpdated { run: retry } =
        h.dispatch(retry_action.clone()).unwrap()
    else {
        panic!("retry")
    };
    assert_eq!(retry.definition, original.definition);
    assert_eq!(retry.tasks, original.tasks);
    assert_eq!(retry.stream_id, original.stream_id);
    assert_eq!(retry.retry_of, Some(original.id));
    assert_eq!(retry.trigger, RunTrigger::Retry);
    assert!(original.needs_attention && !retry.needs_attention && retry.result.is_none());
    let ActionOutcome::WorkflowRunUpdated { run: repeated } = h.dispatch(retry_action).unwrap()
    else {
        panic!("retry")
    };
    assert_eq!(repeated.id, retry.id);
    assert!(
        h.dispatch(Action::RetryWorkflowRun {
            run_id: retry.id,
            request_id: "active".to_owned()
        })
        .is_err()
    );
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun { run_id: retry.id })
        .unwrap();
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    let enabled = manual_run(&h, id, "enabled");
    assert_eq!(enabled.status, WorkflowRunStatus::Queued);
    let _archived = h
        .dispatch(Action::ArchiveWorkflow { workflow_id: id })
        .unwrap();
    assert!(
        h.dispatch(Action::RunWorkflowNow {
            workflow_id: id,
            request_id: "archived".to_owned()
        })
        .is_err()
    );
    let _pass = h.core.run_workflows();
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].status,
        WorkflowRunStatus::Cancelled
    );
    assert!(
        h.core
            .dispatch(
                Actor::Automation,
                Action::RunWorkflowNow {
                    workflow_id: id,
                    request_id: "actor".to_owned()
                }
            )
            .is_err()
    );
    assert!(
        h.log("retry_workflow_run")
            .iter()
            .any(|entry| entry.status == ActionStatus::Succeeded)
    );
    assert_eq!(h.log("run_workflow_now")[1].actor, ActorKind::Human);
}

#[test]
fn workflow_failures_pause_with_a_reason_and_resume_starts_a_fresh_streak() {
    use mergetray_core::workflows::{WorkflowFailurePolicy, WorkflowRunStatus};
    for policy in [
        WorkflowFailurePolicy::PauseAfterFailures,
        WorkflowFailurePolicy::KeepEnabled,
    ] {
        let h = harness();
        let fixture = h.register_clone("workflow-failure-policy");
        let id = scheduled(
            &h,
            fixture.repository,
            vec![task_node("task", "fail".to_owned())],
        );
        let mut definition = h.core.workflow(id).unwrap().workflow.definition;
        assert_eq!(
            definition.failure_policy,
            WorkflowFailurePolicy::PauseAfterFailures
        );
        definition.failure_policy = policy;
        h.edit_current(definition);
        for attempt in 0..3 {
            h.clock.advance_millis(5 * 60 * 1000);
            wait_until("failure settles", || {
                let _pass = h.core.run_workflows();
                let runs = h.core.workflow(id).unwrap().runs;
                runs.len() == attempt + 1 && runs[0].status == WorkflowRunStatus::Failed
            });
        }
        let view = h.core.workflow(id).unwrap();
        assert!(view.runs[0].detail.is_some());
        if policy == WorkflowFailurePolicy::PauseAfterFailures {
            assert_eq!(view.workflow.state, WorkflowState::Paused);
            assert!(view.workflow.state_reason.unwrap().contains("3 runs"));
            assert!(view.next_due_at.is_none());
            let _enabled = h
                .dispatch(Action::EnableWorkflow { workflow_id: id })
                .unwrap();
            assert!(h.core.workflow(id).unwrap().workflow.state_reason.is_none());
            h.clock.advance_millis(5 * 60 * 1000);
            wait_until("resumed failure settles", || {
                let _pass = h.core.run_workflows();
                h.core.workflow(id).unwrap().runs.len() == 4
                    && h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Failed
            });
        }
        assert_eq!(
            h.core.workflow(id).unwrap().workflow.state,
            WorkflowState::Enabled
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one workflow run checks results, dismissal, later answers and restart"
)]
fn workflow_results_wait_for_review_and_dismissal_survives_restart() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-review.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-review");
    for (requires_review, outcome, needs_attention) in [
        (false, EndOutcome::Succeeded, false),
        (true, EndOutcome::Succeeded, true),
        (false, EndOutcome::Attention, true),
        (false, EndOutcome::Failed, true),
    ] {
        let id = scheduled(
            &h,
            fixture.repository,
            vec![task_node("task", "reply Findings to review".to_owned())],
        );
        let mut definition = h.core.workflow(id).unwrap().workflow.definition;
        definition.requires_review = requires_review;
        definition
            .nodes
            .iter_mut()
            .find(|node| node.id == "end")
            .unwrap()
            .body = NodeBody::End {
            outcome,
            resolve_stream: true,
            handoff: None,
        };
        h.edit_current(definition);
        h.clock.advance_millis(5 * 60 * 1000);
        wait_until("workflow result", || {
            let _pass = h.core.run_workflows();
            h.core
                .workflow(id)
                .unwrap()
                .runs
                .first()
                .is_some_and(|run| run.finished_at.is_some())
        });
        let view = h.core.workflow(id).unwrap();
        let run = &view.runs[0];
        assert_eq!(run.needs_attention, needs_attention);
        assert_eq!(run.result.as_deref(), Some("Findings to review"));
        assert_eq!(view.attention_count, u32::from(needs_attention));
        let listed = h.core.list_workflows().unwrap();
        assert_eq!(
            listed
                .iter()
                .find(|view| view.workflow.definition.id == id)
                .unwrap()
                .attention_count,
            view.attention_count
        );
        let stream = run.stream_id.unwrap();
        let summary = h.detail(stream).summary;
        assert_eq!(
            summary
                .status
                .pending_actions
                .iter()
                .any(|pending| pending.rule == RuleId::WorkflowResult),
            needs_attention
        );
        assert_eq!(summary.status.in_inbox, needs_attention);
        if needs_attention {
            assert_eq!(summary.readiness.rule, RuleId::WorkflowResult);
            // A later conversation must neither replace the saved result nor be dismissed with it.
            if requires_review {
                assert_workflow_result_survives_follow_up(&h, run);
            }
            let _reviewed = h
                .dispatch(Action::ReviewWorkflowRun { run_id: run.id })
                .unwrap();
            let _again = h
                .dispatch(Action::ReviewWorkflowRun { run_id: run.id })
                .unwrap();
            let reviewed = h.core.workflow(id).unwrap();
            assert!(!reviewed.runs[0].needs_attention);
            assert!(reviewed.runs[0].reviewed_at.is_some());
            assert_eq!(reviewed.runs[0].status, run.status);
            assert_eq!(reviewed.attention_count, 0);
            let summary = h.detail(stream).summary;
            // Only the later conversation's own answer is left to handle.
            let rules: Vec<_> = summary
                .status
                .pending_actions
                .iter()
                .map(|pending| pending.rule)
                .collect();
            let later_answer: &[RuleId] = if requires_review {
                &[RuleId::SessionFinished]
            } else {
                &[]
            };
            assert_eq!(rules, later_answer);
            assert_eq!(summary.unread_sources.len(), usize::from(requires_review));
            assert_ne!(summary.readiness.rule, RuleId::WorkflowResult);
            assert_eq!(
                h.log("review_workflow_run")[0].status,
                ActionStatus::Succeeded
            );
            tasks::reopen(&mut h, &database);
            assert_eq!(h.core.workflow(id).unwrap().runs, reviewed.runs);
            assert!(
                h.detail(stream)
                    .summary
                    .status
                    .pending_actions
                    .iter()
                    .all(|pending| pending.rule != RuleId::WorkflowResult)
            );
        }
        let _paused = h
            .dispatch(Action::PauseWorkflow { workflow_id: id })
            .unwrap();
    }
}

#[test]
fn workflow_memory_uses_the_session_bridge_and_survives_restart_with_ten_notes() {
    use mergetray_core::external_actions::ControlServer;
    use mergetray_core::workflows::WorkflowRunStatus;
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-memory.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-memory");
    let other_fixture = h.register_clone("workflow-memory-other");
    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "hang".to_owned())],
    );
    // Every run here is interrupted, which the default policy would pause on.
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.failure_policy = mergetray_core::workflows::WorkflowFailurePolicy::KeepEnabled;
    definition.repository_ids = vec![other_fixture.repository];
    h.edit_current(definition.clone());
    let socket = h.worktrees.path().join("workflow.control.sock");
    for index in -1..11 {
        if index == 0 {
            definition.repository_ids = vec![fixture.repository];
            h.edit_current(definition.clone());
        }
        let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
        h.clock.advance_millis(5 * 60 * 1000);
        let _pass = h.core.run_workflows();
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        let session_id = run.steps.last().unwrap().session_id.unwrap();
        let session = h.core.session_detail(session_id).unwrap().summary.session;
        if index == 0 {
            let Some(mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. }) =
                &session.task
            else {
                panic!("missing workflow task")
            };
            assert!(!snapshot.prompt.contains("Worked on item -1"));
        }
        let params = sessions::thread_start_params(&session);
        let token = &external_actions::read_thread_token(&params);
        let next_step = (index != 10).then_some("Verify tomorrow");
        let note = serde_json::json!({ "did": format!("Worked on item {index}"), "takeaway": "  Check\nagain  ", "learned": "Source changes", "nextStep": next_step });
        let saved = external_actions::tool(&socket, token, "save_workflow_memory", &note);
        assert_ne!(
            saved["result"]["isError"],
            serde_json::json!(true),
            "{saved}"
        );
        // Calls replace this run's note and share automation validation and actor limits.
        let _replaced = external_actions::tool(&socket, token, "save_workflow_memory", &note);
        if index == 0 {
            assert_workflow_memory_guards(&h, &socket, token, &run);
        }
        let _stopped = h.dispatch(Action::InterruptSession { session_id }).unwrap();
        wait_until("memory run stops", || {
            h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Interrupted
        });
        let rejected = external_actions::tool(&socket, token, "save_workflow_memory", &note);
        assert_eq!(rejected["result"]["isError"], true);
        drop(server);
    }
    let memory = h.core.workflow(id).unwrap().memory;
    assert_eq!(memory.len(), 11);
    assert_eq!(memory[0].did, "Worked on item 10");
    assert_eq!(memory[0].next_step, None);
    assert_eq!(memory[9].did, "Worked on item 1");
    assert_eq!(memory.last().unwrap().did, "Worked on item -1");
    assert_eq!(memory[0].takeaway, "Check again");
    let mut edited = h.core.workflow(id).unwrap().workflow.definition;
    edited.name = "Renamed workflow".to_owned();
    h.edit_current(edited);
    let other = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "hang".to_owned())],
    );
    assert!(h.core.workflow(other).unwrap().memory.is_empty());
    tasks::reopen(&mut h, &database);
    assert_eq!(h.core.workflow(id).unwrap().memory, memory);
    assert_memory_deletion(&mut h, id, &database);

    h.clock.advance_millis(5 * 60 * 1000);
    let _pass = h.core.run_workflows();
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    let session_id = run.steps.last().unwrap().session_id.unwrap();
    let detail = h.core.session_detail(session_id).unwrap();
    let Some(mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. }) =
        detail.summary.session.task
    else {
        panic!("missing workflow task")
    };
    let prompt = &snapshot.prompt;
    assert!(!prompt.contains("Worked on item 10"));
    assert!(prompt.contains("Worked on item 9"));
    assert!(prompt.contains("Next step: Verify tomorrow"));
    assert!(!prompt.contains("Worked on item 0"));
    let _stopped = h.dispatch(Action::InterruptSession { session_id }).unwrap();
    assert!(
        h.log("save_workflow_memory")
            .iter()
            .any(|log| log.actor == ActorKind::Agent && log.status == ActionStatus::Succeeded)
    );
}

fn assert_memory_deletion(h: &mut Harness, id: WorkflowId, database: &Path) {
    let memory = h.core.workflow(id).unwrap().memory;
    let deleted = memory.first().unwrap().run_id;
    let _deleted = h
        .dispatch(Action::DeleteWorkflowMemory { run_id: deleted })
        .unwrap();
    assert_eq!(
        h.core.workflow(id).unwrap().memory,
        memory.get(1..).unwrap()
    );
    assert!(
        h.dispatch(Action::DeleteWorkflowMemory { run_id: deleted })
            .is_err()
    );
    assert!(
        h.log("delete_workflow_memory")
            .iter()
            .any(|log| log.status == ActionStatus::Succeeded)
    );
    assert!(
        h.log("delete_workflow_memory")
            .iter()
            .any(|log| log.status == ActionStatus::Failed)
    );
    tasks::reopen(h, database);
    assert_eq!(
        h.core.workflow(id).unwrap().memory,
        memory.get(1..).unwrap()
    );
}

fn assert_workflow_memory_guards(
    h: &Harness,
    socket: &Path,
    token: &str,
    run: &mergetray_core::workflows::WorkflowRun,
) {
    let session_id = run.steps.last().unwrap().session_id.unwrap();
    h.enable_cross_stream_and_automation_mcp();
    let listed = external_actions::tool(socket, token, "list_workflows", &serde_json::json!({}));
    assert_ne!(
        listed.pointer("/result/isError"),
        Some(&serde_json::json!(true))
    );
    assert!(!listed.to_string().contains(&run.id.to_string()));
    for did in [String::new(), "x".repeat(401)] {
        let rejected = external_actions::tool(
            socket,
            token,
            "save_workflow_memory",
            &serde_json::json!({"did":did,"takeaway":"","learned":""}),
        );
        assert_eq!(
            rejected.pointer("/result/isError"),
            Some(&serde_json::json!(true))
        );
    }
    let error = h
        .dispatch(Action::ReviewWorkflowRun { run_id: run.id })
        .unwrap_err();
    assert_refusal_logged(h, "review_workflow_run", &error);
    let action = Action::SaveWorkflowMemory {
        session_id,
        did: "forbidden".to_owned(),
        takeaway: String::new(),
        learned: String::new(),
        next_step: None,
    };
    assert!(h.dispatch(action.clone()).is_err());
    let other = h.create("Other", Some(run.repository_id.unwrap()), None);
    let (other_session, _) = h.start_session(other, "hang").unwrap();
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: other_session.id
                },
                action
            )
            .is_err()
    );
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: other_session.id,
        })
        .unwrap();
}

fn assert_workflow_result_survives_follow_up(
    h: &Harness,
    run: &mergetray_core::workflows::WorkflowRun,
) {
    let _recreated = h
        .dispatch(Action::RecreateEnvironment {
            stream_id: run.stream_id.unwrap(),
        })
        .unwrap();
    let session_id = run.steps.iter().find_map(|step| step.session_id).unwrap();
    let _followup = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id,
            text: "reply Later conversation".to_owned(),
            spoken: false,
            files: vec![],
            model: None,
            effort: None,
        })
        .unwrap();
    let _idle = h.wait_for_state(session_id, mergetray_core::sessions::SessionState::Idle);
    assert_eq!(
        h.core
            .workflow(run.workflow_id)
            .unwrap()
            .runs
            .first()
            .unwrap()
            .result,
        run.result
    );
}

#[path = "workflow_trigger_stream.rs"]
mod trigger_stream;

#[path = "default_workflow_review.rs"]
mod default_review;

#[path = "workflow_attached.rs"]
mod attached;

#[path = "workflow_control_flow.rs"]
mod control_flow;

#[test]
fn archiving_a_handoff_target_is_refused_while_a_workflow_hands_off_to_it() {
    let h = harness();
    let fixture = h.register_clone("routine-handoff-archived");
    let semi_auto = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|wf| wf.definition.name == "Semi-automatic")
        .unwrap()
        .definition
        .id;
    let ActionOutcome::WorkflowSaved { workflow: copy } = h
        .dispatch(Action::CopyWorkflow {
            workflow_id: semi_auto,
        })
        .unwrap()
    else {
        panic!("expected copied workflow");
    };
    let target_id = copy.definition.id;
    let _approved = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: target_id,
            revision: copy.revision,
        })
        .unwrap();

    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "reply Done".to_owned())],
    );
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition
        .nodes
        .iter_mut()
        .find(|node| node.id == "end")
        .unwrap()
        .body = NodeBody::End {
        outcome: EndOutcome::Succeeded,
        resolve_stream: false,
        handoff: Some(mergetray_core::workflows::WorkflowHandoff::Workflow {
            workflow_id: target_id,
            node_id: None,
        }),
    };
    let routine_name = definition.name.clone();
    h.edit_current(definition);
    let handoff_from = || {
        h.core
            .attached_workflows()
            .unwrap()
            .into_iter()
            .find(|summary| summary.definition.id == target_id)
            .unwrap()
            .handoff_from
    };
    assert_eq!(handoff_from(), vec![routine_name.clone()]);

    let err = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: target_id,
        })
        .unwrap_err();
    assert!(
        err.to_string().contains(&routine_name),
        "expected the routine's name in the error, got: {err}"
    );
    assert_eq!(
        h.core.workflow(target_id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    // A paused routine would hand off again once it's resumed.
    let _paused = h
        .dispatch(Action::PauseWorkflow { workflow_id: id })
        .unwrap();
    let err = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: target_id,
        })
        .unwrap_err();
    assert!(
        err.to_string().contains(&routine_name),
        "expected the routine's name in the error, got: {err}"
    );

    let _routine_archived = h
        .dispatch(Action::ArchiveWorkflow { workflow_id: id })
        .unwrap();
    assert!(handoff_from().is_empty());
    let _archived = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: target_id,
        })
        .unwrap();
    assert_eq!(
        h.core.workflow(target_id).unwrap().workflow.state,
        WorkflowState::Archived
    );
}

/// Your own pull request that no agent has reviewed can get a review from
/// the shipped workflows: a person starts it, and it runs the workflow's own
/// review step.
#[test]
fn shipped_own_stream_workflows_offer_an_agent_review_on_the_pull_request() {
    let h = harness();
    for name in ["Manual", "Semi-automatic"] {
        let workflow = h
            .core
            .attached_workflows()
            .unwrap()
            .into_iter()
            .find(|wf| wf.definition.name == name)
            .unwrap();
        assert_eq!(
            workflow.approved_revision,
            Some(workflow.revision),
            "{name}"
        );
        let attached = workflow.definition.attached.as_ref().unwrap();
        let rule = attached
            .state_actions
            .iter()
            .find(|rule| rule.state == RuleId::PrAgentReviewNeeded)
            .unwrap_or_else(|| panic!("{name} has no Agent review rule"));
        assert_eq!(
            (rule.id.as_str(), rule.node.label.as_str(), rule.automatic),
            ("pr-agent-review", "Agent review", false),
            "{name}"
        );
        assert_eq!(rule.then_node, None, "{name}");
        let review = workflow
            .definition
            .nodes
            .iter()
            .find(|node| node.id == "review")
            .unwrap();
        assert_eq!(
            rule.node.body, review.body,
            "{name} runs its own review step"
        );
        let again = attached
            .state_actions
            .iter()
            .find(|rule| rule.state == RuleId::PrAgentReReviewNeeded)
            .unwrap_or_else(|| panic!("{name} has no Re-review rule"));
        assert_eq!(
            (
                again.id.as_str(),
                again.node.label.as_str(),
                again.automatic,
                again.then_node.as_deref()
            ),
            ("pr-agent-re-review", "Re-review", false, None),
            "{name}"
        );
        assert_eq!(again.node.body, review.body, "{name}");
        assert!(
            mergetray_core::workflows::validate(&workflow.definition).is_empty(),
            "{name}: {:?}",
            mergetray_core::workflows::validate(&workflow.definition)
        );
    }
}

#[test]
fn routine_end_hands_off_to_specific_step_and_starts_automatic_review() {
    let h = harness();
    let fixture = h.register_clone("routine-handoff-step");
    let semi_summary = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|wf| wf.definition.name == "Semi-automatic")
        .expect("shipped Semi-automatic workflow");
    let step_ids: Vec<&str> = semi_summary
        .handoff_steps
        .iter()
        .map(|step| step.id.as_str())
        .collect();
    assert!(step_ids.contains(&"planning"));
    assert!(step_ids.contains(&"build"));
    assert!(step_ids.contains(&"review"));
    assert!(step_ids.contains(&"open-pr"));
    assert!(!step_ids.contains(&"check"));
    assert!(!step_ids.contains(&"pr-check"));
    assert!(!step_ids.contains(&"merged"));
    assert!(!step_ids.contains(&"findings"));
    let semi_auto = semi_summary.definition.id;

    let id = scheduled(
        &h,
        fixture.repository,
        vec![task_node("task", "reply Implemented the fix".to_owned())],
    );
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition
        .nodes
        .iter_mut()
        .find(|node| node.id == "end")
        .unwrap()
        .body = NodeBody::End {
        outcome: EndOutcome::Succeeded,
        resolve_stream: false,
        handoff: Some(mergetray_core::workflows::WorkflowHandoff::Workflow {
            workflow_id: semi_auto,
            node_id: Some("review".to_owned()),
        }),
    };
    h.edit_current(definition);

    h.clock.advance_millis(5 * 60 * 1000);
    wait_until("routine handoff to review completes", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.finished_at.is_some())
    });

    let run = &h.core.workflow(id).unwrap().runs[0];
    assert_eq!(
        run.status,
        mergetray_core::workflows::WorkflowRunStatus::Succeeded
    );
    let stream_id = run.stream_id.expect("routine created a stream");
    let detail = h.detail(stream_id);
    assert_eq!(
        detail.stream_workflow.instance.map(|inst| inst.stage),
        Some(mergetray_core::stream_workflow::StreamWorkflowStage::Implement)
    );
    let stream_run = detail
        .attached_workflow
        .run
        .expect("stream workflow attached at review");
    assert_eq!(stream_run.workflow_id, semi_auto);
    assert!(
        stream_run.cursor.as_deref() == Some("review")
            || stream_run.steps.iter().any(|step| step.node_id == "review"),
        "expected stream workflow to start at review, cursor={:?}, steps={:?}",
        stream_run.cursor,
        stream_run.steps
    );

    // Next runner passes execute the automatic Agent review step without human input.
    wait_until("automatic review step runs", || {
        let _pass = h.core.run_workflows();
        h.detail(stream_id)
            .attached_workflow
            .run
            .is_some_and(|sr| sr.steps.iter().any(|step| step.node_id == "review"))
    });
}

fn run_scheduled_review_step(
    h: &Harness,
    repo: RepositoryId,
    stream: StreamId,
    number: u32,
) -> mergetray_core::sessions::Session {
    use mergetray_core::workflows::WorkflowRunStatus;
    let head = git_output(
        Path::new(&h.environment(stream).path),
        &["rev-parse", "HEAD"],
    );
    h.github
        .update_pull_request(number, |pr| head.trim().clone_into(&mut pr.head_sha));
    let _report = h.core.sync_pull_requests();
    let mut node = task_node("review", format!("reply Review #{number}"));
    if let NodeBody::AgentTask { purpose, .. } = &mut node.body {
        *purpose = Some(mergetray_core::prompts::AgentTaskKind::ReviewPullRequest);
    }
    "Agent review".clone_into(&mut node.label);
    let workflow = h.create_workflow(Some(repo));
    let mut definition = connected(&workflow);
    definition.target = WorkflowTarget::Stream { stream_id: stream };
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Schedule {
            schedule: mergetray_core::workflows::Schedule::Interval { minutes: 60 },
            time_zone: "UTC".to_owned(),
        },
        bindings: vec![],
    };
    definition.nodes.push(node);
    definition.edges = vec![
        edge("trigger", "next", "review"),
        edge("review", "next", "end"),
    ];
    let id = definition.id;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    h.clock.advance_millis(HOUR);
    wait_until("review step completes", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    h.detail(stream)
        .sessions
        .into_iter()
        .next()
        .unwrap()
        .session
}

#[test]
fn step_sessions_are_named_for_their_step_and_still_read_as_reviews() {
    let h = harness();
    let fixture = h.register_clone("workflow-step-title");
    let stream = h.create("Review title", Some(fixture.repository), None);
    let number = h.open_pr(stream, "Review title").unwrap().snapshot.number;
    let session = run_scheduled_review_step(&h, fixture.repository, stream, number);
    assert_eq!(session.title, "Agent review");
    // The ReviewPullRequest task, not the title, says which pull request it reviews.
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (
            RuleId::AgentReviewFinished,
            format!("Read Codex's review of #{number}").as_str()
        )
    );

    // Address review still finds it by that review task and hands its findings on.
    h.github.update_pull_request(number, |pr| {
        pr.changes_requested_by = vec!["bo".to_owned()];
        pr.changes_requested_on = vec![pr.head_sha.clone()];
        pr.review_decision = Some(ReviewDecision::ChangesRequested);
    });
    let _report = h.core.sync_pull_requests();
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrChangesRequested);
    let action_item = detail
        .attached_workflow
        .actions
        .iter()
        .find(|item| item.label == "Address review")
        .cloned()
        .expect("Address review state action");
    let mergetray_core::readiness::CallToAction::RunAction { action, .. } = action_item.action
    else {
        panic!("unexpected {action_item:?}");
    };
    let ActionOutcome::StreamRunUpdated { .. } = h.dispatch(*action).unwrap() else {
        panic!("stream run updated")
    };
    let _pass = h.core.run_workflows();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let step_session = run.steps.iter().find_map(|step| step.session_id).unwrap();
    let address = h.core.session_detail(step_session).unwrap().summary.session;
    assert_eq!(address.title, "Address review");
    let snapshot = address.task.as_ref().and_then(|task| match task {
        mergetray_core::prompts::AgentTask::Definition {
            snapshot: Some(snapshot),
            ..
        }
        | mergetray_core::prompts::AgentTask::AutomationTask { snapshot, .. } => Some(snapshot),
        _ => None,
    });
    let prompt = &snapshot.unwrap().prompt;
    assert!(
        prompt.contains(&format!(
            "Local review findings from Codex (session {}):",
            session.id
        )),
        "{prompt}"
    );
    assert!(h.session(session.id).summary.reviewed);
}
