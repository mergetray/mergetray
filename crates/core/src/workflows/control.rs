//! Decisions and durable pauses. Parked cursors hold no execution slot.
use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::Value;

use super::{
    BranchCondition, ConditionOperator, NodeBody, WaitUntil, WorkflowRun,
    WorkflowRunStatus as Status, WorkflowState, runs, store,
};
use crate::actions::{Action, ActionOutcome, Actor};
use crate::db::{WORKFLOW_UNFINISHED_STATUSES, WORKFLOW_WAITING_STATUSES};
use crate::error::CoreError;
use crate::ids::{ActionId, WorkflowId, WorkflowRunId};
use crate::service::Core;
use crate::time::Timestamp;
use crate::workflows::StopRequest;

pub(super) fn matches(
    condition: &BranchCondition,
    variables: &std::collections::BTreeMap<String, Value>,
) -> bool {
    let value = variables
        .get(&condition.variable)
        .filter(|value| !value.is_null());
    let expected = serde_json::from_str::<Value>(&condition.value)
        .unwrap_or_else(|_| Value::String(condition.value.clone()));
    let equal =
        value == Some(&expected) || value.and_then(Value::as_str) == Some(condition.value.as_str());
    match condition.operator {
        ConditionOperator::IsSet => value.is_some(),
        ConditionOperator::IsNotSet => value.is_none(),
        ConditionOperator::Equals => equal,
        ConditionOperator::NotEquals => !equal,
        ConditionOperator::Contains => match value {
            Some(Value::String(text)) => text.contains(&condition.value),
            Some(Value::Array(values)) => values.iter().any(|value| {
                value == &expected || value.as_str() == Some(condition.value.as_str())
            }),
            _ => false,
        },
    }
}

fn body(run: &WorkflowRun) -> Result<&NodeBody, CoreError> {
    run.definition
        .nodes
        .iter()
        .find(|node| node.id == run.cursor)
        .map(|node| &node.body)
        .ok_or_else(|| CoreError::invalid("The workflow cursor points to a missing step."))
}

pub(super) fn wait_reason(
    conn: &Connection,
    run: &WorkflowRun,
    now: Timestamp,
) -> Result<Option<String>, CoreError> {
    let NodeBody::Wait { until } = body(run)? else {
        return Err(CoreError::invalid("This workflow step is not a wait."));
    };
    let step = run
        .steps
        .last()
        .ok_or_else(|| CoreError::invalid("The wait has no recorded step."))?;
    Ok(match until {
        WaitUntil::Duration { minutes }
            if now >= step.started_at.plus_millis(i64::from(*minutes) * 60_000) =>
        {
            Some(format!("Wait duration of {minutes} minutes passed."))
        }
        WaitUntil::PrCondition { rule } => crate::pulls::store::for_stream(
            conn,
            run.stream_id
                .ok_or_else(|| CoreError::invalid("The wait has no stream."))?,
        )?
        .filter(|pull| crate::readiness::pr_condition_matches(&pull.snapshot, *rule))
        .map(|pull| {
            format!(
                "PR #{} now meets {rule} on this run's stream.",
                pull.snapshot.number
            )
        }),
        WaitUntil::Webhook {
            trigger_id: Some(trigger),
        } => {
            let matched: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE recorded_sequence > ?1 AND kind = 'external_event_received' AND json_extract(payload_json, '$.matched') = 1 AND json_extract(payload_json, '$.triggerId') = ?2)", params![run.wait_event_cursor, trigger], |row| row.get(0))?;
            matched.then(|| "A matching trigger delivery arrived after this wait began.".to_owned())
        }
        WaitUntil::Duration { .. } | WaitUntil::Webhook { .. } => None,
    })
}

pub(super) fn expired(workflow: &super::Workflow, now: Timestamp) -> bool {
    workflow.state != WorkflowState::Draft
        && workflow
            .started_at
            .zip(workflow.definition.overall_duration_minutes)
            .is_some_and(|(start, minutes)| now >= start.plus_millis(i64::from(minutes) * 60_000))
}

pub(super) fn cancel_parked(
    conn: &Connection,
    workflow: WorkflowId,
    action: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let mut statement = conn.prepare(&format!("SELECT run_json FROM workflow_runs WHERE workflow_id = ?1 AND status IN {WORKFLOW_WAITING_STATUSES}"))?;
    let pending = statement
        .query_map([workflow], |row| {
            crate::db::json_column::<WorkflowRun>(row, 0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for mut run in pending {
        if run.stop_requested.is_none() {
            run.stop_requested = Some(StopRequest::Cancel);
            run.detail = Some("Cancelled: the workflow was archived.".to_owned());
        }
        let _stopped = runs::requested_stop(&mut run, now);
        runs::save(conn, &mut run, Some(action))?;
    }
    Ok(())
}

impl Core {
    pub(super) fn park_workflow_run(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        body: &NodeBody,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut run = runs::load(tx, run_id)?;
            if run.stop_requested.is_none()
                && store::require(tx, run.workflow_id)?.state == WorkflowState::Archived
            {
                run.stop_requested = Some(StopRequest::Cancel);
                run.detail = Some("Cancelled: the workflow was archived.".to_owned());
            }
            if !runs::requested_stop(&mut run, self.now()) {
                if let NodeBody::HumanReview { question, .. } = body {
                    run.status = Status::Review;
                    run.needs_attention = true;
                    run.detail = Some(question.clone());
                    run.result = runs::result(tx, &run)?;
                    if let Some(stream) = run.stream_id {
                        crate::snooze::wake_for_result(tx, stream, self.now(), Some(id))?;
                    }
                } else {
                    run.status = Status::Waiting;
                    run.detail = Some("Waiting for the step's condition.".to_owned());
                }
                if let Some(step) = run.steps.last_mut() {
                    step.detail.clone_from(&run.detail);
                }
            }
            runs::save(tx, &mut run, Some(id))?;
            Ok(ActionOutcome::WorkflowRunUpdated { run: Box::new(run) })
        })
    }

    pub(crate) fn resume_workflow_waits(&self) -> Result<u32, CoreError> {
        let ready = {
            let conn = self.lock()?;
            let mut statement =
                conn.prepare("SELECT run_json FROM workflow_runs r JOIN workflows w ON w.id = r.workflow_id WHERE r.status = 'waiting' AND w.state NOT IN ('paused', 'archived')")?;
            let runs = statement
                .query_map([], |row| crate::db::json_column::<WorkflowRun>(row, 0))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut ready = Vec::new();
            for run in runs {
                if wait_reason(&conn, &run, self.now())?.is_some() {
                    ready.push(run.id);
                }
            }
            ready
        };
        for run_id in &ready {
            let _outcome = self.dispatch(
                Actor::Automation,
                Action::AdvanceWorkflowRun { run_id: *run_id },
            )?;
        }
        Ok(u32::try_from(ready.len()).unwrap_or(u32::MAX))
    }

    pub(crate) fn expire_bounded_workflows(&self) -> Result<u32, CoreError> {
        let workflows = store::bounded_active(&*self.lock()?)?;
        let mut count = 0_u32;
        for workflow in workflows {
            if expired(&workflow, self.now()) {
                let _outcome = self.dispatch(
                    Actor::Automation,
                    Action::ExpireWorkflow {
                        workflow_id: workflow.definition.id,
                    },
                )?;
                count = count.saturating_add(1);
            }
        }
        Ok(count)
    }

    pub(crate) fn expire_workflow(
        &self,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<ActionOutcome, CoreError> {
        let sessions = {
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let workflow = store::require(&tx, workflow_id)?;
            if !expired(&workflow, self.now()) {
                return Err(CoreError::invalid(
                    "This workflow has not reached its overall deadline.",
                ));
            }
            let explanation = runs::OVERALL_EXPIRED;
            let _outcome =
                self.change_workflow_state(&tx, id, workflow, WorkflowState::Archived)?;
            let _rows = tx.execute(
                "UPDATE workflows SET state_reason = ?2 WHERE id = ?1",
                params![workflow_id, explanation],
            )?;
            let mut statement = tx.prepare(&format!("SELECT run_json FROM workflow_runs WHERE workflow_id = ?1 AND status IN {WORKFLOW_UNFINISHED_STATUSES}"))?;
            let pending = statement
                .query_map([workflow_id], |row| {
                    crate::db::json_column::<WorkflowRun>(row, 0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            let mut sessions = Vec::new();
            if pending.is_empty() {
                self.request_expiration_review(&tx, id, workflow_id)?;
            }
            for mut run in pending {
                if run.stop_requested.is_none() {
                    run.stop_requested = Some(StopRequest::Deadline);
                    run.detail = Some(explanation.to_owned());
                }
                if matches!(run.status, Status::Preparing | Status::Running) {
                    if let Some(session) = run.steps.last().and_then(|step| step.session_id) {
                        sessions.push(session);
                        crate::sessions::results::unsuccessful(
                            &tx,
                            session,
                            run.detail.as_deref().unwrap_or(explanation),
                        )?;
                    }
                } else {
                    let _stopped = runs::requested_stop(&mut run, self.now());
                }
                runs::save(&tx, &mut run, Some(id))?;
            }
            tx.commit()?;
            sessions
        };
        for session in sessions {
            self.stop_run_session(session)?;
        }
        self.commit(id, |tx| {
            Ok(ActionOutcome::WorkflowSaved {
                workflow: Box::new(store::require(tx, workflow_id)?),
            })
        })
    }

    fn request_expiration_review(
        &self,
        tx: &Connection,
        id: ActionId,
        workflow_id: WorkflowId,
    ) -> Result<(), CoreError> {
        let latest = tx.query_row("SELECT run_json FROM workflow_runs WHERE workflow_id = ?1 ORDER BY queued_at DESC, id DESC LIMIT 1", [workflow_id], |row| crate::db::json_column::<WorkflowRun>(row, 0)).optional()?;
        if let Some(mut run) = latest {
            run.needs_attention = true;
            run.reviewed_at = None;
            runs::save(tx, &mut run, Some(id))?;
            if let Some(stream) = run.stream_id {
                crate::snooze::wake_for_result(tx, stream, self.now(), Some(id))?;
            }
            crate::db::insert_event(
                tx,
                &self.event(
                    id,
                    run.stream_id,
                    crate::db::existing_repository_id(tx, run.repository())?,
                    crate::events::EventPayload::WorkflowRunChanged {
                        workflow_id,
                        run_id: run.id,
                        status: run.status,
                        node_id: run.cursor,
                    },
                ),
            )?;
        }
        Ok(())
    }

    pub(crate) fn answer_workflow_review(
        &self,
        id: ActionId,
        run_id: WorkflowRunId,
        step_index: u32,
        choice_id: &str,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let mut run = runs::load(tx, run_id)?;
            if run.status != Status::Review
                || u32::try_from(run.steps.len().saturating_sub(1)).ok() != Some(step_index)
            {
                return Err(CoreError::invalid(
                    "This review step is no longer waiting for an answer.",
                ));
            }
            if expired(&store::require(tx, run.workflow_id)?, self.now()) {
                return Err(CoreError::invalid(
                    "This workflow reached its overall deadline.",
                ));
            }
            let NodeBody::HumanReview {
                choices,
                answer_variable,
                ..
            } = body(&run)?
            else {
                return Err(CoreError::invalid(
                    "This workflow step is not a human review.",
                ));
            };
            let choice = choices
                .iter()
                .find(|choice| choice.id == choice_id)
                .ok_or_else(|| CoreError::invalid("That choice is not offered by this review."))?;
            let detail = format!("Chose '{}' ({}).", choice.label, choice.id);
            if let Some(variable) = answer_variable.clone() {
                let _previous = run
                    .variables
                    .insert(variable, Value::String(choice_id.to_owned()));
            }
            run.needs_attention = false;
            run.detail = None;
            runs::follow_port(&mut run, choice_id, Some(detail), self.now());
            runs::save(tx, &mut run, Some(id))?;
            Ok(ActionOutcome::WorkflowRunUpdated { run: Box::new(run) })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::env::ToolPaths;

    #[test]
    fn expire_bounded_workflows_skips_unbounded_and_archived_workflows() {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        {
            let conn = core.lock().unwrap();
            let manual_def: String = conn
                .query_row(
                    "SELECT definition_json FROM workflows WHERE id = '00000000-0000-7002-8000-000000000001'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            let escaped = manual_def.replace('\'', "''");
            conn.execute_batch(&format!(
                r#"
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 200)
                INSERT INTO workflows (id, revision, state, definition_json, created_at, updated_at)
                SELECT printf('00000000-0000-7002-9000-%012d', i), 1,
                       CASE WHEN i % 2 = 0 THEN 'archived' ELSE 'enabled' END,
                       CASE WHEN i % 2 = 0 THEN '{{"id":"archived-not-deserialized"}}'
                            ELSE json_set('{escaped}', '$.id', printf('00000000-0000-7002-9000-%012d', i)) END,
                       i, i
                FROM n;
                "#
            ))
            .unwrap();
        }

        // Archived workflows have invalid full-definition JSON so we prove
        // expire_bounded_workflows filters them out in SQL instead of calling store::all.
        let expired = core.expire_bounded_workflows().unwrap();
        assert_eq!(expired, 0);
    }
}
