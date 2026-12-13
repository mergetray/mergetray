use super::*;
use mergetray_core::workflows::{
    BranchCondition, ConditionOperator, ReviewChoice, WorkflowFailurePolicy, WorkflowRun,
    WorkflowRunStatus as Status,
};

fn node(id: &str, body: NodeBody) -> WorkflowNode {
    WorkflowNode {
        id: id.to_owned(),
        label: id.to_owned(),
        max_iterations: None,
        shared: None,
        body,
    }
}

fn manual(
    h: &Harness,
    repo: RepositoryId,
    nodes: Vec<WorkflowNode>,
    edges: Vec<WorkflowEdge>,
) -> WorkflowId {
    let workflow = h.create_workflow(Some(repo));
    let mut definition = connected(&workflow);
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

fn run(h: &Harness, id: WorkflowId) -> WorkflowRun {
    let _queued = h
        .dispatch(Action::RunWorkflowNow {
            workflow_id: id,
            request_id: uuid::Uuid::now_v7().to_string(),
        })
        .unwrap();
    let _pass = h.core.run_workflows();
    h.core.workflow(id).unwrap().runs.remove(0)
}

#[test]
fn agent_loops_stop_at_the_step_limit_or_finish_early() {
    let h = harness();
    let fixture = h.register_clone("workflow-agent-loop");
    for repeat in [true, false] {
        let schema = serde_json::json!({"type":"object","properties":{"repeat":{"type":"boolean"}},"required":["repeat"],"additionalProperties":false});
        let script = serde_json::json!({"schema":schema,"output":serde_json::json!({"repeat":repeat}).to_string(),"status":"completed","commentary":false});
        let mut task = task_node("implement", format!("contract {script}"));
        task.max_iterations = Some(3);
        if let NodeBody::AgentTask {
            result_schema,
            outputs,
            ..
        } = &mut task.body
        {
            *result_schema = Some(schema.to_string());
            *outputs = vec!["repeat".to_owned()];
        }
        let id = manual(
            &h,
            fixture.repository,
            vec![
                task,
                node(
                    "branch",
                    NodeBody::Branch {
                        conditions: vec![BranchCondition {
                            id: "again".to_owned(),
                            label: "Again".to_owned(),
                            variable: "repeat".to_owned(),
                            operator: ConditionOperator::Equals,
                            value: "true".to_owned(),
                        }],
                    },
                ),
            ],
            vec![
                edge("trigger", "next", "implement"),
                edge("implement", "next", "branch"),
                edge("branch", "again", "implement"),
                edge("branch", "otherwise", "end"),
            ],
        );
        let _run = run(&h, id);
        wait_until("agent loop settles", || {
            let _pass = h.core.run_workflows();
            h.core.workflow(id).unwrap().runs[0].finished_at.is_some()
        });
        let finished = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(
            finished.status,
            if repeat {
                Status::Attention
            } else {
                Status::Succeeded
            }
        );
        assert_eq!(
            finished
                .steps
                .iter()
                .filter(|step| step.node_id == "implement")
                .count(),
            if repeat { 3 } else { 1 }
        );
        assert_eq!(finished.needs_attention, repeat);
        if repeat {
            assert!(finished.detail.unwrap().contains("iteration limit of 3"));
            assert!(
                h.detail(finished.stream_id.unwrap())
                    .summary
                    .status
                    .in_inbox
            );
        }
    }
}

#[test]
fn branches_use_the_first_matching_structured_codex_result_or_otherwise() {
    let h = harness();
    let fixture = h.register_clone("workflow-branch");
    for (value, condition_value, expected) in [
        ("healthy", "healthy", "first"),
        ("unknown", "healthy", "otherwise"),
        ("1", "1", "first"),
        ("true", "true", "first"),
    ] {
        for array in [false, true] {
            let output = if array {
                serde_json::json!([value])
            } else {
                serde_json::json!(value)
            };
            let property = if array {
                serde_json::json!({"type":"array","items":{"type":"string"}})
            } else {
                serde_json::json!({"type":"string"})
            };
            let schema = serde_json::json!({"type":"object","properties":{"state":property},"required":["state"],"additionalProperties":false});
            let script = serde_json::json!({"schema":schema,"output":serde_json::json!({"state":output}).to_string(),"status":"completed","commentary":false});
            let mut task = task_node("task", format!("contract {script}"));
            if let NodeBody::AgentTask {
                result_schema,
                outputs,
                ..
            } = &mut task.body
            {
                *result_schema = Some(schema.to_string());
                *outputs = vec!["state".to_owned()];
            }
            let conditions = ["first", "second"]
                .map(|id| BranchCondition {
                    id: id.to_owned(),
                    label: id.to_owned(),
                    variable: "state".to_owned(),
                    operator: if array {
                        ConditionOperator::Contains
                    } else {
                        ConditionOperator::Equals
                    },
                    value: condition_value.to_owned(),
                })
                .to_vec();
            let id = manual(
                &h,
                fixture.repository,
                vec![task, node("branch", NodeBody::Branch { conditions })],
                vec![
                    edge("trigger", "next", "task"),
                    edge("task", "next", "branch"),
                    edge("branch", "first", "end"),
                    edge("branch", "second", "end"),
                    edge("branch", "otherwise", "end"),
                ],
            );
            let _run = run(&h, id);
            wait_until("branch finishes", || {
                let _pass = h.core.run_workflows();
                h.core.workflow(id).unwrap().runs[0].status == Status::Succeeded
            });
            let run = h.core.workflow(id).unwrap().runs.remove(0);
            assert_eq!(run.variables["state"], output);
            assert!(
                run.steps[2].detail.as_ref().unwrap().contains(expected),
                "{:?}",
                run.steps[2]
            );
        }
    }
}

#[test]
fn duration_wait_survives_restart_and_the_catch_up_window_without_holding_a_slot() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-wait.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-wait");
    let id = manual(
        &h,
        fixture.repository,
        vec![node(
            "wait",
            NodeBody::Wait {
                until: WaitUntil::Duration { minutes: 13 * 60 },
            },
        )],
        vec![edge("trigger", "next", "wait"), edge("wait", "next", "end")],
    );
    let parked = run(&h, id);
    assert_eq!(parked.status, Status::Waiting);
    assert!(parked.finished_at.is_none());
    // Parked work consumes no execution slot, including after recovery.
    tasks::reopen(&mut h, &database);
    assert_eq!(h.core.workflow(id).unwrap().runs[0], parked);
    for _ in 1..h.core.settings().unwrap().automatic_step_limit {
        assert_eq!(run(&h, id).status, Status::Waiting);
    }
    let other = manual(
        &h,
        fixture.repository,
        vec![],
        vec![edge("trigger", "next", "end")],
    );
    assert_eq!(run(&h, other).status, Status::Succeeded);
    h.clock.advance_millis(13 * 60 * 60 * 1000 - 1);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs[0].status, Status::Waiting);
    h.clock.advance_millis(1);
    let _pass = h.core.run_workflows();
    let resumed = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(resumed.status, Status::Succeeded);
    assert_eq!(resumed.steps.len(), 3);
    assert!(
        resumed.steps[1]
            .detail
            .as_ref()
            .unwrap()
            .contains("duration")
    );
}

#[test]
fn human_review_choices_are_actions_and_dismissal_stops_without_an_answer() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-review.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-review");
    for dismiss in [false, true] {
        let id = manual(
            &h,
            fixture.repository,
            vec![node(
                "review",
                NodeBody::HumanReview {
                    question: "Continue deployment checks?".to_owned(),
                    choices: vec![ReviewChoice {
                        id: "continue".to_owned(),
                        label: "Continue".to_owned(),
                    }],
                    answer_variable: Some("answer".to_owned()),
                },
            )],
            vec![
                edge("trigger", "next", "review"),
                edge("review", "continue", "end"),
            ],
        );
        let parked = run(&h, id);
        assert_eq!(parked.status, Status::Review);
        tasks::reopen(&mut h, &database);
        let summary = h.detail(parked.stream_id.unwrap()).summary;
        assert!(summary.status.in_inbox);
        assert!(
            summary
                .readiness
                .next_action
                .contains("Continue deployment checks?")
        );
        let answer = Action::AnswerWorkflowReview {
            run_id: parked.id,
            step_index: 1,
            choice_id: "continue".to_owned(),
        };
        assert!(summary.readiness.buttons().iter().any(|cta| matches!(cta, mergetray_core::readiness::CallToAction::RunAction { action, .. } if **action == answer)));
        if dismiss {
            let _dismissed = h
                .dispatch(Action::ReviewWorkflowRun { run_id: parked.id })
                .unwrap();
        } else {
            let invalid = Action::AnswerWorkflowReview {
                run_id: parked.id,
                step_index: 1,
                choice_id: "missing".to_owned(),
            };
            assert!(h.dispatch(invalid).is_err());
            let _answered = h.dispatch(answer.clone()).unwrap();
            assert!(h.dispatch(answer.clone()).is_err());
        }
        let _pass = h.core.run_workflows();
        let finished = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(
            finished.status,
            if dismiss {
                Status::Cancelled
            } else {
                Status::Succeeded
            }
        );
        assert_eq!(
            finished
                .variables
                .get("answer")
                .and_then(serde_json::Value::as_str),
            if dismiss { None } else { Some("continue") }
        );
        assert!(!finished.needs_attention);
        assert!(
            !h.detail(parked.stream_id.unwrap())
                .summary
                .status
                .pending_actions
                .iter()
                .any(|pending| pending.rule == RuleId::WorkflowResult)
        );
        assert!(h.dispatch(answer).is_err());
        let log = h.log(if dismiss {
            "review_workflow_run"
        } else {
            "answer_workflow_review"
        });
        assert!(
            log.iter()
                .any(|entry| entry.status == ActionStatus::Succeeded)
        );
        if !dismiss {
            assert!(log.iter().any(|entry| entry.status == ActionStatus::Failed));
        }
    }
}

#[test]
fn a_loop_expires_from_first_admission_even_after_pause_edit_and_restart() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-deadline.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-deadline");
    let id = manual(
        &h,
        fixture.repository,
        vec![
            node(
                "wait",
                NodeBody::Wait {
                    until: WaitUntil::Duration { minutes: 1 },
                },
            ),
            node(
                "branch",
                NodeBody::Branch {
                    conditions: vec![BranchCondition {
                        id: "unused".to_owned(),
                        label: "Unused".to_owned(),
                        variable: "answer".to_owned(),
                        operator: ConditionOperator::IsSet,
                        value: String::new(),
                    }],
                },
            ),
            node(
                "review",
                NodeBody::HumanReview {
                    question: "Start?".to_owned(),
                    choices: vec![ReviewChoice {
                        id: "yes".to_owned(),
                        label: "Yes".to_owned(),
                    }],
                    answer_variable: Some("answer".to_owned()),
                },
            ),
        ],
        vec![
            edge("trigger", "next", "review"),
            edge("review", "yes", "wait"),
            edge("wait", "next", "branch"),
            edge("branch", "unused", "wait"),
            edge("branch", "otherwise", "end"),
        ],
    );
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.overall_duration_minutes = Some(3);
    definition.failure_policy = WorkflowFailurePolicy::RetryUntilDeadline;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    // Enabling is not admission and must not start the clock.
    h.clock.advance_millis(60 * 60 * 1000);
    let parked = run(&h, id);
    let _answer = h
        .dispatch(Action::AnswerWorkflowReview {
            run_id: parked.id,
            step_index: 1,
            choice_id: "yes".to_owned(),
        })
        .unwrap();
    let _pass = h.core.run_workflows();
    h.clock.advance_millis(60 * 1000);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs[0].steps.len(), 5);
    let _paused = h
        .dispatch(Action::PauseWorkflow { workflow_id: id })
        .unwrap();
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    definition.name = "Still bounded".to_owned();
    h.edit_current(definition);
    tasks::reopen(&mut h, &database);
    h.clock.advance_millis(2 * 60 * 1000);
    let _pass = h.core.run_workflows();
    let view = h.core.workflow(id).unwrap();
    assert_eq!(view.workflow.state, WorkflowState::Archived);
    assert!(
        view.workflow
            .state_reason
            .as_ref()
            .unwrap()
            .contains("incomplete")
    );
    assert_eq!(view.runs[0].status, Status::Interrupted);
    assert!(view.runs[0].detail.as_ref().unwrap().contains("overall"));
    assert!(view.runs[0].needs_attention);
    assert!(
        h.dispatch(Action::EnableWorkflow { workflow_id: id })
            .is_err()
    );
    assert_eq!(h.log("expire_workflow")[0].actor, ActorKind::Automation);
}

#[test]
fn webhook_wait_uses_deliveries_recorded_after_parking_even_across_restart() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-delivery-wait.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("workflow-delivery-wait");
    let trigger = h
        .create_trigger(triggers::grafana(), triggers::grafana_http())
        .unwrap();
    let source = h.first_source(trigger.id);
    let deliver = |h: &Harness, key: &str| {
        h.deliver(&source, std::collections::BTreeMap::from([("Authorization".to_owned(), format!("Bearer {}", triggers::SECRET))]), &format!(r#"{{"status":"firing","groupKey":"{key}","alerts":[{{"labels":{{"alertname":"Ready"}}}}]}}"#))
    };
    let _old = deliver(&h, "old");
    let id = manual(
        &h,
        fixture.repository,
        vec![node(
            "wait",
            NodeBody::Wait {
                until: WaitUntil::Webhook {
                    trigger_id: Some(trigger.id),
                },
            },
        )],
        vec![edge("trigger", "next", "wait"), edge("wait", "next", "end")],
    );
    assert_eq!(run(&h, id).status, Status::Waiting);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs[0].status, Status::Waiting);
    let _new = deliver(&h, "new");
    tasks::reopen(&mut h, &database);
    h.clock.advance_millis(13 * 60 * 60 * 1000);
    let _pass = h.core.run_workflows();
    let finished = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(finished.status, Status::Succeeded);
    assert!(
        finished.steps[1]
            .detail
            .as_ref()
            .unwrap()
            .contains("delivery")
    );
}

#[path = "workflow_review_feedback.rs"]
mod feedback;
