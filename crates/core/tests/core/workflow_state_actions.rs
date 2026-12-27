//! State → Action rules on attached stream workflows, pure state-action
//! workflows (including shipped Teammate PR), and unified stream actions.
use super::*;
use mergetray_core::readiness::CallToAction;
use mergetray_core::workflows::attached::StreamRunChoice;
use mergetray_core::workflows::{
    RepositoryWorkflowKind, SharedNodeSettings, SharedUse, StateActionRule, StreamActionSource,
};

fn state_rule(
    id: &str,
    state: RuleId,
    automatic: bool,
    then_node: Option<&str>,
    label: &str,
    script: &str,
) -> StateActionRule {
    let mut node = task_node(id, script.to_owned());
    label.clone_into(&mut node.label);
    StateActionRule {
        id: id.to_owned(),
        state,
        automatic,
        then_node: then_node.map(str::to_owned),
        time_limit_minutes: None,
        node,
    }
}

fn open_pr_stream(
    h: &Harness,
    clone: &Path,
    repo: RepositoryId,
    branch: &str,
    configure: impl FnOnce(&mut PullRequestSnapshot),
) -> (StreamId, u32) {
    git(clone, &["checkout", "-b", branch]);
    git(clone, &["push", "-u", "origin", branch]);
    git(clone, &["checkout", "main"]);
    let number = h
        .github
        .add_pull_request(branch, "main", "PR stream", false);
    h.github.update_pull_request(number, configure);
    let stream = h.create("PR stream", Some(repo), None);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(number),
        })
        .unwrap();
    (stream, number)
}

#[test]
fn pure_state_action_workflow_validates_approves_and_attaches() {
    let h = harness();
    let fixture = h.register_clone("state-action-pure");
    let repo = fixture.repository;

    // Neither flow nor state actions fails validation.
    let mut empty = h.create_workflow(Some(repo)).definition;
    empty.name = "Empty".to_owned();
    empty.target = WorkflowTarget::TriggerStream;
    empty.nodes.clear();
    empty.edges.clear();
    empty.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: Vec::new(),
    });
    h.edit_current(empty.clone());
    assert!(!h.core.validate_workflow(&empty).unwrap().is_empty());

    // Pure state-action workflow (no flow canvas) validates, approves, and attaches.
    let mut reactive = empty;
    reactive.name = "Reactive review".to_owned();
    reactive.attached.as_mut().unwrap().state_actions = vec![state_rule(
        "review-pr",
        RuleId::PrReviewRequestedFromYou,
        false,
        None,
        "Review PR",
        "reply reviewed",
    )];
    h.edit_current(reactive.clone());
    assert!(
        h.core.validate_workflow(&reactive).unwrap().is_empty(),
        "problems: {:?}",
        h.core.validate_workflow(&reactive).unwrap()
    );
    approve(&h, reactive.id);

    let (stream, _) = open_pr_stream(&h, &fixture.clone, repo, "feat-pure", |pr| {
        pr.viewer_is_author = false;
        pr.review_requested_from_viewer = true;
    });
    attach(&h, stream, reactive.id).unwrap();
    let detail = h.detail(stream);
    let run = detail.attached_workflow.run.expect("run attached");
    assert_eq!(run.workflow_id, reactive.id);
    assert_eq!(run.cursor, None);
    assert!(
        detail.attached_workflow.actions.iter().any(|action| {
            action.label == "Review PR"
                && matches!(
                    &action.source,
                    StreamActionSource::StateAction { rule_id, state, .. }
                        if rule_id == "review-pr" && *state == RuleId::PrReviewRequestedFromYou
                )
        }),
        "expected Review PR action, got {:?}",
        detail.attached_workflow.actions
    );
}

#[test]
fn state_action_shared_node_links_and_updates() {
    let h = harness();
    let fixture = h.register_clone("state-action-shared");
    let repo = fixture.repository;
    let shared_id = match h
        .dispatch(Action::SaveSharedNode {
            node_id: None,
            expected_revision: None,
            settings: SharedNodeSettings {
                name: "Shared conflict fixer".to_owned(),
                purpose: Some(mergetray_core::prompts::AgentTaskKind::ResolveMergeConflicts),
                provider: None,
                model: None,
                effort: None,
                approval_level: None,
                instructions: "reply initial shared prompt".to_owned(),
                prompt: None,
                task_definition_id: None,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                result_schema: None,
                outputs: Vec::new(),
            },
        })
        .unwrap()
    {
        ActionOutcome::SharedNodeSaved { node, .. } => node.id,
        other => panic!("unexpected outcome {other:?}"),
    };

    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Shared state action".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    let mut rule = state_rule(
        "conflicts",
        RuleId::PrConflicts,
        false,
        None,
        "Shared conflict fixer",
        "reply initial shared prompt",
    );
    rule.node.shared = Some(SharedUse {
        node_id: shared_id,
        revision: 1,
        overrides: Vec::new(),
    });
    if let NodeBody::AgentTask { purpose, .. } = &mut rule.node.body {
        *purpose = Some(mergetray_core::prompts::AgentTaskKind::ResolveMergeConflicts);
    }
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![rule],
    });
    let expected_revision = h.core.workflow(definition.id).unwrap().workflow.revision;
    let _saved = h
        .dispatch(Action::EditWorkflow {
            expected_revision,
            definition: definition.clone(),
        })
        .unwrap();

    // Updating the shared node propagates to the workflow's state action.
    let _updated = h
        .dispatch(Action::SaveSharedNode {
            node_id: Some(shared_id),
            expected_revision: Some(1),
            settings: SharedNodeSettings {
                name: "Updated conflict fixer".to_owned(),
                purpose: Some(mergetray_core::prompts::AgentTaskKind::ResolveMergeConflicts),
                provider: None,
                model: None,
                effort: None,
                approval_level: None,
                instructions: "reply updated shared prompt".to_owned(),
                prompt: None,
                task_definition_id: None,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                result_schema: None,
                outputs: Vec::new(),
            },
        })
        .unwrap();

    let reloaded = h.core.workflow(definition.id).unwrap().workflow.definition;
    let saved_rule = &reloaded.attached.unwrap().state_actions[0];
    assert_eq!(saved_rule.node.label, "Updated conflict fixer");
    match &saved_rule.node.body {
        NodeBody::AgentTask { instructions, .. } => {
            assert_eq!(instructions, "reply updated shared prompt");
        }
        other => panic!("expected agent task, got {other:?}"),
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies multiple choices per state and handoff into the flow canvas"
)]
fn manual_state_actions_offer_multiple_choices_and_handoff_to_flow_step() {
    let h = harness();
    let fixture = h.register_clone("state-action-manual");
    let repo = fixture.repository;
    let (steps, edges) = (
        vec![
            planning(),
            agent("build", "reply built", Stage::Build, true, false),
            placed(
                plain(
                    "respond",
                    NodeBody::YourTurn {
                        task: PersonTask::RespondToPullRequest,
                    },
                ),
                Stage::PullRequest,
                true,
                false,
            ),
            agent(
                "after-fix",
                "reply reviewed fix",
                Stage::PullRequest,
                false,
                true,
            ),
            done(),
        ],
        vec![
            edge("planning", "build", "build"),
            edge("build", "next", "respond"),
            edge("respond", "merged", "end"),
            edge("after-fix", "next", "respond"),
        ],
    );
    let mut definition = draft(&h, repo, (steps, edges));
    definition.name = "PR choices".to_owned();
    definition.attached.as_mut().unwrap().state_actions = vec![
        state_rule(
            "rebase",
            RuleId::PrConflicts,
            false,
            None,
            "Rebase on base",
            "reply rebased",
        ),
        state_rule(
            "merge-base",
            RuleId::PrConflicts,
            false,
            None,
            "Merge base branch",
            "reply merged base",
        ),
        state_rule(
            "fix-checks",
            RuleId::PrChecksFailing,
            false,
            Some("after-fix"),
            "Fix failing checks",
            "reply fixed checks",
        ),
    ];
    h.edit_current(definition.clone());
    assert!(
        h.core.validate_workflow(&definition).unwrap().is_empty(),
        "problems: {:?}",
        h.core.validate_workflow(&definition).unwrap()
    );
    approve(&h, definition.id);

    let (stream, _) = open_pr_stream(&h, &fixture.clone, repo, "feat-choices", |pr| {
        pr.mergeable = Mergeability::Conflicting;
        pr.checks = ChecksSummary {
            state: ChecksState::Failing,
            passed: 0,
            failed: 1,
            pending: 0,
            failing: vec!["ci".to_owned()],
            runs: Vec::new(),
        };
    });
    attach(&h, stream, definition.id).unwrap();

    let detail = h.detail(stream);
    let labels: Vec<&str> = detail
        .attached_workflow
        .actions
        .iter()
        .map(|a| a.label.as_str())
        .collect();
    assert_eq!(
        labels,
        vec!["Rebase on base", "Merge base branch", "Fix failing checks"],
        "state actions should appear in workflow order with multiple choices per state"
    );

    // Click "Fix failing checks" and verify it runs then enters `after-fix`.
    let fix_action = detail
        .attached_workflow
        .actions
        .iter()
        .find(|a| a.label == "Fix failing checks")
        .unwrap();
    let CallToAction::RunAction { action, .. } = &fix_action.action else {
        panic!("expected RunAction");
    };
    let _started = h.dispatch((**action).clone()).unwrap();

    for _ in 0..50 {
        let _pass = h.core.run_workflows();
        let run = h.detail(stream).attached_workflow.run.unwrap();
        if run
            .steps
            .iter()
            .any(|s| s.node_id == "fix-checks" && s.status == Step::Succeeded)
            && run
                .steps
                .iter()
                .any(|s| s.node_id == "after-fix" && s.status == Step::Succeeded)
            && run.cursor.as_deref() == Some("respond")
            && run.state() == State::NeedsYou
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert!(
        run.steps
            .iter()
            .any(|s| s.node_id == "fix-checks" && s.status == Step::Succeeded)
            && run
                .steps
                .iter()
                .any(|s| s.node_id == "after-fix" && s.status == Step::Succeeded)
            && run.cursor.as_deref() == Some("respond")
            && run.state() == State::NeedsYou,
        "unexpected run state: {run:#?}\nhealth: {:?}",
        h.core.list_workflows()
    );
}

#[test]
fn automatic_state_actions_run_first_matching_in_order_once_per_occurrence() {
    let h = harness();
    let fixture = h.register_clone("state-action-auto");
    let repo = fixture.repository;
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Auto PR".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![
            state_rule(
                "auto-conflicts",
                RuleId::PrConflicts,
                true,
                None,
                "Auto resolve conflicts",
                "reply resolved conflicts",
            ),
            state_rule(
                "auto-checks",
                RuleId::PrChecksFailing,
                true,
                None,
                "Auto fix checks",
                "reply fixed checks",
            ),
        ],
    });
    h.edit_current(definition.clone());
    approve(&h, definition.id);

    let (stream, number) = open_pr_stream(&h, &fixture.clone, repo, "feat-auto", |pr| {
        pr.mergeable = Mergeability::Conflicting;
        pr.checks = ChecksSummary {
            state: ChecksState::Failing,
            passed: 0,
            failed: 1,
            pending: 0,
            failing: vec!["ci".to_owned()],
            runs: Vec::new(),
        };
    });
    attach(&h, stream, definition.id).unwrap();

    // First matching automatic rule (conflicts) runs first, then checks runs next,
    // and neither repeats for the same unchanged PR occurrence.
    wait_until("both automatic rules run once in list order", || {
        let _pass = h.core.run_workflows();
        let run = h.detail(stream).attached_workflow.run.unwrap();
        run.steps.len() >= 2 && run.state() == State::NeedsYou
    });
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let ids: Vec<&str> = run.steps.iter().map(|s| s.node_id.as_str()).collect();
    assert_eq!(ids, vec!["auto-conflicts", "auto-checks"]);

    // Additional passes must not re-run either rule while the occurrence is unchanged.
    let _pass = h.core.run_workflows();
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(run.steps.len(), 2);

    // Clearing conflicts then re-introducing them rearms `auto-conflicts`.
    let pull_id = h.detail(stream).pull_request.unwrap().id;
    h.github.update_pull_request(number, |pr| {
        pr.mergeable = Mergeability::Mergeable;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_id,
        })
        .unwrap();
    let _pass = h.core.run_workflows();

    h.github.update_pull_request(number, |pr| {
        pr.mergeable = Mergeability::Conflicting;
        pr.head_sha = "head-2".to_owned();
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_id,
        })
        .unwrap();

    for _ in 0..50 {
        let _pass = h.core.run_workflows();
        let run = h.detail(stream).attached_workflow.run.unwrap();
        if run
            .steps
            .iter()
            .filter(|s| s.node_id == "auto-conflicts" && s.status == Step::Succeeded)
            .count()
            == 2
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let run = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(
        run.steps
            .iter()
            .filter(|s| s.node_id == "auto-conflicts" && s.status == Step::Succeeded)
            .count(),
        2,
        "unexpected run state: {run:#?}\npr: {:?}",
        h.detail(stream).pull_request
    );
}

#[test]
fn automatic_agent_review_waits_for_its_turn_while_the_offer_stays() {
    let h = harness();
    let fixture = h.register_clone("state-action-auto-review");
    let repo = fixture.repository;
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Auto agent review".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "auto-review",
            RuleId::PrAgentReviewNeeded,
            true,
            None,
            "Agent review",
            "reply reviewed",
        )],
    });
    h.edit_current(definition.clone());
    approve(&h, definition.id);

    // A draft with checks still running: the review is offered, but nothing
    // starts on its own.
    let (stream, number) = open_pr_stream(&h, &fixture.clone, repo, "feat-auto-review", |pr| {
        pr.is_draft = true;
        pr.checks = ChecksSummary {
            state: ChecksState::Pending,
            passed: 0,
            failed: 0,
            pending: 1,
            failing: Vec::new(),
            runs: Vec::new(),
        };
    });
    attach(&h, stream, definition.id).unwrap();
    for _ in 0..3 {
        let _pass = h.core.run_workflows();
    }
    let is_review = |action: &mergetray_core::workflows::StreamWorkflowAction| {
        matches!(
            &action.source,
            StreamActionSource::StateAction { rule_id, .. } if rule_id == "auto-review"
        )
    };
    let detail = h.detail(stream);
    let run = detail.attached_workflow.run.expect("run attached");
    assert!(run.steps.is_empty(), "started early: {run:#?}");
    let offered = detail
        .attached_workflow
        .actions
        .iter()
        .find(|a| is_review(a));
    assert!(
        offered.is_some_and(|action| !action.primary),
        "expected Agent review offered beside the lead, got {:?}",
        detail.attached_workflow.actions
    );

    // Ready for review with checks passing, the review is the next step, so
    // the automatic rule starts it.
    let pull_id = detail.pull_request.unwrap().id;
    let refresh = || {
        let _refreshed = h
            .dispatch(Action::RefreshPullRequest {
                pull_request_id: pull_id,
            })
            .unwrap();
    };
    h.github.update_pull_request(number, |pr| {
        pr.is_draft = false;
        pr.checks = ChecksSummary {
            state: ChecksState::Passing,
            passed: 1,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
    });
    refresh();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrAgentReviewNeeded
    );
    wait_until("the automatic review runs", || {
        let _pass = h.core.run_workflows();
        let run = h.detail(stream).attached_workflow.run.unwrap();
        !run.steps.is_empty() && run.state() == State::NeedsYou
    });
    let run = h.detail(stream).attached_workflow.run.unwrap();
    let ids: Vec<&str> = run.steps.iter().map(|s| s.node_id.as_str()).collect();
    assert_eq!(ids, vec!["auto-review"]);

    // In the merge queue there's nothing to offer, and nothing runs again.
    h.github
        .update_pull_request(number, |pr| pr.in_merge_queue = true);
    refresh();
    let _pass = h.core.run_workflows();
    let detail = h.detail(stream);
    assert_eq!(detail.attached_workflow.run.unwrap().steps.len(), 1);
    assert!(
        !detail.attached_workflow.actions.iter().any(is_review),
        "expected no Agent review in the merge queue, got {:?}",
        detail.attached_workflow.actions
    );
}

/// An approved workflow whose only rule starts Agent review automatically.
fn automatic_agent_review(h: &Harness, repo: RepositoryId) -> WorkflowId {
    let mut definition = h.create_workflow(Some(repo)).definition;
    "Auto agent review".clone_into(&mut definition.name);
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "auto-review",
            RuleId::PrAgentReviewNeeded,
            true,
            None,
            "Agent review",
            "reply reviewed",
        )],
    });
    let id = definition.id;
    h.edit_current(definition);
    approve(h, id);
    id
}

/// GitHub reports `head` with `checks`, and the pull request is refreshed.
fn report_checks(h: &Harness, stream: StreamId, head: &str, checks: &ChecksSummary) {
    let pull = h.detail(stream).pull_request.unwrap();
    h.github.update_pull_request(pull.snapshot.number, |pr| {
        head.clone_into(&mut pr.head_sha);
        pr.checks = checks.clone();
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
}

/// Changes `file` and pushes it with Update PR. Returns the pushed head.
fn update_with(h: &Harness, stream: StreamId, worktree: &Path, file: &str) -> String {
    std::fs::write(worktree.join(file), "fixed\n").unwrap();
    let _updated = h
        .dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: format!("Fix {file}"),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap();
    git_output(worktree, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// After a push GitHub shows the new head a little before its checks are
/// queued. The first review still waits for them: it isn't asked for, and an
/// automatic one doesn't start, until checks show up or plainly won't.
#[test]
fn the_first_agent_review_waits_for_checks_to_start_after_a_push() {
    use mergetray_core::pulls::CheckRun;
    use mergetray_core::readiness::ReadinessCategory;
    let h = harness();
    let fixture = h.register_clone("state-action-push-checks");
    let repo = fixture.repository;
    let workflow = automatic_agent_review(&h, repo);
    let no_checks = ChecksSummary {
        state: ChecksState::None,
        passed: 0,
        failed: 0,
        pending: 0,
        failing: Vec::new(),
        runs: Vec::new(),
    };
    let running = ChecksSummary {
        state: ChecksState::Pending,
        pending: 1,
        runs: vec![CheckRun {
            name: "test".to_owned(),
            state: ChecksState::Pending,
            url: None,
        }],
        ..no_checks.clone()
    };
    let report = |stream, head: &str, checks| report_checks(&h, stream, head, checks);
    let update = |stream, worktree: &Path, file| update_with(&h, stream, worktree, file);
    let shown = |stream: StreamId| {
        let readiness = h.detail(stream).summary.readiness;
        (readiness.rule, readiness.category, readiness.next_action)
    };
    let waiting = |number: u32| {
        (
            RuleId::PrChecksPending,
            ReadinessCategory::Waiting,
            format!("Waiting for checks to start on #{number}"),
        )
    };

    // Checks are running on the head before the push, so nothing starts.
    let stream = h.create("Checks after push", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    let number = h
        .open_pr(stream, "Checks after push")
        .unwrap()
        .snapshot
        .number;
    let before = git_output(&worktree, &["rev-parse", "HEAD"]);
    report(stream, before.trim(), &running);
    attach(&h, stream, workflow).unwrap();
    let steps = || {
        let _pass = h.core.run_workflows();
        h.detail(stream).attached_workflow.run.unwrap().steps.len()
    };
    assert_eq!(steps(), 0);

    // GitHub has the push but no checks for it yet: still waiting on checks.
    let first = update(stream, &worktree, "a.txt");
    report(stream, &first, &no_checks);
    assert_eq!(shown(stream), waiting(number));
    for _ in 0..3 {
        assert_eq!(steps(), 0, "the review started before checks");
    }
    // Then they're queued.
    report(stream, &first, &running);
    assert_eq!(shown(stream).0, RuleId::PrChecksPending);
    assert_eq!(steps(), 0);

    // Checks that never show up stop holding the review.
    let second = update(stream, &worktree, "b.txt");
    report(stream, &second, &no_checks);
    assert_eq!(shown(stream), waiting(number));
    assert_eq!(steps(), 0);
    h.clock.advance_millis(3 * 60_000);
    assert_eq!(shown(stream).0, RuleId::PrAgentReviewNeeded);
    wait_until("the automatic review runs", || steps() > 0);

    // A pull request that never had checks asks for the review right away.
    let plain = h.create("No checks", Some(repo), None);
    let plain_worktree = PathBuf::from(h.environment(plain).path);
    let _pull = h.open_pr(plain, "No checks").unwrap();
    let before = git_output(&plain_worktree, &["rev-parse", "HEAD"]);
    report(plain, before.trim(), &no_checks);
    let pushed = update(plain, &plain_worktree, "a.txt");
    report(plain, &pushed, &no_checks);
    assert_eq!(shown(plain).0, RuleId::PrAgentReviewNeeded);
}

#[test]
fn an_issue_never_starts_an_automatic_state_action() {
    use mergetray_core::domain::StreamKind;
    let h = harness();
    let fixture = h.register_clone("state-action-issue");
    let repo = fixture.repository;
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Auto local review".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "auto-local-review",
            RuleId::LocalReviewAvailable,
            true,
            None,
            "Local review",
            "reply reviewed",
        )],
    });
    h.edit_current(definition.clone());
    approve(&h, definition.id);

    let steps_as = |kind: StreamKind| {
        let stream = h.create("Importer", Some(repo), None);
        let (environment, _) = h.ensure(stream).unwrap();
        attach(&h, stream, definition.id).unwrap();
        let _set = h
            .dispatch(Action::SetStreamKind {
                stream_id: stream,
                kind,
            })
            .unwrap();
        // An agent planning an Issue can still leave a commit behind.
        let _tip = commit(Path::new(&environment.path), "notes");
        assert_eq!(
            h.detail(stream).summary.readiness.rule,
            RuleId::LocalReviewAvailable
        );
        for _ in 0..3 {
            let _pass = h.core.run_workflows();
        }
        h.detail(stream).attached_workflow.run.unwrap().steps.len()
    };
    assert_eq!(steps_as(StreamKind::Delivery), 1);
    assert_eq!(steps_as(StreamKind::Issue), 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies migration cleanup, shipped Teammate PR auto-attach, and dual repo defaults"
)]
fn teammate_pr_workflow_shipped_auto_attached_and_repo_default_configurable() {
    let h = harness();
    let fixture = h.register_clone("state-action-teammate");
    let repo = fixture.repository;

    // Legacy one-step workflows are gone; Teammate PR workflow is shipped and default for review.
    let routines_and_other = h.core.list_workflows().unwrap();
    assert!(
        routines_and_other.iter().all(|view| {
            !view.workflow.definition.nodes.iter().any(|n| {
                matches!(
                    n.body,
                    NodeBody::Trigger {
                        source: WorkflowTriggerSource::PersonStarted { .. }
                            | WorkflowTriggerSource::PrCondition { .. },
                        ..
                    }
                )
            })
        }),
        "expected no legacy person_started or pr_condition workflows"
    );

    let attached_list = h.core.attached_workflows().unwrap();
    let teammate_default = attached_list
        .iter()
        .find(|w| w.review_default_for.contains(&repo))
        .expect("shipped Teammate PR workflow is default for repo");
    assert_eq!(teammate_default.definition.name, "Teammate PR");
    assert!(teammate_default.shipped);

    // Discovering a teammate PR via sync attaches the repository's Teammate PR default.
    let number = h
        .github
        .add_pull_request("teammate-branch", "main", "Teammate change", false);
    h.github.update_pull_request(number, |pr| {
        pr.viewer_is_author = false;
        pr.author = Some("alice".to_owned());
        pr.review_requested_from_viewer = true;
    });
    let _report = h.core.sync_pull_requests();

    let streams = h.core.list_streams().unwrap();
    let stream_id = streams
        .iter()
        .find(|s| s.stream.origin == StreamOrigin::PullRequestSync)
        .expect("teammate PR stream created")
        .stream
        .id;
    let detail = h.detail(stream_id);
    let run = detail
        .attached_workflow
        .run
        .expect("Teammate PR workflow attached");
    assert_eq!(run.workflow_id, teammate_default.definition.id);
    assert!(
        detail
            .attached_workflow
            .actions
            .iter()
            .any(|a| a.label == "Review PR"),
        "expected Review PR in unified actions, got {:?}",
        detail.attached_workflow.actions
    );

    // Setting a custom teammate PR default doesn't overwrite the own-streams default.
    let mut custom = h.create_workflow(Some(repo)).definition;
    custom.name = "Custom review".to_owned();
    custom.target = WorkflowTarget::TriggerStream;
    custom.nodes.clear();
    custom.edges.clear();
    custom.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "custom-review",
            RuleId::PrReviewRequestedFromYou,
            false,
            None,
            "Deep review",
            "reply deep review",
        )],
    });
    h.edit_current(custom.clone());
    approve(&h, custom.id);

    let own_default_before = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|w| w.default_for.contains(&repo))
        .unwrap()
        .definition
        .id;

    let _set = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: repo,
            workflow_id: custom.id,
            kind: RepositoryWorkflowKind::TeammatePullRequests,
        })
        .unwrap();

    let after = h.core.attached_workflows().unwrap();
    assert_eq!(
        after
            .iter()
            .find(|w| w.default_for.contains(&repo))
            .unwrap()
            .definition
            .id,
        own_default_before
    );
    assert_eq!(
        after
            .iter()
            .find(|w| w.review_default_for.contains(&repo))
            .unwrap()
            .definition
            .id,
        custom.id
    );
}

#[test]
fn inline_rule_actions_suppressed_while_step_is_running() {
    let h = harness();
    let fixture = h.register_clone("state-action-busy-inline");
    let repo = fixture.repository;

    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Busy review".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "review-pr",
            RuleId::PrReviewRequestedFromYou,
            false,
            None,
            "Review PR",
            "hang",
        )],
    });
    h.edit_current(definition.clone());
    approve(&h, definition.id);

    let (stream, _) = open_pr_stream(&h, &fixture.clone, repo, "feat-busy-inline", |pr| {
        pr.viewer_is_author = false;
        pr.review_requested_from_viewer = true;
    });
    attach(&h, stream, definition.id).unwrap();

    let before = h.detail(stream);
    assert!(
        !before.review_actions.is_empty(),
        "expected inline review action while idle"
    );

    // Start the state action so the run enters Ready/Running.
    let run = before.attached_workflow.run.expect("run attached");
    let _started = h
        .dispatch(Action::ContinueStreamRun {
            run_id: run.id,
            visit: run.visit,
            choice: StreamRunChoice::StartStateAction {
                rule_id: "review-pr".to_owned(),
                agent: None,
                comment_ids: None,
            },
        })
        .unwrap();

    // While Ready (and Running), inline rule actions must be suppressed.
    let while_ready = h.detail(stream);
    assert!(
        while_ready.review_actions.is_empty(),
        "expected inline review actions suppressed while Ready, got {:?}",
        while_ready.review_actions
    );
}

#[test]
fn state_action_validation_rejects_continue_session_mismatched_id_and_blank_label() {
    let h = harness();
    let fixture = h.register_clone("state-action-validate");
    let repo = fixture.repository;

    let mut base = h.create_workflow(Some(repo)).definition;
    base.name = "Validation checks".to_owned();
    base.target = WorkflowTarget::TriggerStream;
    base.nodes.clear();
    base.edges.clear();
    base.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![state_rule(
            "rule-1",
            RuleId::PrConflicts,
            false,
            None,
            "Resolve conflicts",
            "reply ok",
        )],
    });
    assert!(h.core.validate_workflow(&base).unwrap().is_empty());

    // 1. continue_session = true is rejected.
    let mut with_continue = base.clone();
    if let NodeBody::AgentTask {
        continue_session, ..
    } = &mut with_continue.attached.as_mut().unwrap().state_actions[0]
        .node
        .body
    {
        *continue_session = Some(true);
    }
    let problems = h.core.validate_workflow(&with_continue).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.node_id.as_deref() == Some("rule-1")),
        "expected continue_session problem on rule-1, got {problems:?}"
    );

    // 2. rule.node.id != rule.id is rejected.
    let mut with_mismatched_id = base.clone();
    with_mismatched_id.attached.as_mut().unwrap().state_actions[0]
        .node
        .id = "different-id".to_owned();
    let problems = h.core.validate_workflow(&with_mismatched_id).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.node_id.as_deref() == Some("rule-1")),
        "expected mismatched node id problem on rule-1, got {problems:?}"
    );

    // 3. blank rule.node.label is rejected.
    let mut with_blank_label = base;
    with_blank_label.attached.as_mut().unwrap().state_actions[0]
        .node
        .label = "   ".to_owned();
    let problems = h.core.validate_workflow(&with_blank_label).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.node_id.as_deref() == Some("rule-1")),
        "expected blank label problem on rule-1, got {problems:?}"
    );
}

#[test]
fn link_pull_request_switches_fresh_stream_to_teammate_pr_workflow() {
    let h = harness();
    let fixture = h.register_clone("state-action-link-teammate");
    let repo = fixture.repository;

    let number = h
        .github
        .add_pull_request("teammate-link-branch", "main", "Teammate PR", false);
    h.github.update_pull_request(number, |pr| {
        pr.viewer_is_author = false;
        pr.author = Some("alice".to_owned());
        pr.review_requested_from_viewer = true;
    });
    let _report = h.core.sync_pull_requests();

    // Create a fresh stream (defaults to Manual in Planning) and link the already-tracked teammate PR to it.
    let target_stream = h.create("Fresh stream", Some(repo), None);
    let before = h.detail(target_stream).attached_workflow.run.unwrap();
    assert_eq!(
        before.workflow_id.to_string(),
        "00000000-0000-7002-8000-000000000001"
    );

    let _linked = h
        .dispatch(Action::LinkPullRequest {
            stream_id: target_stream,
            number,
        })
        .unwrap();

    let after = h.detail(target_stream).attached_workflow.run.unwrap();
    assert_eq!(
        after.workflow_id.to_string(),
        "00000000-0000-7002-8000-000000000003"
    );
    assert_eq!(after.cursor, None);
}

#[test]
fn respond_to_pull_request_rejects_removed_address_port() {
    let h = harness();
    let fixture = h.register_clone("no-address-port");
    let repo = fixture.repository;
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, true),
        placed(
            plain(
                "respond",
                NodeBody::YourTurn {
                    task: PersonTask::RespondToPullRequest,
                },
            ),
            Stage::PullRequest,
            true,
            false,
        ),
        agent("address", "reply fixed", Stage::PullRequest, false, false),
        done(),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "respond"),
        edge("respond", "address", "address"),
        edge("respond", "merged", "end"),
        edge("address", "next", "respond"),
    ];
    let definition = draft(&h, repo, (steps, edges));
    let problems = h.core.validate_workflow(&definition).unwrap();
    assert!(
        problems
            .iter()
            .any(|p| p.node_id.as_deref() == Some("respond") && p.message.contains("address")),
        "expected invalid address port problem on respond, got {problems:?}"
    );
}

#[test]
fn branch_update_state_actions_are_never_marked_primary() {
    let h = harness();
    let fixture = h.register_clone("branch-update-not-primary");
    let repo = fixture.repository;

    // Open an approved, passing PR on the shipped Semi-automatic workflow.
    let (stream, number) = open_pr_stream(&h, &fixture.clone, repo, "feat-clean-pr", |pr| {
        pr.viewer_is_author = true;
        pr.review_decision = Some(ReviewDecision::Approved);
        pr.mergeable = Mergeability::Mergeable;
        pr.checks = ChecksSummary {
            state: ChecksState::Passing,
            passed: 1,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: Vec::new(),
        };
    });
    let semi_id = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|w| w.definition.name == "Semi-automatic")
        .expect("shipped Semi-automatic workflow")
        .definition
        .id;
    attach(&h, stream, semi_id).unwrap();

    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::PrMergeBlocked);
    assert!(
        !detail
            .attached_workflow
            .actions
            .iter()
            .any(|a| a.label == "Address with an agent"),
        "shipped Semi-automatic should not offer Address with an agent"
    );
    let branch_actions: Vec<_> = detail
        .attached_workflow
        .actions
        .iter()
        .filter(|a| {
            matches!(
                a.source,
                StreamActionSource::StateAction {
                    state: RuleId::PrBranchUpdateAvailable,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(branch_actions.len(), 2);
    assert!(
        detail.attached_workflow.actions.iter().all(|a| !a.primary),
        "ambient branch-update actions must not be marked primary: {:?}",
        detail.attached_workflow.actions
    );

    // When checks fail, Fix failing checks becomes primary while branch-update actions stay secondary.
    let pull_id = detail.pull_request.unwrap().id;
    h.github.update_pull_request(number, |pr| {
        pr.checks = ChecksSummary {
            state: ChecksState::Failing,
            passed: 0,
            failed: 1,
            pending: 0,
            failing: vec!["ci".to_owned()],
            runs: Vec::new(),
        };
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull_id,
        })
        .unwrap();

    let failing = h.detail(stream);
    let primary_labels: Vec<&str> = failing
        .attached_workflow
        .actions
        .iter()
        .filter(|a| a.primary)
        .map(|a| a.label.as_str())
        .collect();
    assert_eq!(primary_labels, vec!["Fix failing checks"]);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies both step-level and default Settings approval levels on state actions"
)]
fn state_action_honors_step_and_default_antigravity_approval_level() {
    use mergetray_core::sessions::{ApprovalLevel, ExecutionPolicy, SessionItem, SessionProvider};
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    let fixture = h.register_clone("state-action-approval");
    let repo = fixture.repository;
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();

    let mut step_rule = state_rule(
        "review-full",
        RuleId::PrReviewRequestedFromYou,
        false,
        None,
        "Review PR",
        "whoami",
    );
    if let NodeBody::AgentTask {
        provider,
        approval_level,
        ..
    } = &mut step_rule.node.body
    {
        *provider = Some(SessionProvider::Antigravity);
        *approval_level = Some(ApprovalLevel::AntigravityFullAccess);
    }

    let mut inherited_rule = state_rule(
        "fix-inherited",
        RuleId::PrChecksFailing,
        false,
        None,
        "Fix checks",
        "whoami",
    );
    if let NodeBody::AgentTask { provider, .. } = &mut inherited_rule.node.body {
        *provider = Some(SessionProvider::Antigravity);
    }

    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.name = "Antigravity state actions".to_owned();
    definition.target = WorkflowTarget::TriggerStream;
    definition.nodes.clear();
    definition.edges.clear();
    definition.attached = Some(AttachedWorkflow {
        start: None,
        nodes: BTreeMap::new(),
        loops: BTreeMap::new(),
        state_actions: vec![step_rule, inherited_rule],
    });
    h.edit_current(definition.clone());
    assert!(
        h.core.validate_workflow(&definition).unwrap().is_empty(),
        "problems: {:?}",
        h.core.validate_workflow(&definition).unwrap()
    );
    approve(&h, definition.id);

    let (stream, _) = open_pr_stream(&h, &fixture.clone, repo, "feat-agy-state", |pr| {
        pr.viewer_is_author = false;
        pr.review_requested_from_viewer = true;
        pr.checks = ChecksSummary {
            state: ChecksState::Failing,
            passed: 0,
            failed: 1,
            pending: 0,
            failing: vec!["ci".to_owned()],
            runs: Vec::new(),
        };
    });
    attach(&h, stream, definition.id).unwrap();

    // 1. State action with explicit AntigravityFullAccess launches with skip_permissions=true.
    let run_rule = |rule_id: &str| {
        let current = run(&h, stream);
        choose(
            &h,
            &current,
            StreamRunChoice::StartStateAction {
                rule_id: rule_id.to_owned(),
                agent: None,
                comment_ids: None,
            },
        )
        .unwrap();
        until(&h, stream, rule_id, |run| {
            run.steps
                .iter()
                .any(|s| s.node_id == rule_id && s.status == Step::Succeeded)
                && run.state() == State::NeedsYou
        });
        let session_id = run(&h, stream)
            .steps
            .iter()
            .find(|s| s.node_id == rule_id)
            .and_then(|s| s.session_id)
            .unwrap();
        let detail = h.session(session_id);
        let reply = detail
            .items
            .iter()
            .find_map(|record| match &record.item {
                SessionItem::AgentMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap();
        (detail, reply)
    };

    let (detail, reply) = run_rule("review-full");
    assert_eq!(
        detail.summary.session.execution_policy,
        ExecutionPolicy::Ordinary
    );
    assert_eq!(
        detail.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(reply.contains("skip_permissions=true"), "{reply}");

    // 2. State action with no step approval inherits Settings -> Agents AntigravityFullAccess.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let (detail, reply) = run_rule("fix-inherited");
    assert_eq!(
        detail.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(reply.contains("skip_permissions=true"), "{reply}");
}
