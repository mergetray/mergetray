//! Starting, retrying, cancelling, and inspecting workflow runs via MCP.

use rusqlite::{Connection, OptionalExtension as _};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::actions::{Action, ActionOutcome, Actor};
use crate::db;
use crate::error::CoreError;
use crate::ids::{ReviewCommentId, SessionId, StreamId, StreamRunId, WorkflowId, WorkflowRunId};
use crate::policy::stream_in_tree;
use crate::service::Core;
use crate::sessions::{SessionProvider, store as session_store};
use crate::workflows::attached::{StreamRun, StreamRunChoice, StreamRunState};
use crate::workflows::{NodeBody, WorkflowRun, WorkflowRunStatus, WorkflowTarget};

use super::catalog::SessionToolScope;

const fn default_limit() -> u32 {
    20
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
    ListWorkflowRuns {
        workflow_id: Option<WorkflowId>,
        stream_id: Option<StreamId>,
        #[serde(default)]
        active_only: bool,
        #[serde(default = "default_limit")]
        limit: u32,
    },
    GetWorkflowRun {
        run_id: Uuid,
    },
    RunWorkflow {
        workflow_id: WorkflowId,
        request_id: Option<String>,
    },
    StartStreamWorkflow {
        workflow_id: WorkflowId,
        stream_id: Option<StreamId>,
        provider: Option<SessionProvider>,
        comment_ids: Option<Vec<ReviewCommentId>>,
    },
    RetryWorkflowRun {
        run_id: Uuid,
        request_id: Option<String>,
    },
    CancelWorkflowRun {
        run_id: Uuid,
    },
}

pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: Request = super::parse_request(name, args)?;
    let actor = Actor::Agent { session_id };
    match request {
        Request::ListWorkflowRuns {
            workflow_id,
            stream_id,
            active_only,
            limit,
        } => list_workflow_runs(
            core,
            root_id,
            scope,
            workflow_id,
            stream_id,
            active_only,
            limit,
        ),
        Request::GetWorkflowRun { run_id } => get_workflow_run(core, root_id, scope, run_id),
        Request::RunWorkflow {
            workflow_id,
            request_id,
        } => run_workflow(
            core,
            actor,
            root_id,
            scope.cross_stream_reads,
            workflow_id,
            request_id,
        ),
        Request::StartStreamWorkflow {
            workflow_id,
            stream_id,
            provider,
            comment_ids,
        } => start_stream_workflow(
            core,
            session_id,
            root_id,
            scope,
            workflow_id,
            stream_id,
            provider,
            comment_ids,
        ),
        Request::RetryWorkflowRun { run_id, request_id } => {
            retry_workflow_run(core, actor, root_id, scope, run_id, request_id)
        }
        Request::CancelWorkflowRun { run_id } => {
            cancel_workflow_run(core, actor, root_id, scope, run_id)
        }
    }
}

fn run_workflow(
    core: &Core,
    actor: Actor,
    root_id: StreamId,
    cross_stream_reads: bool,
    workflow_id: WorkflowId,
    request_id: Option<String>,
) -> Result<Value, CoreError> {
    let request_id = request_id.unwrap_or_else(|| Uuid::now_v7().to_string());
    let outcome = core.dispatch(
        actor,
        Action::RunWorkflowNow {
            workflow_id,
            request_id,
        },
    )?;
    let ActionOutcome::WorkflowRunUpdated { run } = outcome else {
        return Err(CoreError::invalid("Unexpected workflow run result."));
    };
    let conn = core.lock()?;
    let batch = if run.batch_run_ids.len() > 1 {
        let mut loaded = Vec::with_capacity(run.batch_run_ids.len());
        for &batch_id in &run.batch_run_ids {
            if batch_id == run.id {
                loaded.push(run.clone());
            } else if let Ok(other) = crate::workflows::runs::load(&conn, batch_id) {
                loaded.push(Box::new(other));
            }
        }
        if loaded.is_empty() { vec![run] } else { loaded }
    } else {
        vec![run]
    };
    let run_ids: Vec<WorkflowRunId> = batch.iter().map(|item| item.id).collect();
    let mut rendered = Vec::with_capacity(batch.len());
    for item in &batch {
        rendered.push(workflow_run_mutation_response(
            &conn,
            root_id,
            cross_stream_reads,
            item,
        )?);
    }
    let Some(mut primary) = rendered.first().cloned() else {
        return Err(CoreError::invalid("Unexpected empty workflow run batch."));
    };
    let runs: Vec<Value> = rendered
        .into_iter()
        .filter_map(|mut entry| entry.as_object_mut().and_then(|map| map.remove("run")))
        .collect();
    if let Some(map) = primary.as_object_mut() {
        let _prev = map.insert("runIds".to_owned(), json!(run_ids));
        let _prev = map.insert("runs".to_owned(), Value::Array(runs));
    }
    Ok(primary)
}

#[expect(
    clippy::too_many_arguments,
    reason = "maps all start_stream_workflow MCP parameters and caller scope"
)]
fn start_stream_workflow(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    workflow_id: WorkflowId,
    stream_id: Option<StreamId>,
    provider: Option<SessionProvider>,
    comment_ids: Option<Vec<ReviewCommentId>>,
) -> Result<Value, CoreError> {
    let stream_id = stream_id.unwrap_or(root_id);
    let actor = Actor::Agent { session_id };
    let (is_attached, default_provider) = {
        let conn = core.lock()?;
        let workflow = crate::workflows::store::require(&conn, workflow_id)?;
        let caller_provider = session_store::require_session(&conn, session_id)?.provider;
        (workflow.definition.attached.is_some(), caller_provider)
    };
    if is_attached {
        if provider.is_some() || comment_ids.is_some() {
            return Err(CoreError::invalid(
                "Attached stream workflows don't accept provider or commentIds overrides.",
            ));
        }
        let outcome = core.dispatch(
            actor,
            Action::AttachWorkflow {
                stream_id,
                workflow_id,
            },
        )?;
        let ActionOutcome::StreamRunUpdated { run } = outcome else {
            return Err(CoreError::invalid("Unexpected stream workflow run result."));
        };
        let conn = core.lock()?;
        stream_run_mutation_response(&conn, root_id, scope, &run, Some(workflow_id))
    } else {
        let outcome = core.dispatch(
            actor,
            Action::StartWorkflowInStream {
                stream_id,
                workflow_id,
                provider: provider.unwrap_or(default_provider),
                comment_ids,
            },
        )?;
        let ActionOutcome::WorkflowRunUpdated { run } = outcome else {
            return Err(CoreError::invalid("Unexpected workflow run result."));
        };
        let conn = core.lock()?;
        workflow_run_mutation_response(&conn, root_id, scope.cross_stream_reads, &run)
    }
}

fn retry_workflow_run(
    core: &Core,
    actor: Actor,
    root_id: StreamId,
    scope: SessionToolScope,
    run_id: Uuid,
    request_id: Option<String>,
) -> Result<Value, CoreError> {
    let lookup = {
        let conn = core.lock()?;
        locate_run(&conn, run_id)?
    };
    match lookup {
        LocatedRun::Workflow(id) => {
            let request_id = request_id.unwrap_or_else(|| Uuid::now_v7().to_string());
            let outcome = core.dispatch(
                actor,
                Action::RetryWorkflowRun {
                    run_id: id,
                    request_id,
                },
            )?;
            let ActionOutcome::WorkflowRunUpdated { run } = outcome else {
                return Err(CoreError::invalid("Unexpected workflow run result."));
            };
            let conn = core.lock()?;
            workflow_run_mutation_response(&conn, root_id, scope.cross_stream_reads, &run)
        }
        LocatedRun::Stream(run) => {
            let outcome = core.dispatch(
                actor,
                Action::ContinueStreamRun {
                    run_id: run.id,
                    visit: run.visit,
                    choice: StreamRunChoice::Start { agent: None },
                },
            )?;
            let ActionOutcome::StreamRunUpdated { run } = outcome else {
                return Err(CoreError::invalid("Unexpected stream workflow run result."));
            };
            let conn = core.lock()?;
            stream_run_mutation_response(&conn, root_id, scope, &run, None)
        }
    }
}

fn cancel_workflow_run(
    core: &Core,
    actor: Actor,
    root_id: StreamId,
    scope: SessionToolScope,
    run_id: Uuid,
) -> Result<Value, CoreError> {
    let lookup = {
        let conn = core.lock()?;
        locate_run(&conn, run_id)?
    };
    match lookup {
        LocatedRun::Workflow(id) => {
            let outcome = core.dispatch(actor, Action::CancelWorkflowRun { run_id: id })?;
            let ActionOutcome::WorkflowRunUpdated { run } = outcome else {
                return Err(CoreError::invalid("Unexpected workflow run result."));
            };
            let conn = core.lock()?;
            workflow_run_mutation_response(&conn, root_id, scope.cross_stream_reads, &run)
        }
        LocatedRun::Stream(run) => {
            let outcome = core.dispatch(actor, Action::StopStreamRun { run_id: run.id })?;
            let ActionOutcome::StreamRunUpdated { run } = outcome else {
                return Err(CoreError::invalid("Unexpected stream workflow run result."));
            };
            let conn = core.lock()?;
            stream_run_mutation_response(&conn, root_id, scope, &run, None)
        }
    }
}

enum LocatedRun {
    Workflow(WorkflowRunId),
    Stream(Box<StreamRun>),
}

fn locate_run(conn: &Connection, id: Uuid) -> Result<LocatedRun, CoreError> {
    let wf_id = WorkflowRunId::from_uuid(id);
    if conn
        .query_row(
            "SELECT 1 FROM workflow_runs WHERE id = ?1",
            [wf_id],
            |_row| Ok(()),
        )
        .optional()?
        .is_some()
    {
        return Ok(LocatedRun::Workflow(wf_id));
    }
    let stream_run_id = StreamRunId::from_uuid(id);
    if let Some(run) = conn
        .query_row(
            "SELECT run_json FROM stream_runs WHERE id = ?1",
            [stream_run_id],
            |row| db::json_column::<StreamRun>(row, 0),
        )
        .optional()?
    {
        return Ok(LocatedRun::Stream(Box::new(run)));
    }
    Err(CoreError::not_found("Workflow run", &wf_id))
}

fn list_workflow_runs(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    workflow_id: Option<WorkflowId>,
    stream_id: Option<StreamId>,
    active_only: bool,
    limit: u32,
) -> Result<Value, CoreError> {
    let conn = core.lock()?;
    if let Some(target_stream) = stream_id {
        ensure_read_stream(&conn, root_id, target_stream, scope.cross_stream_reads)?;
    }
    let max = usize::try_from(limit).unwrap_or(20);

    let mut wf_stmt = conn.prepare(
        "SELECT run_json FROM workflow_runs
         WHERE (?1 IS NULL OR workflow_id = ?1)
           AND (?2 IS NULL OR stream_id = ?2)
         ORDER BY queued_at DESC, id DESC",
    )?;
    let wf_rows = wf_stmt
        .query_map(rusqlite::params![workflow_id, stream_id], |row| {
            db::json_column::<WorkflowRun>(row, 0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut workflow_runs = Vec::new();
    for run in wf_rows {
        if active_only && !is_workflow_run_active(run.status) {
            continue;
        }
        if !can_read_workflow_run(&conn, root_id, &run, scope.cross_stream_reads)? {
            continue;
        }
        workflow_runs.push(workflow_run_summary(&run));
        if workflow_runs.len() >= max {
            break;
        }
    }

    let mut sr_stmt = conn.prepare(
        "SELECT run_json FROM stream_runs
         WHERE (?1 IS NULL OR workflow_id = ?1)
           AND (?2 IS NULL OR stream_id = ?2)
         ORDER BY started_at DESC, rowid DESC",
    )?;
    let sr_rows = sr_stmt
        .query_map(rusqlite::params![workflow_id, stream_id], |row| {
            db::json_column::<StreamRun>(row, 0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut stream_runs = Vec::new();
    for run in sr_rows {
        if active_only && !is_stream_run_active(run.state) {
            continue;
        }
        if !can_read_stream_run(&conn, root_id, run.stream_id, scope.cross_stream_reads)? {
            continue;
        }
        stream_runs.push(stream_run_summary(&conn, root_id, scope, &run)?);
        if stream_runs.len() >= max {
            break;
        }
    }

    Ok(json!({
        "workflowRuns": workflow_runs,
        "streamRuns": stream_runs,
    }))
}

fn get_workflow_run(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    run_id: Uuid,
) -> Result<Value, CoreError> {
    let conn = core.lock()?;
    match locate_run(&conn, run_id)? {
        LocatedRun::Workflow(id) => {
            let run = crate::workflows::runs::load(&conn, id)?;
            if !can_read_workflow_run(&conn, root_id, &run, scope.cross_stream_reads)? {
                return Err(CoreError::invalid(
                    "This session can only inspect runs in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
                ));
            }
            Ok(workflow_run_detail(&run))
        }
        LocatedRun::Stream(run) => {
            ensure_read_stream(&conn, root_id, run.stream_id, scope.cross_stream_reads)?;
            stream_run_detail(&conn, root_id, scope, &run)
        }
    }
}

fn can_read_stream_run(
    conn: &Connection,
    root_id: StreamId,
    target_id: StreamId,
    cross_stream_reads: bool,
) -> Result<bool, CoreError> {
    if cross_stream_reads {
        return Ok(true);
    }
    let stream = db::require_stream(conn, target_id)?;
    stream_in_tree(conn, root_id, &stream)
}

fn ensure_read_stream(
    conn: &Connection,
    root_id: StreamId,
    target_id: StreamId,
    cross_stream_reads: bool,
) -> Result<(), CoreError> {
    if can_read_stream_run(conn, root_id, target_id, cross_stream_reads)? {
        return Ok(());
    }
    Err(CoreError::invalid(
        "This session can only inspect runs in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
    ))
}

fn workflow_run_mutation_response(
    conn: &Connection,
    root_id: StreamId,
    cross_stream_reads: bool,
    run: &WorkflowRun,
) -> Result<Value, CoreError> {
    if can_read_workflow_run(conn, root_id, run, cross_stream_reads)? {
        return Ok(workflow_run_detail(run));
    }
    Ok(json!({
        "kind": "workflow_run",
        "run": {
            "id": run.id,
            "workflowId": run.workflow_id,
            "status": run.status,
            "streamId": run.stream_id,
            "detailsRedacted": true,
        },
        "pendingHumanReview": Value::Null,
        "detailsRedacted": true,
    }))
}

fn stream_run_mutation_response(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    run: &StreamRun,
    requested_workflow_id: Option<WorkflowId>,
) -> Result<Value, CoreError> {
    let queued_switch = requested_workflow_id.is_some_and(|requested| {
        run.switch_to
            .as_ref()
            .is_some_and(|next| next.definition.id == requested)
    });
    let mut response =
        if can_read_stream_run(conn, root_id, run.stream_id, scope.cross_stream_reads)? {
            stream_run_detail(conn, root_id, scope, run)?
        } else {
            json!({
                "kind": "stream_run",
                "run": {
                    "id": run.id,
                    "streamId": run.stream_id,
                    "workflowId": run.workflow_id,
                    "state": run.state,
                    "switchToWorkflowId": run.switch_to.as_ref().map(|next| next.definition.id),
                    "detailsRedacted": true,
                },
                "pendingHumanReview": Value::Null,
                "pendingHumanGate": Value::Null,
                "detailsRedacted": true,
            })
        };
    if queued_switch && let Some(map) = response.as_object_mut() {
        let _prev = map.insert("queuedSwitch".to_owned(), Value::Bool(true));
        let _prev = map.insert(
            "requestedWorkflowId".to_owned(),
            json!(requested_workflow_id),
        );
    }
    Ok(response)
}

pub(super) fn can_read_workflow_run(
    conn: &Connection,
    root_id: StreamId,
    run: &WorkflowRun,
    cross_stream_reads: bool,
) -> Result<bool, CoreError> {
    if cross_stream_reads || run.definition.target == WorkflowTarget::NewStream {
        return Ok(true);
    }
    let Some(stream_id) = run.stream_id else {
        return Ok(false);
    };
    let stream = db::require_stream(conn, stream_id)?;
    stream_in_tree(conn, root_id, &stream)
}

const fn is_workflow_run_active(status: WorkflowRunStatus) -> bool {
    matches!(
        status,
        WorkflowRunStatus::Queued
            | WorkflowRunStatus::Preparing
            | WorkflowRunStatus::Running
            | WorkflowRunStatus::Waiting
            | WorkflowRunStatus::Review
    )
}

const fn is_stream_run_active(state: StreamRunState) -> bool {
    matches!(
        state,
        StreamRunState::Ready | StreamRunState::Running | StreamRunState::NeedsYou
    )
}

const fn node_kind(body: &NodeBody) -> &'static str {
    match body {
        NodeBody::Trigger { .. } => "trigger",
        NodeBody::AgentTask { .. } => "agent_task",
        NodeBody::DirectAction { .. } => "direct_action",
        NodeBody::Wait { .. } => "wait",
        NodeBody::Branch { .. } => "branch",
        NodeBody::HumanReview { .. } => "human_review",
        NodeBody::Planning => "planning",
        NodeBody::Check { .. } => "check",
        NodeBody::YourTurn { .. } => "your_turn",
        NodeBody::End { .. } => "end",
    }
}

fn pending_human_review(run: &WorkflowRun) -> Value {
    if run.status != WorkflowRunStatus::Review {
        return Value::Null;
    }
    let Some(node) = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor)
    else {
        return Value::Null;
    };
    let NodeBody::HumanReview {
        question,
        choices,
        answer_variable,
    } = &node.body
    else {
        return Value::Null;
    };
    let step_index = u32::try_from(run.steps.len().saturating_sub(1)).unwrap_or(u32::MAX);
    json!({
        "nodeId": node.id,
        "label": node.label,
        "stepIndex": step_index,
        "question": question,
        "choices": choices,
        "answerVariable": answer_variable,
        "humanOnly": true,
    })
}

fn pending_stream_human_gate(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    run: &StreamRun,
) -> Result<Value, CoreError> {
    if run.state != StreamRunState::NeedsYou {
        return Ok(Value::Null);
    }
    let node = run.cursor_node();
    let task = node.and_then(|node| match &node.body {
        NodeBody::YourTurn { task } => Some(task),
        NodeBody::Trigger { .. }
        | NodeBody::AgentTask { .. }
        | NodeBody::DirectAction { .. }
        | NodeBody::Wait { .. }
        | NodeBody::Branch { .. }
        | NodeBody::HumanReview { .. }
        | NodeBody::Planning
        | NodeBody::Check { .. }
        | NodeBody::End { .. } => None,
    });
    let structurally_retryable = run.is_retryable_flow_agent_step()
        && !crate::policy::stream_run_uses_full_access(conn, run)?;
    let pr_closed = crate::pulls::store::for_stream(conn, run.stream_id)?
        .is_some_and(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Closed);
    let can_orchestrate = scope.workflow_runs
        && (scope.cross_stream_orchestration
            || stream_in_tree(conn, root_id, &db::require_stream(conn, run.stream_id)?)?);
    let retryable_by_agent = structurally_retryable && !pr_closed && can_orchestrate;
    Ok(json!({
        "nodeId": node.map(|node| node.id.as_str()),
        "label": node.map(|node| node.label.as_str()),
        "nodeKind": node.map(|node| node_kind(&node.body)),
        "task": task,
        "detail": run.detail,
        "held": run.held,
        "humanOnly": !structurally_retryable,
        "retryableByAgent": retryable_by_agent,
    }))
}

fn workflow_run_summary(run: &WorkflowRun) -> Value {
    let current_node = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor);
    json!({
        "id": run.id,
        "workflowId": run.workflow_id,
        "workflowName": run.definition.name,
        "revision": run.revision,
        "provider": run.provider,
        "status": run.status,
        "trigger": run.trigger,
        "retryOf": run.retry_of,
        "cursor": run.cursor,
        "currentNodeLabel": current_node.map(|node| node.label.as_str()),
        "currentNodeKind": current_node.map(|node| node_kind(&node.body)),
        "streamId": run.stream_id,
        "repositoryId": run.repository(),
        "queuedAt": run.queued_at,
        "finishedAt": run.finished_at,
        "detail": run.detail,
        "result": run.result,
        "needsAttention": run.needs_attention,
        "pendingHumanReview": pending_human_review(run),
    })
}

fn workflow_run_detail(run: &WorkflowRun) -> Value {
    let current_node = run
        .definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor)
        .map(|node| {
            json!({
                "id": node.id,
                "label": node.label,
                "kind": node_kind(&node.body),
            })
        });
    json!({
        "kind": "workflow_run",
        "run": {
            "id": run.id,
            "workflowId": run.workflow_id,
            "workflowName": run.definition.name,
            "revision": run.revision,
            "provider": run.provider,
            "status": run.status,
            "trigger": run.trigger,
            "retryOf": run.retry_of,
            "cursor": run.cursor,
            "currentNode": current_node,
            "streamId": run.stream_id,
            "repositoryId": run.repository(),
            "variables": run.variables,
            "scheduledFor": run.scheduled_for,
            "queuedAt": run.queued_at,
            "finishedAt": run.finished_at,
            "detail": run.detail,
            "stopRequested": run.stop_requested,
            "result": run.result,
            "needsAttention": run.needs_attention,
            "reviewedAt": run.reviewed_at,
            "steps": run.steps,
        },
        "pendingHumanReview": pending_human_review(run),
    })
}

fn stream_run_summary(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    run: &StreamRun,
) -> Result<Value, CoreError> {
    let current_node = run.cursor_node();
    Ok(json!({
        "id": run.id,
        "streamId": run.stream_id,
        "workflowId": run.workflow_id,
        "workflowName": run.definition.name,
        "revision": run.revision,
        "cursor": run.cursor,
        "currentNodeLabel": current_node.map(|node| node.label.as_str()),
        "currentNodeKind": current_node.map(|node| node_kind(&node.body)),
        "activeStateAction": run.active_state_action,
        "switchToWorkflowId": run.switch_to.as_ref().map(|next| next.definition.id),
        "visit": run.visit,
        "state": run.state,
        "detail": run.detail,
        "held": run.held,
        "startedAt": run.started_at,
        "finishedAt": run.finished_at,
        "pendingHumanGate": pending_stream_human_gate(conn, root_id, scope, run)?,
    }))
}

fn stream_run_detail(
    conn: &Connection,
    root_id: StreamId,
    scope: SessionToolScope,
    run: &StreamRun,
) -> Result<Value, CoreError> {
    let current_node = run.cursor_node().map(|node| {
        json!({
            "id": node.id,
            "label": node.label,
            "kind": node_kind(&node.body),
        })
    });
    Ok(json!({
        "kind": "stream_run",
        "run": {
            "id": run.id,
            "streamId": run.stream_id,
            "workflowId": run.workflow_id,
            "workflowName": run.definition.name,
            "revision": run.revision,
            "cursor": run.cursor,
            "currentNode": current_node,
            "activeStateAction": run.active_state_action,
            "switchToWorkflowId": run.switch_to.as_ref().map(|next| next.definition.id),
            "visit": run.visit,
            "state": run.state,
            "detail": run.detail,
            "held": run.held,
            "personStarted": run.person_started,
            "steps": run.steps,
            "startedAt": run.started_at,
            "finishedAt": run.finished_at,
        },
        "pendingHumanReview": Value::Null,
        "pendingHumanGate": pending_stream_human_gate(conn, root_id, scope, run)?,
    }))
}
