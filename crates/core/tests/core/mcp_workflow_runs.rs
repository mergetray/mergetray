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
    // Cross-stream reads are OFF, so mutation responses on outside streams redact run details.
    assert_eq!(outside_started["detailsRedacted"], true);
    assert!(outside_started["run"].get("steps").is_none());
    assert!(outside_started["run"].get("variables").is_none());
    let outside_run_id =
        WorkflowRunId::parse(outside_started["run"]["id"].as_str().unwrap()).unwrap();
    let outside_cancelled = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": outside_run_id}),
    ));
    assert_eq!(outside_cancelled["detailsRedacted"], true);
    assert!(outside_cancelled["run"].get("steps").is_none());

    let outside_child = body(&tool(
        &socket,
        &token,
        "create_child_stream",
        &json!({"title": "Remote child", "intent": "Work in outside tree", "parentStreamId": outside}),
    ));
    assert_eq!(outside_child["parentStreamId"], outside.to_string());

    // 4. Turning OFF workflow runs removes run tools and blocks valid starts even when config is ON.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = true;
        s.allow_workflow_runs_mcp = false;
        s.allow_workflow_configuration_mcp = true;
    });
    let listed_off = mcp_request(
        &socket,
        &token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let names_off: Vec<&str> = listed_off["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    for forbidden in [
        "run_workflow",
        "start_stream_workflow",
        "retry_workflow_run",
        "cancel_workflow_run",
    ] {
        assert!(
            !names_off.contains(&forbidden),
            "expected {forbidden} hidden when workflow_runs is off: {names_off:?}"
        );
    }
    let disabled_start = tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": trigger_wf_id, "streamId": child}),
    );
    assert_eq!(disabled_start["result"]["isError"], true);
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

    // Agent stops the running stream workflow step -> interrupted & needs_you (retryable, not human-only).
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
    assert_eq!(stopped["pendingHumanGate"]["humanOnly"], false);
    assert_eq!(stopped["pendingHumanGate"]["retryableByAgent"], true);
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
    // While the retried build step is running, requesting another attached workflow queues a switch explicitly.
    let queued_switch = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": semi_auto_id, "streamId": child2}),
    ));
    assert_eq!(queued_switch["queuedSwitch"], true);
    assert_eq!(queued_switch["requestedWorkflowId"], semi_auto_id);
    assert_eq!(queued_switch["run"]["switchToWorkflowId"], semi_auto_id);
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

#[test]
fn get_workflow_strips_webhook_triggering_events_without_workflow_configuration() {
    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-webhook-redact");
    let root = h.create("Root", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-webhook-redact.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    let source_id = h
        .core
        .list_triggers()
        .unwrap()
        .into_iter()
        .find(|view| view.trigger.id == trigger.id)
        .unwrap()
        .sources[0]
        .source
        .id;

    let wf = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&wf);
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Webhook {
            trigger_id: Some(trigger.id),
        },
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

    let _received = h
        .core
        .dispatch(
            Actor::External {
                trigger_id: trigger.id,
                source_id,
            },
            Action::ReceiveExternalEvent {
                trigger_id: trigger.id,
                source_id,
                headers: BTreeMap::from([(
                    "authorization".to_owned(),
                    format!("Bearer {}", triggers::SECRET),
                )]),
                body: r#"{"status":"firing","groupKey":"g1","alerts":[{"labels":{"alertname":"top-secret-webhook-body"}}]}"#.to_owned(),
                external_id: None,
            },
        )
        .unwrap();
    let _pass = h.core.run_workflows();
    assert!(!h.core.workflow(wf_id).unwrap().runs.is_empty());

    // Without workflow_configuration, get_workflow strips ExternalEventReceived triggeringEvent.
    let redacted = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    assert!(
        !redacted["runs"][0]["triggeringEvent"]
            .to_string()
            .contains("top-secret-webhook-body"),
        "webhook body leaked without workflow_configuration: {redacted}"
    );
    assert!(redacted["runs"][0]["triggeringEvent"].is_null());

    // With workflow_configuration enabled, triggeringEvent is returned.
    h.update_settings(|s| {
        s.allow_workflow_configuration_mcp = true;
    });
    let full = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    assert!(
        full["runs"][0]["triggeringEvent"]
            .to_string()
            .contains("top-secret-webhook-body"),
        "expected triggeringEvent with workflow_configuration enabled: {full}"
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies M4 default-agent retry guard, M5 saved-task retry guard, A1 launch-time Full-access guard, and A2 standalone routine ownership"
)]
fn workflow_run_security_boundaries_cover_saved_tasks_default_agent_launch_time_and_standalone_ownership()
 {
    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
        s.allow_automatic_full_access = true;
        s.default_agent = Some(SessionProvider::Codex);
    });
    let fixture = h.register_clone("mcp-security-bounds");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-security-bounds.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. M5: Saved task snapshot uses Ordinary (Full access under Codex setting), live task changed to WorktreeOnly.
    let ActionOutcome::TaskDefinitionSaved {
        definition: saved_task,
    } = h
        .dispatch(Action::SaveTaskDefinition {
            id: None,
            expected_revision: None,
            name: "Saved policy task".to_owned(),
            template: "reply hi".to_owned(),
            parameters: vec![],
            result_schema: None,
            execution_policy: ExecutionPolicy::Ordinary,
        })
        .unwrap()
    else {
        panic!("expected TaskDefinitionSaved");
    };
    let mut run_task_node = task_node("run_task", String::new());
    if let NodeBody::AgentTask {
        prompt,
        task_definition_id,
        execution_policy,
        provider,
        ..
    } = &mut run_task_node.body
    {
        *prompt = None;
        *task_definition_id = Some(saved_task.id);
        *execution_policy = ExecutionPolicy::WorktreeOnly;
        *provider = Some(SessionProvider::Codex);
    }
    let saved_wf = manual_routine(
        &h,
        fixture.repository,
        vec![run_task_node],
        vec![
            edge("trigger", "next", "run_task"),
            edge("run_task", "next", "end"),
        ],
    );
    enable_workflow(&h, saved_wf);
    let ActionOutcome::WorkflowRunUpdated { run: orig_run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: saved_wf,
            request_id: "human-orig".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun {
            run_id: orig_run.id,
        })
        .unwrap();

    // Downgrade live task to WorktreeOnly while Codex default approval is Full access.
    let _updated_task = h
        .dispatch(Action::SaveTaskDefinition {
            id: Some(saved_task.id),
            expected_revision: Some(saved_task.revision),
            name: saved_task.name,
            template: saved_task.template,
            parameters: saved_task.parameters,
            result_schema: saved_task.result_schema,
            execution_policy: ExecutionPolicy::WorktreeOnly,
        })
        .unwrap();
    let _set_codex_full = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap();
    let retry_saved_full = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": orig_run.id}),
    );
    assert_eq!(
        retry_saved_full["result"]["isError"], true,
        "{retry_saved_full}"
    );
    assert!(
        retry_saved_full.to_string().contains("Full access"),
        "{retry_saved_full}"
    );
    let _clear_codex_full = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: None,
            },
        })
        .unwrap();

    // 2. A1: Agent queues a non-Full-access routine, then Settings changes to Full access before launch.
    let mut agy_node = task_node("work", "reply hi".to_owned());
    if let NodeBody::AgentTask {
        execution_policy,
        provider,
        ..
    } = &mut agy_node.body
    {
        *execution_policy = ExecutionPolicy::WorktreeOnly;
        *provider = Some(SessionProvider::Antigravity);
    }
    let toctou_wf = manual_routine(
        &h,
        fixture.repository,
        vec![agy_node],
        vec![edge("trigger", "next", "work"), edge("work", "next", "end")],
    );
    enable_workflow(&h, toctou_wf);
    h.set_automatic_full_access(false);
    let queued = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": toctou_wf}),
    ));
    let toctou_run_id = WorkflowRunId::parse(queued["run"]["id"].as_str().unwrap()).unwrap();
    // Flip allow_automatic_full_access ON before the runner launches the Antigravity step.
    h.set_automatic_full_access(true);
    let _pass = h.core.run_workflows();
    let _pass2 = h.core.run_workflows();
    let after = h
        .core
        .workflow(toctou_wf)
        .unwrap()
        .runs
        .into_iter()
        .find(|r| r.id == toctou_run_id)
        .unwrap();
    assert_eq!(after.status, WorkflowRunStatus::Failed);
    assert!(
        after
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("Full access")),
        "expected launch-time Full-access refusal, got: {:?}",
        after.detail
    );

    // 3. A2: Human-started NewStream run that already owns an out-of-tree stream cannot be cancelled by agent with cross-stream orchestration OFF.
    let review_wf = manual_routine(
        &h,
        fixture.repository,
        vec![
            task_node("work", "reply ok".to_owned()),
            WorkflowNode {
                id: "review".to_owned(),
                label: "Human review".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::HumanReview {
                    question: "Proceed?".to_owned(),
                    choices: vec![ReviewChoice {
                        id: "approved".to_owned(),
                        label: "Approve".to_owned(),
                    }],
                    answer_variable: None,
                },
            },
        ],
        vec![
            edge("trigger", "next", "work"),
            edge("work", "next", "review"),
            edge("review", "approved", "end"),
        ],
    );
    enable_workflow(&h, review_wf);
    let ActionOutcome::WorkflowRunUpdated { run: human_run } = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: review_wf,
            request_id: "human-standalone".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected WorkflowRunUpdated");
    };
    wait_until("human standalone run creates its stream", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(review_wf)
            .unwrap()
            .runs
            .into_iter()
            .find(|r| r.id == human_run.id)
            .is_some_and(|r| r.stream_id.is_some() && r.status == WorkflowRunStatus::Review)
    });
    let denied_cancel = tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": human_run.id}),
    );
    assert_eq!(denied_cancel["result"]["isError"], true, "{denied_cancel}");
    assert!(
        denied_cancel
            .to_string()
            .contains("cross-stream orchestration"),
        "{denied_cancel}"
    );
    let _human_cancelled = h
        .dispatch(Action::CancelWorkflowRun {
            run_id: human_run.id,
        })
        .unwrap();

    // 4. M4: Attached stream run with restricted saved run.agent (Codex) cannot be retried by agent when default_agent is Antigravity (Full access).
    let attached = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&attached);
    "Unpinned attached".clone_into(&mut def.name);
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
    let attached_id = def.id;
    h.edit_current(def);
    let revision = h.core.workflow(attached_id).unwrap().workflow.revision;
    let _approved = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: attached_id,
            revision,
        })
        .unwrap();
    let ActionOutcome::StreamRunUpdated { run: attached_run } = h
        .dispatch(Action::AttachWorkflow {
            stream_id: child,
            workflow_id: attached_id,
        })
        .unwrap()
    else {
        panic!("expected StreamRunUpdated");
    };
    let _started = h
        .dispatch(Action::ContinueStreamRun {
            run_id: attached_run.id,
            visit: attached_run.visit,
            choice: StreamRunChoice::Follow {
                port: "build".to_owned(),
                agent: Some(StepAgent {
                    provider: SessionProvider::Codex,
                    model: None,
                    effort: None,
                    approval_level: None,
                }),
            },
        })
        .unwrap();
    wait_until("codex build step running", || {
        let _pass = h.core.run_workflows();
        h.core.stream_runs(child).unwrap()[0].state == StreamRunState::Running
    });
    let _human_stopped = h
        .dispatch(Action::StopStreamRun {
            run_id: attached_run.id,
        })
        .unwrap();
    // Switch default_agent to Antigravity (which resolves WorktreeOnly -> AntigravityFullAccess).
    let _set_default_agy = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: SessionProvider::Antigravity,
            },
        })
        .unwrap();
    let retry_default_full = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": attached_run.id}),
    );
    assert_eq!(
        retry_default_full["result"]["isError"], true,
        "{retry_default_full}"
    );
    assert!(
        retry_default_full.to_string().contains("Full access"),
        "{retry_default_full}"
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies multi-repository batch start, requestId conflict guards, and newest-first attached run sorting"
)]
fn workflow_run_idempotency_multi_repo_batch_and_newest_first_attached_sort() {
    let h = harness();
    h.set_automatic_full_access(false);
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = true;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let repo_a = h.register_clone("mcp-batch-a");
    let repo_b = h.register_clone("mcp-batch-b");
    let root = h.create("Root", Some(repo_a.repository), None);
    let stream_a = h.create("Stream A", Some(repo_a.repository), Some(root));
    let stream_b = h.create("Stream B", Some(repo_a.repository), Some(root));
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-batch.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. m7: Multi-repository routine start returns all queued run IDs (including on replay).
    let wf = h.create_workflow(Some(repo_a.repository));
    let mut def = connected(&wf);
    "Multi repo check".clone_into(&mut def.name);
    def.repository_ids = vec![repo_a.repository, repo_b.repository];
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    def.nodes.push(task_node("check", "reply ok".to_owned()));
    def.edges = vec![
        edge("trigger", "next", "check"),
        edge("check", "next", "end"),
    ];
    let multi_wf = def.id;
    h.edit_current(def);
    enable_workflow(&h, multi_wf);

    let first_start = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": multi_wf, "requestId": "batch-req-1"}),
    ));
    let run_ids: Vec<&str> = first_start["runIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(run_ids.len(), 2, "{first_start}");
    assert_eq!(first_start["runs"].as_array().unwrap().len(), 2);

    let replayed_start = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": multi_wf, "requestId": "batch-req-1"}),
    ));
    let replay_ids: Vec<&str> = replayed_start["runIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(replay_ids, run_ids);

    // 2. m6: Reusing a start requestId for retry (or reusing a retry requestId across runs) is rejected.
    let first_run_id = WorkflowRunId::parse(run_ids[0]).unwrap();
    let second_run_id = WorkflowRunId::parse(run_ids[1]).unwrap();
    let _c1 = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": first_run_id}),
    ));
    let _c2 = body(&tool(
        &socket,
        &token,
        "cancel_workflow_run",
        &json!({"runId": second_run_id}),
    ));
    let conflicting_retry = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": first_run_id, "requestId": "batch-req-1"}),
    );
    assert_eq!(
        conflicting_retry["result"]["isError"], true,
        "{conflicting_retry}"
    );
    let retry_a = body(&tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": first_run_id, "requestId": "retry-req-1"}),
    ));
    let retry_a_replay = body(&tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": first_run_id, "requestId": "retry-req-1"}),
    ));
    assert_eq!(retry_a["run"]["id"], retry_a_replay["run"]["id"]);
    let retry_b_conflict = tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": second_run_id, "requestId": "retry-req-1"}),
    );
    assert_eq!(
        retry_b_conflict["result"]["isError"], true,
        "{retry_b_conflict}"
    );

    // 3. m10: list_workflow_runs sorts attached runs newest first before applying limit.
    let stream_workflows = body(&tool(&socket, &token, "list_stream_workflows", &json!({})));
    let manual_id = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|wf| wf["definition"]["name"] == "Manual")
        .unwrap()["definition"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let semi_id = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|wf| wf["definition"]["name"] == "Semi-automatic")
        .unwrap()["definition"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Older active run on stream_a at t0.
    let _older_active = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": manual_id, "streamId": stream_a}),
    ));
    h.clock.advance_millis(10_000);
    // Newer run on stream_b at t1, immediately replaced (inactive) by switching to Semi-automatic at t2.
    let newer_first = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": manual_id, "streamId": stream_b}),
    ));
    h.clock.advance_millis(10_000);
    let newer_second = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": semi_id, "streamId": stream_b}),
    ));
    let listed_top2 = body(&tool(
        &socket,
        &token,
        "list_workflow_runs",
        &json!({"limit": 2}),
    ));
    let top2_ids: Vec<&str> = listed_top2["streamRuns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        top2_ids,
        vec![
            newer_second["run"]["id"].as_str().unwrap(),
            newer_first["run"]["id"].as_str().unwrap(),
        ],
        "expected newest two attached runs regardless of active status: {listed_top2}"
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies workflow memory visibility, purged stream history scoping, and retrying a safe historical snapshot"
)]
fn get_workflow_hides_memory_and_purged_runs_outside_tree_and_allows_retrying_safe_snapshot() {
    use mergetray_core::actions::AttentionChange;

    let h = harness();
    h.set_automatic_full_access(false);
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let fixture = h.register_clone("mcp-memory-purge");
    let outside_repo = h.register_clone("mcp-memory-purge-outside");
    let root = h.create("Root", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(outside_repo.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-memory-purge.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Workflow memory note from an outside stream run must be filtered out when cross-stream reads are OFF.
    let wf = h.create_workflow(Some(fixture.repository));
    let mut def = connected(&wf);
    def.repository_ids = vec![fixture.repository, outside_repo.repository];
    def.target = WorkflowTarget::TriggerStream;
    def.memory_enabled = true;
    def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    let mut mem_node = task_node("work", "hang".to_owned());
    if let NodeBody::AgentTask {
        execution_policy, ..
    } = &mut mem_node.body
    {
        *execution_policy = ExecutionPolicy::Ordinary;
    }
    def.nodes.push(mem_node);
    def.edges = vec![edge("trigger", "next", "work"), edge("work", "next", "end")];
    let wf_id = def.id;
    h.edit_current(def);
    enable_workflow(&h, wf_id);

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
    wait_until("outside workflow run starts session", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(wf_id)
            .unwrap()
            .runs
            .into_iter()
            .find(|r| r.id == outside_run.id)
            .and_then(|r| r.steps.last().and_then(|s| s.session_id))
            .is_some()
    });
    let outside_wf_session = h
        .core
        .workflow(wf_id)
        .unwrap()
        .runs
        .into_iter()
        .find(|r| r.id == outside_run.id)
        .unwrap()
        .steps
        .last()
        .unwrap()
        .session_id
        .unwrap();
    let _working_wf = h.wait_for_state(outside_wf_session, SessionState::Working);
    let _saved_mem = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: outside_wf_session,
            },
            Action::SaveWorkflowMemory {
                session_id: outside_wf_session,
                did: "Checked outside secret".to_owned(),
                takeaway: "Secret outside takeaway".to_owned(),
                learned: String::new(),
                next_step: None,
            },
        )
        .unwrap();

    let scoped_wf = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    assert_eq!(scoped_wf["runs"].as_array().unwrap().len(), 0);
    assert_eq!(
        scoped_wf["memory"].as_array().unwrap().len(),
        0,
        "outside run memory leaked when cross-stream reads are off: {scoped_wf}"
    );

    // 2. Purging the archived outside stream clears stream_id on outside_run, which must stay hidden when cross-stream reads are OFF.
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun {
            run_id: outside_run.id,
        })
        .unwrap();
    let _interrupted = h.dispatch(Action::InterruptSession {
        session_id: outside_wf_session,
    });
    let _stopped_wf = h.wait_for_state(outside_wf_session, SessionState::Interrupted);
    let _ended = h
        .dispatch(Action::EndSession {
            session_id: outside_wf_session,
        })
        .unwrap();
    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: outside,
            change: AttentionChange::Cancelled,
        })
        .unwrap();
    let cur_wf = h.core.workflow(wf_id).unwrap().workflow;
    let mut trimmed = cur_wf.definition;
    trimmed.repository_ids = vec![fixture.repository];
    let _trimmed = h
        .dispatch(Action::EditWorkflow {
            expected_revision: cur_wf.revision,
            definition: trimmed,
        })
        .unwrap();
    let _purged = h
        .dispatch(Action::RemoveRepository {
            repository_id: outside_repo.repository,
            remove_archived_streams: true,
        })
        .unwrap();

    let purged_denied = tool(
        &socket,
        &token,
        "get_workflow_run",
        &json!({"runId": outside_run.id}),
    );
    assert_eq!(
        purged_denied["result"]["isError"], true,
        "purged non-NewStream run must stay hidden without cross-stream reads: {purged_denied}"
    );
    let scoped_after_purge = body(&tool(
        &socket,
        &token,
        "get_workflow",
        &json!({"workflowId": wf_id}),
    ));
    assert_eq!(scoped_after_purge["runs"].as_array().unwrap().len(), 0);
    assert_eq!(scoped_after_purge["memory"].as_array().unwrap().len(), 0);

    // 3. Retrying a safe historical snapshot succeeds even after the live workflow is edited to Full access.
    let ActionOutcome::WorkflowRunUpdated {
        run: safe_child_run,
    } = h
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
    let _cancelled_child = h
        .dispatch(Action::CancelWorkflowRun {
            run_id: safe_child_run.id,
        })
        .unwrap();
    let current = h.core.workflow(wf_id).unwrap().workflow;
    let mut full_def = current.definition;
    if let NodeBody::AgentTask { approval_level, .. } = &mut full_def.nodes[1].body {
        *approval_level = Some(ApprovalLevel::CodexFullAccess);
    }
    let _saved_full = h
        .dispatch(Action::EditWorkflow {
            expected_revision: current.revision,
            definition: full_def,
        })
        .unwrap();
    let retried_safe = body(&tool(
        &socket,
        &token,
        "retry_workflow_run",
        &json!({"runId": safe_child_run.id}),
    ));
    assert_eq!(
        retried_safe["run"]["retryOf"],
        safe_child_run.id.to_string()
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies human Build it on agent-attached workflow, same-workflow queued switch, caller-scoped retryableByAgent, handoff restriction, and follow-up Full-access guard"
)]
fn build_it_handoff_and_followup_enforce_actor_launch_access_and_caller_retry_hint() {
    use mergetray_core::workflows::WorkflowHandoff;

    let h = harness();
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
        s.allow_workflow_runs_mcp = true;
        s.allow_workflow_configuration_mcp = false;
        s.allow_automatic_full_access = true;
    });
    let fixture = h.register_clone("mcp-launch-access");
    let root = h.create("Root", Some(fixture.repository), None);
    let child = h.create("Child", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(fixture.repository), None);
    let (session, _) = h.start_session(root, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));
    let socket = h.worktrees.path().join("mcp-launch-access.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Human "Build it" (StartStreamWork) succeeds with Full-access default even when an agent attached the workflow at Planning.
    let stream_workflows = body(&tool(&socket, &token, "list_stream_workflows", &json!({})));
    let manual_id = stream_workflows
        .as_array()
        .unwrap()
        .iter()
        .find(|wf| wf["definition"]["name"] == "Manual")
        .unwrap()["definition"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _agent_attached = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": manual_id, "streamId": child}),
    ));
    let _set_codex_full = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap();
    let human_build = h
        .dispatch(Action::StartStreamWork {
            stream_id: child,
            provider: SessionProvider::Codex,
            rows: 30,
            cols: 100,
            model: None,
            effort: None,
            approval_level: None,
        })
        .unwrap();
    let ActionOutcome::SessionStarted {
        session: built_session,
        ..
    } = human_build
    else {
        panic!("expected SessionStarted from human Build it");
    };
    let _idle_built = h.wait_for_state(built_session.id, SessionState::Idle);
    let _clear_codex_full = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: None,
            },
        })
        .unwrap();

    // 2. Follow-up workflow step on a stream whose latest session is Full-access refuses when forbid_full_access is set.
    let full_child = h.create("Full child", Some(fixture.repository), Some(root));
    let ActionOutcome::SessionStarted {
        session: full_sess, ..
    } = h
        .dispatch(Action::StartSession {
            stream_id: full_child,
            provider: SessionProvider::Codex,
            execution_policy: ExecutionPolicy::Ordinary,
            prompt: "reply initial".to_owned(),
            files: vec![],
            model: None,
            effort: None,
            approval_level: Some(ApprovalLevel::CodexFullAccess),
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let _idle_full = h.wait_for_state(full_sess.id, SessionState::Idle);

    let cont_wf = h.create_workflow(Some(fixture.repository));
    let mut cont_def = connected(&cont_wf);
    cont_def.target = WorkflowTarget::TriggerStream;
    cont_def.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source: WorkflowTriggerSource::Manual,
        bindings: vec![],
    };
    let mut cont_node = task_node("cont", "reply follow".to_owned());
    if let NodeBody::AgentTask {
        execution_policy,
        continue_session,
        ..
    } = &mut cont_node.body
    {
        *execution_policy = ExecutionPolicy::Ordinary;
        *continue_session = Some(true);
    }
    cont_def.nodes.push(cont_node);
    cont_def.edges = vec![edge("trigger", "next", "cont"), edge("cont", "next", "end")];
    let cont_wf_id = cont_def.id;
    h.edit_current(cont_def);
    enable_workflow(&h, cont_wf_id);

    let started_cont = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": cont_wf_id, "streamId": full_child}),
    ));
    let cont_run_id = WorkflowRunId::parse(started_cont["run"]["id"].as_str().unwrap()).unwrap();
    let _p1 = h.core.run_workflows();
    let _p2 = h.core.run_workflows();
    let cont_after = h
        .core
        .workflow(cont_wf_id)
        .unwrap()
        .runs
        .into_iter()
        .find(|r| r.id == cont_run_id)
        .unwrap();
    assert_eq!(cont_after.status, WorkflowRunStatus::Failed);
    assert!(
        cont_after
            .detail
            .as_deref()
            .is_some_and(|d| d.contains("Full access")),
        "expected follow-up Full-access refusal, got: {:?}",
        cont_after.detail
    );

    // 3. Same-workflow queued switch reports queuedSwitch: true, and out-of-tree stopped step reports retryableByAgent: false when cross_stream_orchestration is off.
    let att_wf = h.create_workflow(Some(fixture.repository));
    let mut att_def = connected(&att_wf);
    "Revision switchable".clone_into(&mut att_def.name);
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
    att_def.nodes = vec![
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
    att_def.edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "end"),
    ];
    att_def.target = WorkflowTarget::TriggerStream;
    att_def.attached = Some(AttachedWorkflow {
        start: Some("planning".to_owned()),
        nodes: placements,
        loops: BTreeMap::new(),
        state_actions: vec![],
    });
    let att_id = att_def.id;
    h.edit_current(att_def);
    let rev1 = h.core.workflow(att_id).unwrap().workflow.revision;
    let _app1 = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: att_id,
            revision: rev1,
        })
        .unwrap();

    // Start on child and approve a second revision while build is running.
    let switch_child = h.create("Switch child", Some(fixture.repository), Some(root));
    let started_sw = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": att_id, "streamId": switch_child}),
    ));
    let sw_run_id = StreamRunId::parse(started_sw["run"]["id"].as_str().unwrap()).unwrap();
    let sw_visit = u32::try_from(started_sw["run"]["visit"].as_u64().unwrap()).unwrap();
    let _go = h
        .dispatch(Action::ContinueStreamRun {
            run_id: sw_run_id,
            visit: sw_visit,
            choice: StreamRunChoice::Follow {
                port: "build".to_owned(),
                agent: None,
            },
        })
        .unwrap();
    wait_until("switch_child build running", || {
        let _p = h.core.run_workflows();
        h.core.stream_runs(switch_child).unwrap()[0].state == StreamRunState::Running
    });
    let cur = h.core.workflow(att_id).unwrap().workflow;
    let mut rev2_def = cur.definition;
    "Revision switchable v2".clone_into(&mut rev2_def.name);
    h.edit_current(rev2_def);
    let rev2 = h.core.workflow(att_id).unwrap().workflow.revision;
    let _app2 = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: att_id,
            revision: rev2,
        })
        .unwrap();
    let same_id_switch = body(&tool(
        &socket,
        &token,
        "start_stream_workflow",
        &json!({"workflowId": att_id, "streamId": switch_child}),
    ));
    assert_eq!(same_id_switch["queuedSwitch"], true, "{same_id_switch}");
    assert_eq!(same_id_switch["requestedWorkflowId"], att_id.to_string());
    let _stop_sw = h.dispatch(Action::StopStreamRun { run_id: sw_run_id });

    // Out-of-tree stopped Flow step: caller can read it (cross_stream_reads=true) but cannot orchestrate (cross_stream_orchestration=false) -> retryableByAgent is false, humanOnly is false.
    let ActionOutcome::StreamRunUpdated { run: out_run } = h
        .dispatch(Action::AttachWorkflow {
            stream_id: outside,
            workflow_id: att_id,
        })
        .unwrap()
    else {
        panic!("expected StreamRunUpdated");
    };
    let _go_out = h
        .dispatch(Action::ContinueStreamRun {
            run_id: out_run.id,
            visit: out_run.visit,
            choice: StreamRunChoice::Follow {
                port: "build".to_owned(),
                agent: None,
            },
        })
        .unwrap();
    wait_until("outside build running", || {
        let _p = h.core.run_workflows();
        h.core.stream_runs(outside).unwrap()[0].state == StreamRunState::Running
    });
    let _stop_out = h
        .dispatch(Action::StopStreamRun { run_id: out_run.id })
        .unwrap();
    let inspected_out = body(&tool(
        &socket,
        &token,
        "get_workflow_run",
        &json!({"runId": out_run.id}),
    ));
    assert_eq!(inspected_out["pendingHumanGate"]["humanOnly"], false);
    assert_eq!(
        inspected_out["pendingHumanGate"]["retryableByAgent"], false,
        "caller without cross-stream orchestration must not see retryableByAgent=true on out-of-tree run: {inspected_out}"
    );

    // 4. Routine handoff from an agent-started run carries launch restriction onto the handed-off attached workflow.
    let mut ho_step = task_node("step", "reply ok".to_owned());
    if let NodeBody::AgentTask { provider, .. } = &mut ho_step.body {
        *provider = Some(SessionProvider::Codex);
    }
    let handoff_wf = manual_routine(
        &h,
        fixture.repository,
        vec![ho_step],
        vec![edge("trigger", "next", "step"), edge("step", "next", "end")],
    );
    let cur_h = h.core.workflow(handoff_wf).unwrap().workflow;
    let mut h_def = cur_h.definition;
    if let Some(end_node) = h_def.nodes.iter_mut().find(|n| n.id == "end")
        && let NodeBody::End { handoff, .. } = &mut end_node.body
    {
        *handoff = Some(WorkflowHandoff::Workflow {
            workflow_id: att_id,
            node_id: Some("build".to_owned()),
        });
    }
    h.edit_current(h_def);
    enable_workflow(&h, handoff_wf);
    let started_ho = body(&tool(
        &socket,
        &token,
        "run_workflow",
        &json!({"workflowId": handoff_wf}),
    ));
    let ho_run_id = WorkflowRunId::parse(started_ho["run"]["id"].as_str().unwrap()).unwrap();
    // Flip default_agent to Antigravity (Full access under allow_automatic_full_access=true)
    // before the handoff attaches and launches the unpinned build step.
    let _set_agy = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: SessionProvider::Antigravity,
            },
        })
        .unwrap();
    wait_until(
        "handoff routine finishes and handed-off build step is blocked by Full access",
        || {
            let _p = h.core.run_workflows();
            let Some(stream_id) = h
                .core
                .workflow(handoff_wf)
                .unwrap()
                .runs
                .into_iter()
                .find(|r| r.id == ho_run_id && r.status == WorkflowRunStatus::Succeeded)
                .and_then(|r| r.stream_id)
            else {
                return false;
            };
            h.core
                .stream_runs(stream_id)
                .unwrap()
                .first()
                .is_some_and(|sr| {
                    sr.state == StreamRunState::NeedsYou
                        && sr
                            .detail
                            .as_deref()
                            .is_some_and(|d| d.contains("Full access"))
                })
        },
    );

    let _stopped = h.dispatch(Action::InterruptSession {
        session_id: session.id,
    });
}
