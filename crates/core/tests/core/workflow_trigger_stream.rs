//! Event stream ownership and follow-up turns through the real runner.
use super::*;
use mergetray_core::readiness::RuleId;
use mergetray_core::sessions::{ExecutionPolicy, SessionProvider, SessionState};
use mergetray_core::workflows::WorkflowRunStatus;

fn event_workflow(
    h: &Harness,
    repo: RepositoryId,
    source: WorkflowTriggerSource,
    nodes: Vec<WorkflowNode>,
) -> WorkflowId {
    let workflow = h.create_workflow(Some(repo));
    let mut definition = connected(&workflow);
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.first_mut().unwrap().body = NodeBody::Trigger {
        source,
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

fn refresh(h: &Harness, pull: &mergetray_core::pulls::PullRequest) {
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
}

fn admit(h: &Harness, id: WorkflowId) {
    let _admitted = h
        .core
        .dispatch(
            Actor::Automation,
            Action::AdmitWorkflowRun { workflow_id: id },
        )
        .unwrap();
}

#[test]
fn merge_queue_rejection_between_refreshes_starts_one_workflow_in_the_pr_stream() {
    use mergetray_core::pulls::{PullRequestTimelineItem, TimelineKind};

    let h = harness();
    let fixture = h.register_clone("queue-rejection");
    let repo = fixture.repository;
    let stream = h.create("Queued PR", Some(repo), None);
    let pull = h.open_pr(stream, "Queued PR").unwrap();
    let id = event_workflow(&h, repo, WorkflowTriggerSource::MergeQueueRejected, vec![]);

    h.github
        .update_pull_request(pull.snapshot.number, |pr| pr.in_merge_queue = true);
    refresh(&h, &pull);
    for (removals, requeued, expected_runs) in [
        (&[("manual", "alice", "removed")][..], false, 0),
        (
            &[
                ("rejected", "github-merge-queue", "failed_checks"),
                ("manual-later", "alice", "removed"),
            ][..],
            false,
            1,
        ),
        (
            &[(
                "rejected-before-requeue",
                "github-merge-queue",
                "failed_checks",
            )][..],
            true,
            1,
        ),
    ] {
        h.github.update_pull_request(pull.snapshot.number, |pr| {
            pr.in_merge_queue = requeued;
            for &(event_id, actor, reason) in removals {
                pr.timeline.push(PullRequestTimelineItem {
                    kind: TimelineKind::RemovedFromMergeQueue,
                    id: Some(event_id.into()),
                    actor: Some(actor.into()),
                    actor_is_bot: actor == "github-merge-queue",
                    merge_queue_removal_reason: Some(reason.into()),
                    ..PullRequestTimelineItem::default()
                });
            }
        });
        refresh(&h, &pull);
        assert_eq!(h.core.run_workflows().admitted, expected_runs);
    }
    refresh(&h, &pull);
    assert_eq!(h.core.run_workflows().admitted, 0);
    let runs = h.core.workflow(id).unwrap().runs;
    assert_eq!(runs.len(), 2);
    for run in runs {
        assert_eq!(run.stream_id, Some(stream));
        assert_eq!(run.status, WorkflowRunStatus::Succeeded);
        assert_eq!(run.variables["merge_queue_reason"], "failed_checks");
    }
}

#[test]
fn merged_pr_workflow_marks_its_trigger_stream_done_without_an_agent() {
    let h = harness();
    let fixture = h.register_clone("merge-in-stream");
    let repo = fixture.repository;
    let stream = h.create("Merged", Some(repo), None);
    let pull = h.open_pr(stream, "Merged").unwrap();
    let workflow = h.create_workflow(Some(repo));
    let mut definition: WorkflowDefinition = serde_json::from_value(
        examples()
            .into_iter()
            .find(|example| example.definition["name"] == "Close merged streams")
            .unwrap()
            .definition,
    )
    .unwrap();
    definition.id = workflow.definition.id;
    definition.repository_ids = vec![repo];
    let id = definition.id;
    h.edit_current(definition);
    let _enabled = h
        .dispatch(Action::EnableWorkflow { workflow_id: id })
        .unwrap();
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.state = PullRequestState::Merged;
    });
    refresh(&h, &pull);
    let _pass = h.core.run_workflows();
    let run = h.core.workflow(id).unwrap().runs.remove(0);
    assert_eq!(run.stream_id, Some(stream));
    assert_eq!(run.status, WorkflowRunStatus::Succeeded);
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
    assert!(h.detail(stream).sessions.is_empty());
    assert_eq!(h.core.run_workflows().admitted, 0);
    assert!(
        h.log("advance_workflow_run")
            .iter()
            .all(|record| record.actor == ActorKind::Automation
                && record.status == ActionStatus::Succeeded)
    );
}

#[test]
fn pr_conditions_use_involvement_guards_deduplicate_and_revalidate() {
    let mut h = harness();
    let database = h.worktrees.path().join("workflow-condition.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("condition-stream");
    let repo = fixture.repository;
    let stream = h.create("Failing", Some(repo), None);
    let pull = h.open_pr(stream, "Failing").unwrap();
    let id = event_workflow(
        &h,
        repo,
        WorkflowTriggerSource::PrCondition {
            rule: RuleId::PrChecksFailing,
        },
        vec![task_node("task", "reply fixed".to_owned())],
    );
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.viewer_is_author = false;
    });
    refresh(&h, &pull);
    let _pass = h.core.run_workflows();
    assert!(h.core.workflow(id).unwrap().runs.is_empty());
    h.github
        .update_pull_request(pull.snapshot.number, |pr| pr.viewer_is_author = true);
    refresh(&h, &pull);
    admit(&h, id);
    admit(&h, id);
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 1);
    h.github
        .update_pull_request(pull.snapshot.number, |pr| pr.viewer_is_author = false);
    refresh(&h, &pull);
    let _pass = h.core.run_workflows();
    assert_eq!(
        h.core.workflow(id).unwrap().runs[0].status,
        WorkflowRunStatus::Skipped
    );
    assert!(h.detail(stream).sessions.is_empty());
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.viewer_is_author = true;
        pr.head_sha = "next-head".to_owned();
    });
    refresh(&h, &pull);
    wait_until("condition workflow finishes in its PR stream", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Succeeded
    });
    assert_eq!(h.core.workflow(id).unwrap().runs[0].stream_id, Some(stream));
    tasks::reopen(&mut h, &database);
    let _pass = h.core.run_workflows();
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 2);
    for state in [ChecksState::Passing, ChecksState::Failing] {
        h.github
            .update_pull_request(pull.snapshot.number, |pr| pr.checks.state = state);
        refresh(&h, &pull);
        let _pass = h.core.run_workflows();
    }
    wait_until("new failure rearms", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Succeeded
    });
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 3);
}

#[test]
fn workflow_tasks_continue_the_latest_session_for_each_provider() {
    for provider in [
        SessionProvider::Codex,
        SessionProvider::ClaudeCode,
        SessionProvider::Pi,
    ] {
        let h = harness();
        let fixture = h.register_clone("workflow-follow-up");
        let repo = fixture.repository;
        let stream = h.create("Conversation", Some(repo), None);
        let (older, _) = h.start_session(stream, "reply older").unwrap();
        let _idle = h.wait_for_state(older.id, SessionState::Idle);
        h.clock.advance_millis(1);
        let ActionOutcome::SessionStarted { session, .. } = h
            .dispatch(Action::StartSession {
                approval_level: None,
                provider,
                execution_policy: ExecutionPolicy::Ordinary,
                stream_id: stream,
                prompt: "reply original".to_owned(),
                spoken: false,
                files: vec![],
                model: None,
                effort: None,
            })
            .unwrap()
        else {
            panic!("session")
        };
        let original = h
            .wait_for_state(session.id, SessionState::Idle)
            .summary
            .session;
        let _ended = h
            .dispatch(Action::EndSession {
                session_id: session.id,
            })
            .unwrap();
        let workflow = h.create_workflow(Some(repo));
        let mut definition = connected(&workflow);
        definition.target = WorkflowTarget::Stream { stream_id: stream };
        definition.nodes[0].body = NodeBody::Trigger {
            source: WorkflowTriggerSource::Schedule {
                schedule: mergetray_core::workflows::Schedule::Interval { minutes: 5 },
                time_zone: "UTC".to_owned(),
            },
            bindings: vec![],
        };
        let mut node = task_node("task", "reply follow-up".to_owned());
        if let NodeBody::AgentTask {
            continue_session,
            provider: step_provider,
            model,
            effort,
            ..
        } = &mut node.body
        {
            *continue_session = Some(true);
            // A model belongs to the step's agent; other agents' sessions
            // continue on their own model.
            *step_provider = Some(SessionProvider::Codex);
            *model = Some("fake-fast".to_owned());
            *effort = Some("high".to_owned());
        }
        definition.nodes.push(node);
        definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
        let id = definition.id;
        h.edit_current(definition);
        let _enabled = h
            .dispatch(Action::EnableWorkflow { workflow_id: id })
            .unwrap();
        h.clock.advance_millis(5 * 60 * 1000);
        wait_until(&format!("follow-up finishes for {provider:?}"), || {
            let _pass = h.core.run_workflows();
            h.core
                .workflow(id)
                .unwrap()
                .runs
                .first()
                .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
        });
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(run.steps[1].session_id, Some(session.id));
        assert_ne!(run.steps[1].turn_id, original.current_turn_id);
        assert_eq!(h.detail(stream).sessions.len(), 2);
        assert_eq!(h.session(older.id).turns.len(), 1);
        assert_eq!(h.session(session.id).turns.len(), 2);
        let continued = h.session(session.id).summary.session;
        assert!(continued.ended_at.is_none());
        if provider == SessionProvider::Codex {
            assert_eq!(continued.model.as_deref(), Some("fake-fast"));
            assert_eq!(continued.reasoning_effort.as_deref(), Some("high"));
        } else {
            assert_eq!(continued.model, original.model);
            assert_eq!(continued.reasoning_effort, original.reasoning_effort);
        }
    }
}

#[test]
fn rejected_workflow_follow_ups_do_not_reach_their_successor() {
    for restricted in [false, true] {
        let h = harness();
        let fixture = h.register_clone("rejected-follow-up");
        let stream = h.create("Conversation", Some(fixture.repository), None);
        let policy = if restricted {
            ExecutionPolicy::Observation {
                tools: h.core.observation_tools().unwrap(),
            }
        } else {
            ExecutionPolicy::Ordinary
        };
        let ActionOutcome::SessionStarted { session, .. } = h
            .dispatch(Action::StartSession {
                approval_level: None,
                provider: SessionProvider::Codex,
                execution_policy: policy.clone(),
                stream_id: stream,
                prompt: "reply original".to_owned(),
                spoken: false,
                files: vec![],
                model: None,
                effort: None,
            })
            .unwrap()
        else {
            panic!("session")
        };
        let _idle = h.wait_for_state(session.id, SessionState::Idle);
        if restricted {
            std::fs::write(
                fake_state_dir("mergetray-fake-codex")
                    .join(format!("{}.catalog.json", session.provider_thread_id)),
                "[]",
            )
            .unwrap();
        }
        let mut node = task_node("task", "reject_turn".to_owned());
        if let NodeBody::AgentTask {
            continue_session,
            execution_policy,
            ..
        } = &mut node.body
        {
            *continue_session = Some(true);
            *execution_policy = policy;
        }
        let id = scheduled(&h, fixture.repository, vec![node]);
        let mut definition = h.core.workflow(id).unwrap().workflow.definition;
        definition.target = WorkflowTarget::Stream { stream_id: stream };
        if let NodeBody::End { resolve_stream, .. } = &mut definition.nodes[1].body {
            *resolve_stream = true;
        }
        h.edit_current(definition);
        h.clock.advance_millis(5 * 60 * 1000);
        let _pass = h.core.run_workflows();
        let run = h.core.workflow(id).unwrap().runs.remove(0);
        assert_eq!(run.status, WorkflowRunStatus::Failed, "{:?}", run.steps);
        assert_eq!(run.cursor, "task");
        assert_eq!(run.steps.len(), 2);
        assert!(run.steps[1].turn_id.is_none());
        let message = if restricted {
            "Observation access unavailable"
        } else {
            "model rejected"
        };
        assert!(run.detail.unwrap().contains(message));
        assert!(run.needs_attention);
        assert_eq!(h.session(session.id).turns.len(), 1);
        assert_eq!(h.detail(stream).summary.stream.attention, Attention::Active);
        assert!(h.log("set_attention").is_empty());
    }
}

#[test]
fn pr_condition_workflow_does_not_dispatch_admit_when_idle_and_still_rearms() {
    let h = harness();
    let fixture = h.register_clone("condition-quiet");
    let repo = fixture.repository;
    let stream = h.create("Checks", Some(repo), None);
    let pull = h.open_pr(stream, "Checks").unwrap();
    let id = event_workflow(
        &h,
        repo,
        WorkflowTriggerSource::PrCondition {
            rule: RuleId::PrChecksFailing,
        },
        vec![task_node("task", "reply fixed".to_owned())],
    );

    // Condition does not hold: repeated runner passes must not dispatch AdmitWorkflowRun.
    for _ in 0..3 {
        let pass = h.core.run_workflows();
        assert_eq!(pass.admitted, 0);
    }
    assert!(
        h.log("admit_workflow_run").is_empty(),
        "idle PrCondition workflow should not log admit_workflow_run actions"
    );

    // Condition holds: exactly one AdmitWorkflowRun is dispatched.
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Failing;
        pr.viewer_is_author = true;
    });
    refresh(&h, &pull);
    wait_until("first condition run finishes", || {
        let _pass = h.core.run_workflows();
        h.core
            .workflow(id)
            .unwrap()
            .runs
            .first()
            .is_some_and(|run| run.status == WorkflowRunStatus::Succeeded)
    });
    assert_eq!(h.core.workflow(id).unwrap().runs.len(), 1);
    let admits_after_first = h.log("admit_workflow_run").len();
    assert_eq!(admits_after_first, 1);

    // Already consumed occurrence: further passes must not dispatch AdmitWorkflowRun.
    for _ in 0..3 {
        let pass = h.core.run_workflows();
        assert_eq!(pass.admitted, 0);
    }
    assert_eq!(h.log("admit_workflow_run").len(), admits_after_first);

    // Condition clears: observer rearms without dispatching AdmitWorkflowRun.
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Passing;
    });
    refresh(&h, &pull);
    let pass = h.core.run_workflows();
    assert_eq!(pass.admitted, 0);
    assert_eq!(h.log("admit_workflow_run").len(), admits_after_first);

    // Condition holds again: rearms and admits a second run.
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        pr.checks.state = ChecksState::Failing;
    });
    refresh(&h, &pull);
    wait_until("rearmed condition run finishes", || {
        let _pass = h.core.run_workflows();
        h.core.workflow(id).unwrap().runs.len() == 2
            && h.core.workflow(id).unwrap().runs[0].status == WorkflowRunStatus::Succeeded
    });
    assert_eq!(h.log("admit_workflow_run").len(), 2);
}
