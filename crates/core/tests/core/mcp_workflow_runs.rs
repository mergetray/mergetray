//! End-to-end tests for MCP workflow run controls, human-only review gates,
//! Full-access restrictions, and granular MCP capability scoping.

use super::external_actions::{body, mcp_request, read_thread_token, tool};
use super::workflows::{connected, edge, task_node};
use super::*;
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::{StreamRunId, WorkflowRunId};
use mergetray_core::sessions::{ApprovalLevel, ExecutionPolicy, SessionProvider, SessionState};
use mergetray_core::stream_workflow::WorkflowStage;
use mergetray_core::workflows::attached::{
    StepAgent, StreamRunChoice, StreamRunState, StreamStepStatus,
};
use mergetray_core::workflows::{
    AttachedNode, AttachedWorkflow, EndOutcome, NodeBody, ReviewChoice, WorkflowEdge, WorkflowNode,
    WorkflowRunStatus, WorkflowTarget, WorkflowTriggerSource,
};
use serde_json::json;
use std::collections::BTreeMap;

fn manual_routine(
    h: &Harness,
    repo: RepositoryId,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> WorkflowId {
    let workflow = h.create_workflow(Some(repo));
    let mut definition = connected(&workflow);
    "Release check".clone_into(&mut definition.name);
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    definition.nodes.extend(nodes);
    definition.edges = edges;
    let id = definition.id;
    h.edit_current(definition);
    id
}

fn enable_workflow(h: &Harness, workflow_id: WorkflowId) {
    let _enabled = h.dispatch(Action::EnableWorkflow { workflow_id }).unwrap();
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test verifies routine run, review gate inspection, cancel, retry, and Full-access/draft guards"
)]
fn agent_starts_inspects_cancels_and_retries_routines_while_review_gates_and_full_access_stay_human_only()
 {
    let h = harness();
    h.set_automatic_full_access(false);
    // Workflow runs ON, configuration OFF, cross-stream orchestration OFF.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-runs");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-runs.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // Workflow runs permission exposes inspection & run control without config writes.
    let listed = mcp_request(
        &socket,
        &token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let tool_names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    for expected in [
        "list_workflows",
        "list_stream_workflows",
        "get_workflow",
        "list_workflow_runs",
        "get_workflow_run",
        "run_workflow",
        "start_stream_workflow",
        "retry_workflow_run",
        "cancel_workflow_run",
    ] {
        assert!(tool_names.contains(&expected), "missing {expected}");
    }
    for forbidden in [
        "create_workflow",
        "edit_workflow",
        "enable_workflow",
        "pause_workflow",
        "archive_workflow",
        "list_triggers",
        "answer_workflow_review",
        "review_workflow_run",
    ] {
        assert!(!tool_names.contains(&forbidden), "unexpected {forbidden}");
    }

    // 1. Draft routine cannot be started by an agent (only enabled/approved routines).
    let review_node = WorkflowNode {
        id: "gate".to_owned(),
        label: "Approve deploy".to_owned(),
        max_iterations: None,
        shared: None,
        body: NodeBody::HumanReview {
            question: "Deploy this release?".to_owned(),
            choices: vec![
                ReviewChoice {
                    id: "approve".to_owned(),
                    label: "Approve".to_owned(),
                },
                ReviewChoice {
                    id: "reject".to_owned(),
                    label: "Reject".to_owned(),
                },
            ],
            answer_variable: Some("deploy_decision".to_owned()),
        },
    };
    let routine_id = manual_routine(
        &h,
        fixture.repository,
        vec![review_node],
        vec![
            edge("trigger", "next", "gate"),
            edge("gate", "approve", "end"),
            edge("gate", "reject", "end"),
        ],
    );
    let draft_err = tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": routine_id}),
    );
    assert_eq!(draft_err["result"]["isError"], true, "{draft_err}");

    // 2. Enable routine as human; now coordinator can start it on demand (idempotently).
    enable_workflow(&h, routine_id);
    let started = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": routine_id, "requestId": "req-release-1"}),
    ));
    let run_id = WorkflowRunId::parse(started["run"]["id"].as_str().unwrap()).unwrap();
    let idempotent = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": routine_id, "requestId": "req-release-1"}),
    ));
    assert_eq!(idempotent["run"]["id"], started["run"]["id"]);

    // Runner advances the routine into its HumanReview gate.
    let _pass = h.core.run_workflows();
    let inspected = body(&tool(
        &socket,
        &token,
        "get_workflow_run",
        &json!({"runId": run_id}),
    ));
    assert_eq!(inspected["kind"], "workflow_run");
    assert_eq!(inspected["run"]["status"], "review");
    let gate = &inspected["pendingHumanReview"];
    assert_eq!(gate["nodeId"], "gate");
    assert_eq!(gate["stepIndex"], 1);
    assert_eq!(gate["question"], "Deploy this release?");
    assert_eq!(gate["humanOnly"], true);
    assert_eq!(gate["choices"].as_array().unwrap().len(), 2);

    // Listing workflow runs also surfaces the pending human review gate.
    let runs_list = body(&tool(
        &socket,
        &token,
        "list_workflow_runs",
        &json!({"workflowId": routine_id, "activeOnly": true}),
    ));
    assert_eq!(runs_list["workflowRuns"].as_array().unwrap().len(), 1);
    assert_eq!(
        runs_list["workflowRuns"][0]["pendingHumanReview"]["question"],
        "Deploy this release?"
    );

    // Agents can NEVER answer a workflow human review gate (even by direct dispatch).
    let review_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::AnswerWorkflowReview {
                run_id,
                step_index: 1,
                choice_id: "approve".to_owned(),
            },
        )
        .unwrap_err();
    assert!(review_denied.to_string().contains("Only a person"));

    // 3. Coordinator cancels the run and retries it; both are logged to the agent session.
    let cancelled = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": run_id}),
    ));
    assert_eq!(cancelled["run"]["status"], "cancelled");

    let retried = body(&tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": run_id, "requestId": "retry-1"}),
    ));
    let retry_id = WorkflowRunId::parse(retried["run"]["id"].as_str().unwrap()).unwrap();
    assert_ne!(retry_id, run_id);
    assert_eq!(retried["run"]["retryOf"], run_id.to_string());

    for kind in [
        "run_workflow_now",
        "cancel_workflow_run",
        "retry_workflow_run",
    ] {
        let log = h.log(kind);
        assert!(
            log.iter().any(|entry| entry.actor == ActorKind::Agent
                && entry.actor_session_id == Some(session.id)
                && entry.status == ActionStatus::Succeeded),
            "expected agent log entry for {kind}: {log:?}"
        );
    }

    // Human answers the retried run's review gate so it completes.
    let _pass = h.core.run_workflows();
    let _answered = h
        .dispatch(Action::AnswerWorkflowReview {
            run_id: retry_id,
            step_index: 1,
            choice_id: "approve".to_owned(),
        })
        .unwrap();
    let _pass = h.core.run_workflows();
    let finished = body(&tool(
        &socket,
        &token,
        "get_workflow_run",
        &json!({"runId": retry_id}),
    ));
    assert_eq!(finished["run"]["status"], "succeeded");
    assert!(finished["pendingHumanReview"].is_null());

    // 4. Full-access routine cannot be started by an agent even when enabled.
    let mut full_task = task_node("work", "reply ok".to_owned());
    if let NodeBody::AgentTask {
        provider,
        execution_policy,
        approval_level,
        ..
    } = &mut full_task.body
    {
        *provider = Some(SessionProvider::Codex);
        *execution_policy = ExecutionPolicy::Ordinary;
        *approval_level = Some(ApprovalLevel::CodexFullAccess);
    }
    let full_id = manual_routine(
        &h,
        fixture.repository,
        vec![full_task],
        vec![edge("trigger", "next", "work"), edge("work", "next", "end")],
    );
    enable_workflow(&h, full_id);
    let full_err = tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": full_id}),
    );
    assert_eq!(full_err["result"]["isError"], true, "{full_err}");
    assert!(full_err.to_string().contains("Full access"), "{full_err}");

    // Human-started Full-access run cannot be cancelled or retried by an agent either.
    let ActionOutcome::WorkflowRunUpdated { run: full_run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: full_id,
            request_id: "human-full-run".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let cancel_full_err = tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": full_run.id}),
    );
    assert_eq!(cancel_full_err["result"]["isError"], true);
    assert!(cancel_full_err.to_string().contains("Full access"));

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test checks both trigger-stream and attached stream workflows plus cross-stream orchestration gating"
)]
fn agent_starts_inspects_and_stops_stream_workflows_respecting_stream_tree_and_orchestration_toggle()
 {
    let h = harness();
    h.set_automatic_full_access(false);
    // Workflow runs ON, cross-stream reads OFF, cross-stream orchestration OFF.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-stream-wf");
    let root = h.create("Root", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-stream-wf.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Trigger-stream manual workflow targeting child stream works with workflow_runs ON.
    let trigger_wf = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&trigger_wf);
    "Stream helper".clone_into(&mut def.name);
    def.target = WorkflowTarget::TriggerStream;
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    def.nodes.push(task_node("check", "reply done".to_owned()));
    def.edges = vec![
        edge("trigger", "next", "check"),
        edge("check", "next", "end"),
    ];
    let trigger_wf_id = def.id;
    h.edit_current(def);
    enable_workflow(&h, trigger_wf_id);

    let started = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": trigger_wf_id, "streamId": child}),
    ));
    assert_eq!(started["kind"], "workflow_run");
    assert_eq!(started["run"]["streamId"], child.to_string());
    assert_eq!(
        started["run"]["status"],
        serde_json::to_value(WorkflowRunStatus::Queued).unwrap()
    );

    // Outside stream is refused while cross-stream orchestration is OFF.
    let outside_denied = tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": trigger_wf_id, "streamId": outside}),
    );
    assert_eq!(outside_denied["result"]["isError"], true);

    // 2. Attached stream workflow (shipped Semi-automatic) on child stream.
    let stream_workflows = body(&tool(&socket, &token, "list_stream_workflows", &json!({})));
    let semi_auto_id = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|wf| wf["definition"]["name"] == "Semi-automatic")
        .unwrap()["definition"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let attached = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": semi_auto_id, "streamId": child}),
    ));
    assert_eq!(attached["kind"], "stream_run");
    let stream_run_id = StreamRunId::parse(attached["run"]["id"].as_str().unwrap()).unwrap();

    // Inspecting the stream run reports its state and human gate (Planning).
    let inspected = body(&tool(
        &socket,
        &token,
        "get_workflow_run",
        &json!({"runId": stream_run_id}),
    ));
    assert_eq!(inspected["kind"], "stream_run");
    assert_eq!(inspected["run"]["state"], "needs_you");
    assert_eq!(inspected["pendingHumanGate"]["humanOnly"], true);

    // Agent cannot bypass Planning via ContinueStreamRun or retry_workflow_run.
    let retry_planning = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": stream_run_id}),
    );
    assert_eq!(retry_planning["result"]["isError"], true);
    let follow_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::ContinueStreamRun {
                run_id: stream_run_id,
                visit: u32::try_from(inspected["run"]["visit"].as_u64().unwrap()).unwrap(),
                choice: StreamRunChoice::Follow {
                    port: "build".to_owned(),
                    agent: None,
                },
            },
        )
        .unwrap_err();
    assert!(follow_denied.to_string().contains("person") || !follow_denied.to_string().is_empty());

    // Stop the active stream run via cancel_workflow_run.
    let stopped_run = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": stream_run_id}),
    ));
    assert_eq!(stopped_run["kind"], "stream_run");
    assert_eq!(stopped_run["run"]["held"], true);
    assert_eq!(
        stopped_run["run"]["state"],
        serde_json::to_value(StreamRunState::NeedsYou).unwrap()
    );

    // 3. Turning ON cross-stream orchestration allows starting workflows on outside stream
    //    and creating child streams under outside stream.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = true;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let outside_started = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": trigger_wf_id, "streamId": outside}),
    ));
    assert_eq!(outside_started["run"]["streamId"], outside.to_string());

    let outside_child = body(&tool(
        &socket,
        &token,
        "create_child_stream",
        &json!({"title": "Remote child", "intent": "Work in outside tree", "parentStreamId": outside}),
    ));
    assert_eq!(outside_child["parentStreamId"], outside.to_string());

    // 4. Turning OFF workflow runs removes run tools and blocks direct dispatch even when config is ON.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = true;
        s.allow_workflow_runs_mcp = false;
        s.allow_workflow_configuration_mcp = true;
    });
    let disabled_run = tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": trigger_wf_id}),
    );
    assert_eq!(disabled_run["result"]["isError"], true);
    let direct_err = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: session.id,
            },
            Action::StartWorkflowInStream {
                stream_id: child,
                workflow_id: trigger_wf_id,
                provider: SessionProvider::Codex,
                comment_ids: None,
            },
        )
        .unwrap_err();
    assert!(direct_err.to_string().contains("Settings"), "{direct_err}");

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies default allow_automatic_full_access attached start/stop, stream run retry success path, and Full-access run.agent guard"
)]
fn attached_stream_workflow_start_stop_and_retry_under_default_settings() {
    let h = harness();
    // Keep default allow_automatic_full_access = true and default_agent = Codex.
    assert!(h.core.settings().unwrap().allow_automatic_full_access);
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-attached-default");
    let root = h.create("Root", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-attached-default.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Shipped Semi-automatic can be started and stopped under default settings when default_agent is Codex.
    let stream_workflows = body(&tool(&socket, &token, "list_stream_workflows", &json!({})));
    let semi_auto_id = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|wf| wf["definition"]["name"] == "Semi-automatic")
        .unwrap()["definition"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let attached = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": semi_auto_id, "streamId": child}),
    ));
    assert_eq!(attached["kind"], "stream_run");
    let semi_run_id = StreamRunId::parse(attached["run"]["id"].as_str().unwrap()).unwrap();

    let stopped_semi = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": semi_run_id}),
    ));
    assert_eq!(stopped_semi["run"]["held"], true);

    // 2. Retry an interrupted agent step on an active attached StreamRun.
    let workflow = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&workflow);
    "Retryable attached".clone_into(&mut def.name);
    let mut placements = BTreeMap::new();
    let _prev = placements.insert(
        "planning".to_owned(),
        AttachedNode {
            stage: WorkflowStage::Planning,
            starts_stage: true,
            automatic: false,
            while_changed: false,
            time_limit_minutes: None,
        },
    );
    let _prev = placements.insert(
        "build".to_owned(),
        AttachedNode {
            stage: WorkflowStage::Build,
            starts_stage: true,
            automatic: true,
            while_changed: false,
            time_limit_minutes: None,
        },
    );
    let _prev = placements.insert(
        "end".to_owned(),
        AttachedNode {
            stage: WorkflowStage::Done,
            starts_stage: true,
            automatic: true,
            while_changed: false,
            time_limit_minutes: None,
        },
    );
    let mut build_node = task_node("build", "hang".to_owned());
    if let NodeBody::AgentTask {
        execution_policy, ..
    } = &mut build_node.body
    {
        *execution_policy = ExecutionPolicy::WorktreeOnly;
    }
    def.nodes = vec![
        WorkflowNode {
            id: "planning".to_owned(),
            label: "Planning".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::Planning,
        },
        build_node,
        WorkflowNode {
            id: "end".to_owned(),
            label: "Done".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::End {
                outcome: EndOutcome::Succeeded,
                resolve_stream: false,
                handoff: None,
            },
        },
    ];
    def.edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "end"),
    ];
    def.target = WorkflowTarget::TriggerStream;
    def.attached = Some(AttachedWorkflow {
        start: Some("planning".to_owned()),
        nodes: placements,
        loops: BTreeMap::new(),
        state_actions: vec![],
    });
    let attached_wf_id = def.id;
    h.edit_current(def);
    let revision = h.core.workflow(attached_wf_id).unwrap().workflow.revision;
    let _approved = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: attached_wf_id,
            revision,
        })
        .unwrap();

    let child2 = h.create("Child 2", Some(fixture.repository), Some(root));
    let started = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": attached_wf_id, "streamId": child2}),
    ));
    let run_id = StreamRunId::parse(started["run"]["id"].as_str().unwrap()).unwrap();
    let visit = u32::try_from(started["run"]["visit"].as_u64().unwrap()).unwrap();

    // Human moves past Planning into the agent step (`build`).
    let _moved = h
        .dispatch(Action::ContinueStreamRun {
            run_id,
            visit,
            choice: StreamRunChoice::Follow {
                port: "build".to_owned(),
                agent: None,
            },
        })
        .unwrap();
    wait_until("build step session starts", || {
        let _pass = h.core.run_workflows();
        let runs = h.core.stream_runs(child2).unwrap();
        let current = &runs[0];
        current.state == StreamRunState::Running
            && current.steps.last().and_then(|s| s.session_id).is_some()
    });
    let build_session = h.core.stream_runs(child2).unwrap()[0]
        .steps
        .last()
        .unwrap()
        .session_id
        .unwrap();
    let _build_working = h.wait_for_state(build_session, SessionState::Working);

    // Agent stops the running stream workflow step -> interrupted & needs_you.
    let stopped = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": run_id}),
    ));
    assert_eq!(stopped["kind"], "stream_run");
    assert_eq!(stopped["run"]["held"], true);
    assert_eq!(
        stopped["run"]["state"],
        serde_json::to_value(StreamRunState::NeedsYou).unwrap()
    );
    let current = &h.core.stream_runs(child2).unwrap()[0];
    assert_eq!(
        current.steps.last().unwrap().status,
        StreamStepStatus::Interrupted
    );

    // Agent retries the interrupted agent step via retry_workflow_run.
    let retried = body(&tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": run_id}),
    ));
    assert_eq!(retried["kind"], "stream_run");
    assert_eq!(retried["run"]["held"], false);
    assert_eq!(
        retried["run"]["state"],
        serde_json::to_value(StreamRunState::Ready).unwrap()
    );
    wait_until("retried build step resumes running", || {
        let _pass = h.core.run_workflows();
        let runs = h.core.stream_runs(child2).unwrap();
        let current = &runs[0];
        current.state == StreamRunState::Running && current.steps.len() >= 2
    });
    let log = h.log("continue_stream_run");
    assert!(
        log.iter().any(|entry| entry.actor == ActorKind::Agent
            && entry.actor_session_id == Some(session.id)
            && entry.status == ActionStatus::Succeeded),
        "expected agent log entry for continue_stream_run: {log:?}"
    );

    // 3. If a human overrides a StreamRun with a Full-access StepAgent, agent cannot stop or retry it.
    let full_access_child = h.create("Child 3", Some(fixture.repository), Some(root));
    let started_full_access = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": attached_wf_id, "streamId": full_access_child}),
    ));
    let full_access_run_id =
        StreamRunId::parse(started_full_access["run"]["id"].as_str().unwrap()).unwrap();
    let full_access_visit =
        u32::try_from(started_full_access["run"]["visit"].as_u64().unwrap()).unwrap();
    let _full_moved = h
        .dispatch(Action::ContinueStreamRun {
            run_id: full_access_run_id,
            visit: full_access_visit,
            choice: StreamRunChoice::Follow {
                port: "build".to_owned(),
                agent: Some(StepAgent {
                    provider: SessionProvider::Codex,
                    model: None,
                    effort: None,
                    approval_level: Some(ApprovalLevel::CodexFullAccess),
                }),
            },
        })
        .unwrap();
    let stop_full = tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": full_access_run_id}),
    );
    assert_eq!(stop_full["result"]["isError"], true, "{stop_full}");
    assert!(stop_full.to_string().contains("Full access"), "{stop_full}");

    let _human_stopped = h
        .dispatch(Action::StopStreamRun {
            run_id: full_access_run_id,
        })
        .unwrap();
    let retry_full = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": full_access_run_id}),
    );
    assert_eq!(retry_full["result"]["isError"], true, "{retry_full}");
    assert!(
        retry_full.to_string().contains("Full access"),
        "{retry_full}"
    );

    let _stopped = h.dispatch(Action::StopStreamRun { run_id });
    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
fn get_workflow_filters_runs_outside_stream_tree_when_cross_stream_reads_off() {
    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-get-wf-scope");
    let root = h.create("Root", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-get-wf-scope.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let wf = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&wf);
    "Scoped stream helper".clone_into(&mut def.name);
    def.target = WorkflowTarget::TriggerStream;
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    def.nodes.push(task_node("check", "reply done".to_owned()));
    def.edges = vec![
        edge("trigger", "next", "check"),
        edge("check", "next", "end"),
    ];
    let wf_id = def.id;
    h.edit_current(def);
    enable_workflow(&h, wf_id);

    let ActionOutcome::WorkflowRunUpdated { run: child_run } = h
        .dispatch(Action::StartWorkflowInStream {
            stream_id: child,
            workflow_id: wf_id,
            provider: SessionProvider::Codex,
            comment_ids: None,
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let ActionOutcome::WorkflowRunUpdated { run: outside_run } = h
        .dispatch(Action::StartWorkflowInStream {
            stream_id: outside,
            workflow_id: wf_id,
            provider: SessionProvider::Codex,
            comment_ids: None,
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };

    // With cross-stream reads OFF, get_workflow only returns runs in the session's stream tree.
    let scoped = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    let scoped_ids: Vec<&str> = scoped["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect();
    assert_eq!(scoped_ids, vec![child_run.id.to_string().as_str()]);

    // With cross-stream reads ON, get_workflow returns runs from outside streams too.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
    });
    let full = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    let full_ids: Vec<&str> = full["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap())
        .collect();
    assert!(full_ids.contains(&child_run.id.to_string().as_str()));
    assert!(full_ids.contains(&outside_run.id.to_string().as_str()));

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}
