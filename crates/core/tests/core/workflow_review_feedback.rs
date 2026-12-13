use super::*;

#[test]
fn archiving_cancels_parked_runs_and_clears_review_questions() {
    let h = harness();
    let fixture = h.register_clone("archive-parked");
    for body in [
        NodeBody::Wait {
            until: WaitUntil::PrCondition {
                rule: RuleId::PrChecksFailing,
            },
        },
        NodeBody::HumanReview {
            question: "Continue?".to_owned(),
            choices: vec![ReviewChoice {
                id: "next".to_owned(),
                label: "Yes".to_owned(),
            }],
            answer_variable: None,
        },
    ] {
        let id = manual(
            &h,
            fixture.repository,
            vec![node("park", body)],
            vec![edge("trigger", "next", "park"), edge("park", "next", "end")],
        );
        let mut definition = h.core.workflow(id).unwrap().workflow.definition;
        definition.overall_duration_minutes = Some(30);
        h.edit_current(definition);
        let _enabled = h
            .dispatch(Action::EnableWorkflow { workflow_id: id })
            .unwrap();
        let parked = run(&h, id);
        let _archived = h
            .dispatch(Action::ArchiveWorkflow { workflow_id: id })
            .unwrap();
        h.clock.advance_millis(48 * 60 * 60 * 1000);
        let _pass = h.core.run_workflows();
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(run.status, Status::Cancelled);
        assert!(!run.needs_attention);
        assert!(run.detail.unwrap().contains("archived"));
        assert!(
            !h.detail(parked.stream_id.unwrap())
                .summary
                .status
                .pending_actions
                .iter()
                .any(|action| action.rule == RuleId::WorkflowResult)
        );
    }
}

#[test]
fn paused_waits_survive_restart_and_resume_without_stale_wait_text() {
    let mut h = harness();
    let database = h.worktrees.path().join("paused-wait.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("paused-wait");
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
            task_node("task", "hang".to_owned()),
        ],
        vec![
            edge("trigger", "next", "wait"),
            edge("wait", "next", "task"),
            edge("task", "next", "end"),
        ],
    );
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    let parked = run(&h, id);
    let _paused = h
        .dispatch(Action::PauseWorkflow { workflow_id: id })
        .unwrap();
    tasks::reopen(&mut h, &database);
    h.clock.advance_millis(2 * 60 * 1000);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs[0].status, Status::Waiting);
    assert!(h.detail(parked.stream_id.unwrap()).sessions.is_empty());
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    let _pass = h.core.run_workflows();
    let resumed = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(resumed.status, Status::Running);
    assert_eq!(resumed.detail, None);
    assert!(
        resumed.steps[1]
            .detail
            .as_ref()
            .unwrap()
            .contains("duration")
    );
    let _cancelled = h
        .dispatch(Action::CancelWorkflowRun { run_id: parked.id })
        .unwrap();
}
