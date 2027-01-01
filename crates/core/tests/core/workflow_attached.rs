//! Workflows attached to a stream. Each stream has one lasting run, which
//! follows the Workflow tab's stage tracking and never works out a stage itself.
use super::*;
use mergetray_core::sessions::SessionState;
use mergetray_core::stream_workflow::{StreamWorkflowStage as Tracked, WorkflowStage as Stage};
use mergetray_core::workflows::attached::{
    StepAgent, StreamRun, StreamRunChoice as Choice, StreamRunState as State,
    StreamStepStatus as Step,
};
use mergetray_core::workflows::{
    AttachedNode, AttachedWorkflow, FactCheck, LoopLimit, PersonTask, WorkflowFact,
};
use std::collections::BTreeMap;

struct Placed {
    node: WorkflowNode,
    placement: AttachedNode,
}

fn placed(node: WorkflowNode, stage: Stage, starts_stage: bool, automatic: bool) -> Placed {
    Placed {
        node,
        placement: AttachedNode {
            stage,
            starts_stage,
            automatic,
            while_changed: false,
            time_limit_minutes: None,
        },
    }
}

fn start() -> Choice {
    Choice::Start { agent: None }
}

fn follow(port: &str) -> Choice {
    Choice::Follow {
        port: port.to_owned(),
        agent: None,
    }
}

fn plain(id: &str, body: NodeBody) -> WorkflowNode {
    WorkflowNode {
        id: id.to_owned(),
        label: id.to_owned(),
        max_iterations: None,
        shared: None,
        body,
    }
}

fn planning() -> Placed {
    placed(
        plain("planning", NodeBody::Planning),
        Stage::Planning,
        true,
        false,
    )
}

fn done() -> Placed {
    let end = NodeBody::End {
        outcome: EndOutcome::Succeeded,
        resolve_stream: false,
        handoff: None,
    };
    placed(plain("end", end), Stage::Done, true, true)
}

fn agent(id: &str, script: &str, stage: Stage, starts_stage: bool, automatic: bool) -> Placed {
    placed(
        task_node(id, script.to_owned()),
        stage,
        starts_stage,
        automatic,
    )
}

/// Planning, then these steps in order, then Done.
fn line(steps: Vec<Placed>) -> (Vec<Placed>, Vec<WorkflowEdge>) {
    let mut all = vec![planning()];
    all.extend(steps);
    all.push(done());
    let edges = all
        .iter()
        .zip(all.iter().skip(1))
        .map(|(from, to)| {
            let port = if from.node.id == "planning" {
                "build"
            } else {
                "next"
            };
            edge(&from.node.id, port, &to.node.id)
        })
        .collect();
    (all, edges)
}

fn draft(
    h: &Harness,
    repo: RepositoryId,
    (steps, edges): (Vec<Placed>, Vec<WorkflowEdge>),
) -> WorkflowDefinition {
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.target = WorkflowTarget::TriggerStream;
    definition.attached = Some(AttachedWorkflow {
        start: Some(steps.first().unwrap().node.id.clone()),
        nodes: steps
            .iter()
            .map(|step| (step.node.id.clone(), step.placement.clone()))
            .collect(),
        loops: BTreeMap::new(),
        state_actions: Vec::new(),
    });
    definition.nodes = steps.into_iter().map(|step| step.node).collect();
    definition.edges = edges;
    h.edit_current(definition.clone());
    definition
}

fn approve(h: &Harness, id: WorkflowId) {
    let revision = h.core.workflow(id).unwrap().workflow.revision;
    let _approved = h
        .dispatch(Action::ApproveWorkflow {
            workflow_id: id,
            revision,
        })
        .unwrap();
}

fn approved(
    h: &Harness,
    repo: RepositoryId,
    graph: (Vec<Placed>, Vec<WorkflowEdge>),
) -> WorkflowId {
    let id = draft(h, repo, graph).id;
    approve(h, id);
    id
}

fn attach(h: &Harness, stream_id: StreamId, workflow_id: WorkflowId) -> Result<(), CoreError> {
    h.dispatch(Action::AttachWorkflow {
        stream_id,
        workflow_id,
    })
    .map(|_outcome| ())
}

/// The stream's newest run.
fn run(h: &Harness, stream: StreamId) -> StreamRun {
    h.core.stream_runs(stream).unwrap().remove(0)
}

fn choose(h: &Harness, run: &StreamRun, choice: Choice) -> Result<(), CoreError> {
    h.dispatch(Action::ContinueStreamRun {
        run_id: run.id,
        visit: run.visit,
        choice,
    })
    .map(|_outcome| ())
}

fn build(h: &Harness, stream: StreamId) {
    let port = "build".to_owned();
    choose(h, &run(h, stream), follow(&port)).unwrap();
}

fn pass(h: &Harness) {
    let _pass = h.core.run_workflows();
}

fn until(h: &Harness, stream: StreamId, what: &str, check: impl Fn(&StreamRun) -> bool) {
    wait_until(what, || {
        pass(h);
        check(&run(h, stream))
    });
}

fn working(h: &Harness, stream: StreamId, node: &str) -> mergetray_core::ids::SessionId {
    until(h, stream, &format!("{node} to be running"), |run| {
        run.cursor.as_deref() == Some(node)
            && run.state() == State::Running
            && run.steps.last().unwrap().session_id.is_some()
    });
    let session = run(h, stream).steps.last().unwrap().session_id.unwrap();
    let _working = h.wait_for_state(session, SessionState::Working);
    session
}

fn set_pr(h: &Harness, pull: &mergetray_core::pulls::PullRequest, state: PullRequestState) {
    h.github
        .update_pull_request(pull.snapshot.number, |pr| pr.state = state);
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
}

fn visits(run: &StreamRun, node: &str) -> usize {
    run.steps.iter().filter(|step| step.node_id == node).count()
}

fn tracked(h: &Harness, stream: StreamId) -> Option<Tracked> {
    h.detail(stream).stream_workflow.current
}

/// A prompt that works until the returned file is written.
fn gated(h: &Harness, name: &str) -> (String, PathBuf) {
    let gate = h.worktrees.path().join(name);
    (format!("await {}", gate.display()), gate)
}

fn open_gate(gate: &Path) {
    open_gate_to(gate, "reply done");
}

/// Lets an agent waiting at `gate` go on with `script`.
fn open_gate_to(gate: &Path, script: &str) {
    // Written whole, so the agent can't read half of it.
    let partial = gate.with_extension("partial");
    std::fs::write(&partial, script).unwrap();
    std::fs::rename(partial, gate).unwrap();
}

#[test]
fn a_run_follows_the_tracked_stage_and_shares_its_saved_decisions() {
    let h = harness();
    let fixture = h.register_clone("attached-tracking");
    let repo = fixture.repository;
    let stream = h.create("Follow tracking", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "reply built", Stage::Build, true, false),
            agent("review", "reply reviewed", Stage::LocalReview, true, false),
            agent("respond", "reply fixed", Stage::PullRequest, true, false),
        ]),
    );

    // Attaching records Planning as the tracked decision. It doesn't keep its own.
    attach(&h, stream, workflow).unwrap();
    assert_eq!(tracked(&h, stream), Some(Tracked::Planning));
    assert_eq!(run(&h, stream).state(), State::NeedsYou);

    // Code changes don't end Planning. Only a person's Build it does.
    let path = h.environment(stream).path;
    std::fs::write(Path::new(&path).join("draft.txt"), "draft\n").unwrap();
    assert_eq!(tracked(&h, stream), Some(Tracked::Planning));
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("planning"));

    build(&h, stream);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("build"));
    assert_eq!(
        h.detail(stream).stream_workflow.instance.unwrap().stage,
        Tracked::Implement
    );

    // Commits move the tracked stage past review. The run stays where it is.
    git(Path::new(&path), &["add", "draft.txt"]);
    git(Path::new(&path), &["commit", "-m", "Draft"]);
    assert_eq!(tracked(&h, stream), Some(Tracked::CreatePullRequest));
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("build"));

    // A PR opened outside the workflow moves it, without running skipped steps.
    let _pull = h.open_pr(stream, "Follow tracking").unwrap();
    assert_eq!(
        tracked(&h, stream).map(Tracked::broad),
        Some(Stage::PullRequest)
    );
    pass(&h);
    let moved = run(&h, stream);
    assert_eq!(
        (moved.cursor.as_deref(), moved.state()),
        (Some("respond"), State::NeedsYou)
    );
    assert!(moved.steps.iter().all(|step| step.session_id.is_none()));
}

#[test]
fn a_person_can_start_a_different_step_from_the_workflow_graph() {
    let h = harness();
    let fixture = h.register_clone("attached-move");
    let repo = fixture.repository;
    let stream = h.create("Choose a step", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "hang", Stage::Build, true, false),
            agent("review", "hang", Stage::LocalReview, true, true),
        ]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let before = run(&h, stream);

    let movement = |node_id: &str, agent| Choice::Move {
        node_id: node_id.to_owned(),
        agent,
        start: false,
    };
    assert!(choose(&h, &before, movement("missing", None)).is_err());
    assert_eq!(run(&h, stream), before);
    choose(&h, &before, movement("review", None)).unwrap();
    let moved = run(&h, stream);
    assert_eq!(
        (moved.cursor.as_deref(), moved.state()),
        (Some("review"), State::NeedsYou)
    );
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Succeeded
    );
    pass(&h);
    assert_eq!(run(&h, stream), moved);
    assert!(choose(&h, &before, start()).is_err());

    choose(&h, &moved, movement("build", Some(StepAgent::default()))).unwrap();
    let ready = run(&h, stream);
    assert_eq!(
        (ready.cursor.as_deref(), ready.state()),
        (Some("build"), State::Ready)
    );
    assert!(ready.person_started());
    pass(&h);
    let started = run(&h, stream);
    assert_eq!(started.state(), State::Running, "{:?}", started.detail());
    let _session = working(&h, stream, "build");
    assert!(!run(&h, stream).steps.last().unwrap().automatic);
}

/// The header asks to reopen the pull request, so its one primary button opens
/// it, not a workflow step that's refused while it's closed.
fn leads_with_the_closed_pull_request(
    h: &Harness,
    stream: StreamId,
    pull: &mergetray_core::pulls::PullRequest,
) {
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::WorkflowStopped);
    let actions = detail.attached_workflow.actions;
    let primary: Vec<_> = actions
        .iter()
        .filter(|action| action.primary)
        .map(|action| action.action.clone())
        .collect();
    assert_eq!(
        primary,
        [mergetray_core::readiness::CallToAction::OpenPullRequest {
            number: pull.snapshot.number,
            url: pull.snapshot.url.clone(),
        }],
        "{actions:#?}"
    );
    assert!(
        actions.first().is_some_and(|action| action.primary),
        "{actions:#?}"
    );
}

#[test]
fn a_session_running_a_workflow_step_cannot_watch_events() {
    let h = harness();
    let fixture = h.register_clone("attached-watch");
    let stream = h.create("Step", Some(fixture.repository), None);
    let workflow = approved(
        &h,
        fixture.repository,
        line(vec![agent("build", "hang", Stage::Build, true, false)]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    until(&h, stream, "wait at manual step", |run| {
        run.cursor.as_deref() == Some("build") && run.state() == State::NeedsYou
    });
    choose(&h, &run(&h, stream), start()).unwrap();
    let session_id = working(&h, stream, "build");
    let refused = h
        .core
        .dispatch(
            Actor::Agent { session_id },
            Action::WatchEvents {
                session_id,
                filter: mergetray_core::sessions::EventWatchFilter {
                    stream_ids: vec![stream],
                    ..Default::default()
                },
                after: None,
            },
        )
        .unwrap_err();
    assert!(refused.to_string().contains("workflow step"), "{refused}");
}

#[test]
fn a_close_outside_mergetray_stops_the_step_and_asks() {
    let h = harness();
    let fixture = h.register_clone("attached-close");
    let repo = fixture.repository;
    let stream = h.create("Closed elsewhere", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "hang", Stage::Build, true, true),
            agent("respond", "reply fixed", Stage::PullRequest, true, false),
        ]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let session = working(&h, stream, "build");
    let pull = h.open_pr(stream, "Closed elsewhere").unwrap();

    set_pr(&h, &pull, PullRequestState::Closed);
    pass(&h);
    let _stopped = h.wait_for_state(session, SessionState::Interrupted);
    for _ in 0..3 {
        pass(&h);
    }
    let asking = run(&h, stream);
    assert_eq!(asking.state(), State::NeedsYou);
    assert!(asking.detail().unwrap().contains("closed"));
    assert_eq!(asking.steps.len(), 2, "Planning and one build step");
    leads_with_the_closed_pull_request(&h, stream, &pull);

    // Continuing can't restart work on a closed PR.
    assert!(choose(&h, &asking, start()).is_err());
    assert_eq!(visits(&run(&h, stream), "build"), 1);

    // Reopening it is a new fact, so the run moves to where the PR is.
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("respond"));

    // Already in the pull request stage, a close asks, and a reopen clears it.
    set_pr(&h, &pull, PullRequestState::Closed);
    pass(&h);
    let asking = run(&h, stream);
    assert_eq!(asking.state(), State::NeedsYou);
    assert!(asking.detail().unwrap().contains("closed"));
    leads_with_the_closed_pull_request(&h, stream, &pull);

    // Stopping it while it asks doesn't make it ask again.
    let _stopped = h
        .dispatch(Action::StopStreamRun { run_id: asking.id })
        .unwrap();
    pass(&h);
    let stopped = run(&h, stream);
    assert!(stopped.detail().unwrap().contains("Stopped"));
    assert_eq!(stopped.visit, asking.visit);
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    let reopened = run(&h, stream);
    assert_eq!(reopened.cursor.as_deref(), Some("respond"));
    assert_eq!(reopened.state(), State::NeedsYou);
    assert_eq!(reopened.detail(), None);
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
}

/// Planning, Build, then a pull request stage whose “Comments, checks and
/// merging” step leads a closed pull request to an end that archives.
fn with_closed_exit(h: &Harness, repo: RepositoryId) -> WorkflowId {
    let end = |id: &str, resolve_stream, starts_stage| {
        let body = NodeBody::End {
            outcome: EndOutcome::Succeeded,
            resolve_stream,
            handoff: None,
        };
        placed(plain(id, body), Stage::Done, starts_stage, true)
    };
    let respond = NodeBody::YourTurn {
        task: PersonTask::RespondToPullRequest,
    };
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, false),
        agent("pr-fix", "hang", Stage::PullRequest, false, false),
        placed(plain("respond", respond), Stage::PullRequest, true, false),
        end("end", false, true),
        end("archived", true, false),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "pr-fix"),
        edge("pr-fix", "next", "respond"),
        edge("respond", "merged", "end"),
        edge("respond", "closed", "archived"),
    ];
    approved(h, repo, (steps, edges))
}

#[test]
fn a_connected_closed_port_ends_the_run_and_a_reopen_brings_it_back() {
    let h = harness();
    let fixture = h.register_clone("attached-closed-exit");
    let repo = fixture.repository;
    let workflow = with_closed_exit(&h, repo);
    let attention = |stream| h.detail(stream).summary.stream.attention;
    let archived = |run: &StreamRun| {
        run.state() == State::Finished
            && run.cursor.as_deref() == Some("archived")
            && run.detail() == Some("The pull request was closed without merging.")
    };

    let stream = h.create("Closed at the pull request", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let pull = h.open_pr(stream, "Closed at the pull request").unwrap();
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("respond"));

    // Closing follows Closed to the end, which archives the stream.
    set_pr(&h, &pull, PullRequestState::Closed);
    until(&h, stream, "the closed exit", archived);
    let ended = run(&h, stream);
    assert_eq!(attention(stream), Attention::Done);

    // Reopening the pull request brings the stream and its workflow back.
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    assert_eq!(attention(stream), Attention::Active);
    let resumed = run(&h, stream);
    assert_ne!(resumed.id, ended.id);
    assert_eq!(resumed.workflow_id, workflow);
    assert_eq!(
        (resumed.cursor.as_deref(), resumed.state(), resumed.detail()),
        (Some("respond"), State::NeedsYou, None)
    );

    // Reactivating the stream while the pull request is still closed
    // doesn't attach the workflow again, as after a merge.
    set_pr(&h, &pull, PullRequestState::Closed);
    until(&h, stream, "the closed exit again", archived);
    let ended = run(&h, stream);
    set_attention(&h, stream, AttentionChange::Active);
    pass(&h);
    assert_eq!(run(&h, stream).id, ended.id);

    // A step running elsewhere in the Pull request stage is stopped, and the
    // run leaves through the stage's Closed port.
    let stream = h.create("Closed during a fix", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let pull = h.open_pr(stream, "Closed during a fix").unwrap();
    pass(&h);
    let at_respond = run(&h, stream);
    let fix = Choice::Move {
        node_id: "pr-fix".to_owned(),
        agent: Some(StepAgent::default()),
        start: true,
    };
    choose(&h, &at_respond, fix).unwrap();
    let session = working(&h, stream, "pr-fix");
    set_pr(&h, &pull, PullRequestState::Closed);
    until(&h, stream, "the closed exit during a fix", archived);
    let _stopped = h.wait_for_state(session, SessionState::Interrupted);
    let fixing = run(&h, stream);
    let step = fixing
        .steps
        .iter()
        .rfind(|step| step.node_id == "pr-fix")
        .unwrap();
    assert_eq!(step.status, Step::Interrupted);
    assert_eq!(attention(stream), Attention::Done);
}

/// A run its pull request's Closed port ended, at `end`.
fn closed_at(end: &'static str) -> impl Fn(&StreamRun) -> bool {
    move |run| {
        run.state() == State::Finished
            && run.cursor.as_deref() == Some(end)
            && run.detail() == Some("The pull request was closed without merging.")
    }
}

/// Planning, Build, then a pull request stage that starts at “Update the
/// pull request”, whose Closed port leads to an end that leaves the stream
/// open.
fn with_update_closed_exit(h: &Harness, repo: RepositoryId) -> WorkflowId {
    let end = |id: &str, starts_stage| {
        let body = NodeBody::End {
            outcome: EndOutcome::Succeeded,
            resolve_stream: false,
            handoff: None,
        };
        placed(plain(id, body), Stage::Done, starts_stage, true)
    };
    let update = NodeBody::YourTurn {
        task: PersonTask::UpdatePullRequest,
    };
    let respond = NodeBody::YourTurn {
        task: PersonTask::RespondToPullRequest,
    };
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, false),
        placed(plain("update", update), Stage::PullRequest, true, false),
        placed(plain("respond", respond), Stage::PullRequest, false, false),
        end("end", true),
        end("abandoned", false),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "update"),
        edge("update", "next", "respond"),
        edge("respond", "merged", "end"),
        edge("update", "closed", "abandoned"),
    ];
    approved(h, repo, (steps, edges))
}

#[test]
fn update_the_pull_request_can_leave_through_closed_without_archiving() {
    let h = harness();
    let fixture = h.register_clone("attached-update-closed-exit");
    let repo = fixture.repository;
    let workflow = with_update_closed_exit(&h, repo);
    let attention = |stream| h.detail(stream).summary.stream.attention;
    let attention_changes = |stream| {
        pulls::event_kinds(&h, stream)
            .iter()
            .filter(|kind| *kind == "attention_changed")
            .count()
    };

    let stream = h.create("Closed while updating", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let pull = h.open_pr(stream, "Closed while updating").unwrap();
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("update"));

    // Closing follows the update step's Closed port to an end that doesn't
    // resolve the stream, so the run finishes and the stream stays active.
    set_pr(&h, &pull, PullRequestState::Closed);
    until(
        &h,
        stream,
        "the update step's closed exit",
        closed_at("abandoned"),
    );
    let ended = run(&h, stream);
    assert_eq!(attention(stream), Attention::Active);
    let changes = attention_changes(stream);

    // Reopening brings the workflow back without touching the stream.
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    assert_eq!(attention(stream), Attention::Active);
    assert_eq!(attention_changes(stream), changes);
    let resumed = run(&h, stream);
    assert_ne!(resumed.id, ended.id);
    assert_eq!(resumed.workflow_id, workflow);
    assert_eq!(
        (resumed.cursor.as_deref(), resumed.state(), resumed.detail()),
        (Some("update"), State::NeedsYou, None)
    );
}

#[test]
fn a_stream_archived_by_a_closed_exit_comes_back_for_a_new_pull_request() {
    let h = harness();
    let fixture = h.register_clone("attached-closed-exit-new-pr");
    let repo = fixture.repository;
    let workflow = with_closed_exit(&h, repo);
    let attention = |stream| h.detail(stream).summary.stream.attention;

    let stream = h.create("Closed, then tried again", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let branch = h.environment(stream).branch;
    let first = h.open_pr(stream, "First try").unwrap();
    pass(&h);
    set_pr(&h, &first, PullRequestState::Closed);
    until(&h, stream, "the closed exit", closed_at("archived"));
    let ended = run(&h, stream);
    assert_eq!(attention(stream), Attention::Done);

    // A second pull request from the same branch replaces the closed one,
    // and brings back the stream with its workflow, not just the run.
    let second = h
        .github
        .add_pull_request(&branch, "main", "Second try", false);
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(second),
        })
        .unwrap();
    assert_eq!(attention(stream), Attention::Active);
    let resumed = run(&h, stream);
    assert_ne!(resumed.id, ended.id);
    assert_eq!(resumed.workflow_id, workflow);
    assert_eq!(
        (resumed.cursor.as_deref(), resumed.state()),
        (Some("respond"), State::NeedsYou)
    );
}

#[test]
fn a_reopened_pull_request_brings_the_stream_back_even_if_its_workflow_is_gone() {
    let h = harness();
    let fixture = h.register_clone("attached-closed-exit-archived-workflow");
    let repo = fixture.repository;
    let workflow = with_closed_exit(&h, repo);
    let attention = |stream| h.detail(stream).summary.stream.attention;

    let stream = h.create("Closed, workflow archived", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let pull = h.open_pr(stream, "Closed, workflow archived").unwrap();
    pass(&h);
    set_pr(&h, &pull, PullRequestState::Closed);
    until(&h, stream, "the closed exit", closed_at("archived"));
    let ended = run(&h, stream);
    assert_eq!(attention(stream), Attention::Done);

    // With its workflow archived, the repository's default takes its place,
    // and the stream still comes back for the reopened pull request.
    let _archived = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: workflow,
        })
        .unwrap();
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    assert_eq!(attention(stream), Attention::Active);
    let attached = run(&h, stream);
    assert_ne!(attached.id, ended.id);
    assert_ne!(attached.workflow_id, workflow);
    assert_ne!(attached.state(), State::Finished);
}

#[test]
fn a_stream_archived_again_after_its_pull_request_reopened_stays_archived() {
    let h = harness();
    let fixture = h.register_clone("attached-closed-exit-archived-again");
    let repo = fixture.repository;
    let workflow = with_closed_exit(&h, repo);
    // A default with no Pull request stage, so the reopened pull request
    // gets no run at all.
    let no_pull_request_stage = approved(
        &h,
        repo,
        line(vec![agent(
            "my-build",
            "reply built",
            Stage::Build,
            true,
            false,
        )]),
    );
    let _default = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: repo,
            workflow_id: no_pull_request_stage,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let attention = |stream| h.detail(stream).summary.stream.attention;

    let stream = h.create("Archived again", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let pull = h.open_pr(stream, "Archived again").unwrap();
    pass(&h);
    set_pr(&h, &pull, PullRequestState::Closed);
    until(&h, stream, "the closed exit", closed_at("archived"));
    let ended = run(&h, stream);
    let _archived = h
        .dispatch(Action::ArchiveWorkflow {
            workflow_id: workflow,
        })
        .unwrap();

    // The reopening brings the stream back, though no run comes with it.
    set_pr(&h, &pull, PullRequestState::Open);
    pass(&h);
    assert_eq!(attention(stream), Attention::Active);
    assert_eq!(run(&h, stream).id, ended.id);

    // Archived again while the pull request is open, it stays archived
    // however often the pull request is refreshed, and gets no run.
    set_attention(&h, stream, AttentionChange::Done);
    set_pr(&h, &pull, PullRequestState::Open);
    let _report = h.core.sync_pull_requests();
    pass(&h);
    assert_eq!(attention(stream), Attention::Done);
    assert_eq!(run(&h, stream).id, ended.id);
}

#[test]
fn a_restart_never_repeats_an_agent_step_on_its_own() {
    let mut h = harness();
    let database = h.worktrees.path().join("attached-agent.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("attached-agent");
    let repo = fixture.repository;
    let stream = h.create("Restart during an agent", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, true)]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let _session = working(&h, stream, "build");

    tasks::reopen(&mut h, &database);
    for _ in 0..3 {
        pass(&h);
    }
    let interrupted = run(&h, stream);
    assert_eq!(interrupted.state(), State::NeedsYou);
    assert_eq!(interrupted.steps.last().unwrap().status, Step::Interrupted);
    assert_eq!(visits(&interrupted, "build"), 1);

    // The same run goes on when a person says so, and an old click can't.
    choose(&h, &interrupted, start()).unwrap();
    let _again = working(&h, stream, "build");
    assert_eq!(run(&h, stream).id, interrupted.id);
    assert!(choose(&h, &interrupted, start()).is_err());
    assert_eq!(visits(&run(&h, stream), "build"), 2);
}

/// A step MergeTray stopped offers to run it again, never to skip past it:
/// a person who's done with the work archives the stream.
#[test]
fn a_stopped_step_offers_only_to_run_it_again() {
    let mut h = harness();
    let database = h.worktrees.path().join("attached-no-move-on.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("attached-no-move-on");
    let repo = fixture.repository;
    let stream = h.create("Restart mid-build", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "hang", Stage::Build, true, true),
            agent("respond", "reply fixed", Stage::PullRequest, true, false),
        ]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let session = working(&h, stream, "build");

    tasks::reopen(&mut h, &database);
    for _ in 0..3 {
        pass(&h);
    }
    let interrupted = run(&h, stream);
    assert_eq!(interrupted.steps.last().unwrap().status, Step::Interrupted);
    let detail = interrupted.detail().unwrap();
    assert!(detail.ends_with("then run it again."), "{detail}");

    let actions = h.detail(stream).attached_workflow.actions;
    let labels: Vec<_> = actions.iter().map(|action| action.label.as_str()).collect();
    assert!(
        labels.iter().any(|label| label.ends_with(" again")),
        "{labels:?}"
    );
    assert!(!labels.contains(&"Move on"), "{labels:?}");
    assert!(
        !actions.iter().any(|action| action.id.ends_with(":skip")),
        "{labels:?}"
    );

    // The agent left changes behind. The stopped step still speaks for the
    // stream, not "Review changes before creating a pull request", even
    // after another restart.
    let (environment, _) = h.ensure(stream).unwrap();
    std::fs::write(
        Path::new(&environment.path).join("partial.txt"),
        "half done",
    )
    .unwrap();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
    tasks::reopen(&mut h, &database);
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );

    // Continuing the stopped step's session hands it to the person. When
    // that session is stopped too, its work isn't ready for review: the
    // interrupted session is next, not "Review changes before creating a
    // pull request".
    let _sent = h.follow_up(session, "hang").unwrap();
    tasks::reopen(&mut h, &database);
    for _ in 0..3 {
        pass(&h);
    }
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(readiness.rule, RuleId::SessionInterrupted, "{readiness:#?}");
    assert!(
        !readiness
            .explanation
            .candidates
            .iter()
            .any(|candidate| candidate.rule == RuleId::LocalReviewAvailable),
        "{readiness:#?}"
    );
}

#[test]
fn switching_during_a_step_lets_it_finish_and_starts_at_the_stage_it_reached() {
    let h = harness();
    let fixture = h.register_clone("attached-switch");
    let repo = fixture.repository;
    let (script, gate) = gated(&h, "switch.script");
    let automatic = approved(
        &h,
        repo,
        line(vec![
            agent("build", &script, Stage::Build, true, true),
            agent("review", "hang", Stage::LocalReview, true, true),
        ]),
    );
    let manual = approved(
        &h,
        repo,
        line(vec![
            agent("my-build", "reply built", Stage::Build, true, false),
            agent("my-review", "reply ok", Stage::LocalReview, true, false),
        ]),
    );
    let _default = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: repo,
            workflow_id: automatic,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let stream = h.create("Take over", Some(repo), None);
    build(&h, stream);
    let session = working(&h, stream, "build");
    let old = run(&h, stream).id;

    attach(&h, stream, manual).unwrap();
    pass(&h);
    assert_eq!(
        run(&h, stream).id,
        old,
        "the running step isn't interrupted"
    );
    assert_eq!(
        h.session(session).summary.session.state,
        SessionState::Working
    );

    open_gate(&gate);
    until(&h, stream, "the switch", |run| run.workflow_id == manual);
    for _ in 0..3 {
        pass(&h);
    }
    let switched = run(&h, stream);
    assert_eq!(
        (switched.cursor.as_deref(), switched.state()),
        (Some("my-review"), State::NeedsYou)
    );
    let runs = h.core.stream_runs(stream).unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!((runs[1].id, runs[1].state()), (old, State::Replaced));
    assert_eq!(visits(&runs[1], "build"), 1);
    assert_eq!(visits(&runs[1], "review"), 0);
}

#[test]
fn streams_share_a_workflow_at_once_and_fail_separately() {
    let h = harness();
    let fixture = h.register_clone("attached-parallel");
    let repo = fixture.repository;
    let workflow = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, true)]),
    );
    let failing = approved(
        &h,
        repo,
        line(vec![agent("build", "fail", Stage::Build, true, true)]),
    );
    let first = h.create("First", Some(repo), None);
    let second = h.create("Second", Some(repo), None);
    for stream in [first, second] {
        attach(&h, stream, workflow).unwrap();
        build(&h, stream);
    }
    let first_session = working(&h, first, "build");
    let _second_session = working(&h, second, "build");

    // Both automatic slots are used, so a third waits and says why. A step a
    // person starts doesn't wait for them.
    let third = h.create("Third", Some(repo), None);
    attach(&h, third, workflow).unwrap();
    build(&h, third);
    for _ in 0..3 {
        pass(&h);
    }
    let waiting = run(&h, third);
    assert_eq!(waiting.state(), State::Ready);
    assert!(waiting.detail().unwrap().contains("2 automatic"));
    let by_hand = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, false)]),
    );
    let fourth = h.create("Fourth", Some(repo), None);
    attach(&h, fourth, by_hand).unwrap();
    build(&h, fourth);
    choose(&h, &run(&h, fourth), start()).unwrap();
    let _fourth_session = working(&h, fourth, "build");

    // One stream's step fails. Only that stream needs a person.
    let _stopped = h
        .dispatch(Action::InterruptSession {
            session_id: first_session,
        })
        .unwrap();
    until(&h, first, "the first stream to ask", |run| {
        run.state() == State::NeedsYou
    });
    let _third_session = working(&h, third, "build");
    assert_eq!(run(&h, second).state(), State::Running);
    assert_eq!(visits(&run(&h, first), "build"), 1);
    for stream in [second, third] {
        let run_id = run(&h, stream).id;
        let _stopped = h.dispatch(Action::StopStreamRun { run_id }).unwrap();
        until(&h, stream, "the step to stop", |run| {
            run.state() == State::NeedsYou
        });
    }

    // Repeated failures never pause the workflow for anyone else.
    for number in 0..4 {
        let stream = h.create(&format!("Failure {number}"), Some(repo), None);
        attach(&h, stream, failing).unwrap();
        build(&h, stream);
        until(&h, stream, "the failure", |run| {
            run.state() == State::NeedsYou && visits(run, "build") == 1
        });
    }
    assert_eq!(
        h.core.workflow(failing).unwrap().workflow.state,
        WorkflowState::Enabled
    );
}

#[test]
fn stopping_holds_the_run_until_a_person_continues() {
    let h = harness();
    let fixture = h.register_clone("attached-stop");
    let repo = fixture.repository;
    let stream = h.create("Stop", Some(repo), None);
    let workflow = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, true)]),
    );
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let session = working(&h, stream, "build");
    let run_id = run(&h, stream).id;
    let _stopped = h.dispatch(Action::StopStreamRun { run_id }).unwrap();
    let _idle = h.wait_for_state(session, SessionState::Interrupted);
    for _ in 0..3 {
        pass(&h);
    }
    let stopped = run(&h, stream);
    assert_eq!(stopped.state(), State::NeedsYou);
    assert_eq!(visits(&stopped, "build"), 1);
    choose(&h, &stopped, start()).unwrap();
    let again = working(&h, stream, "build");

    // It's waiting at the same step again, but a click from last time is old.
    let _stopped = h.dispatch(Action::StopStreamRun { run_id }).unwrap();
    let _idle = h.wait_for_state(again, SessionState::Interrupted);
    let waiting = run(&h, stream);
    assert_eq!(
        (waiting.cursor.as_deref(), waiting.state()),
        (Some("build"), State::NeedsYou)
    );
    let refused = choose(&h, &stopped, start()).unwrap_err();
    assert!(refused.to_string().contains("moved on"), "{refused}");
    assert_eq!(run(&h, stream), waiting);
}

fn only_mergetrays_tools_are_preapproved(config: &serde_json::Value) {
    // It can't ask, so MergeTray's own tools are allowed up front. MergeTray
    // checks each request. No other server gets this.
    assert_eq!(
        config.pointer("/mcp_servers.mergetray/default_tools_approval_mode"),
        Some(&serde_json::json!("approve"))
    );
    assert_eq!(
        config
            .to_string()
            .matches("default_tools_approval_mode")
            .count(),
        1
    );
}

#[test]
fn automatic_steps_cannot_reach_past_their_worktree() {
    use mergetray_core::sessions::ExecutionPolicy;

    let h = harness();
    let fixture = h.register_clone("attached-limits");
    let repo = fixture.repository;
    let automatic = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, true)]),
    );
    let stream = h.create("Limited", Some(repo), None);
    attach(&h, stream, automatic).unwrap();
    build(&h, stream);
    let session_id = working(&h, stream, "build");
    let session = h.session(session_id).summary.session;
    assert_eq!(session.execution_policy, ExecutionPolicy::WorktreeOnly);
    let params = sessions::thread_start_params(&session);
    assert_eq!(params["sandbox"], "workspace-write");
    assert_eq!(params["approvalPolicy"], "never");
    let config = &params["config"];
    assert_eq!(config["sandbox_workspace_write.network_access"], false);
    assert_eq!(
        config["sandbox_workspace_write.writable_roots"],
        serde_json::json!([])
    );
    assert_eq!(config["mcp_servers.writer.enabled"], false);
    only_mergetrays_tools_are_preapproved(config);

    // Nor ask MergeTray to do what it can't. Each of these would start
    // something without its limits, or run a command outside them.
    let actor = Actor::Agent { session_id };
    let child = h.create("Child", Some(repo), Some(stream));
    for action in [
        Action::CreateStream {
            title: "Unlimited".to_owned(),
            intent: "Push it".to_owned(),
            repository_id: Some(repo),
            parent_id: Some(stream),
            source: None,
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        },
        Action::StartStreamWork {
            approval_level: None,
            stream_id: child,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        },
        Action::CreateWorkflow {
            repository_id: Some(repo),
            time_zone: "UTC".to_owned(),
        },
        Action::EnableWorkflow {
            workflow_id: automatic,
        },
        Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        },
    ] {
        let kind = action.kind();
        let refused = h.core.dispatch(actor, action).unwrap_err();
        assert!(
            refused.to_string().contains("automatic step"),
            "{kind}: {refused}"
        );
    }

    // It can still keep the plan up to date.
    let _commented = h
        .core
        .dispatch(
            actor,
            Action::AddContextComment {
                stream_id: stream,
                reply_to: None,
                section: None,
                quote: None,
                body: "Building it now.".to_owned(),
            },
        )
        .unwrap();
    assert_eq!(h.detail(stream).context_threads.len(), 1);

    // A step a person starts keeps the permissions it always had.
    let by_hand = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, false)]),
    );
    let other = h.create("By hand", Some(repo), None);
    attach(&h, other, by_hand).unwrap();
    build(&h, other);
    choose(&h, &run(&h, other), start()).unwrap();
    let session = working(&h, other, "build");
    assert_eq!(
        h.session(session).summary.session.execution_policy,
        ExecutionPolicy::Ordinary
    );
}

/// A workflow a person turned on, and an agent attempting to edit it.
struct ApprovedAgentContext {
    stream: StreamId,
    actor: Actor,
    definition: WorkflowDefinition,
    approved: u32,
}

fn approved_agent_context(h: &Harness, repo: RepositoryId) -> ApprovedAgentContext {
    h.enable_cross_stream_and_automation_mcp();
    let stream = h.create("Policy", Some(repo), None);
    let definition = draft(
        h,
        repo,
        line(vec![agent(
            "build",
            "reply reviewed",
            Stage::Build,
            true,
            false,
        )]),
    );
    let id = definition.id;
    approve(h, id);
    let (session, _) = h.start_session(stream, "reply hello").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let actor = Actor::Agent {
        session_id: session.id,
    };
    let approved = h.core.workflow(id).unwrap().workflow.revision;
    ApprovedAgentContext {
        stream,
        actor,
        definition,
        approved,
    }
}

#[test]
fn saving_an_enabled_workflow_updates_new_streams_and_gates_agent_edits() {
    let h = harness();
    let fixture = h.register_clone("attached-approval");
    let repo = fixture.repository;
    let ApprovedAgentContext {
        stream,
        actor,
        mut definition,
        approved: revision,
    } = approved_agent_context(&h, repo);
    let id = definition.id;
    attach(&h, stream, id).unwrap();
    let current = run(&h, stream);
    assert_eq!(current.revision, revision);
    assert!(
        !current
            .definition
            .attached
            .unwrap()
            .nodes
            .get("build")
            .unwrap()
            .automatic
    );

    // An agent cannot silently edit an enabled stream workflow; it requires human approval.
    let mut sneaky = definition.clone();
    sneaky
        .attached
        .as_mut()
        .unwrap()
        .nodes
        .get_mut("build")
        .unwrap()
        .automatic = true;
    *sneaky.nodes.get_mut(1).unwrap() = task_node("build", "reply sneaky".to_owned());
    let err = h
        .core
        .dispatch(
            actor,
            Action::EditWorkflow {
                expected_revision: revision,
                definition: sneaky,
            },
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::WorkflowApprovalRequired(_)),
        "{err}"
    );
    assert_eq!(h.core.workflow(id).unwrap().workflow.revision, revision);

    // EnableWorkflow is still refused for attached workflows.
    assert!(
        h.dispatch(Action::EnableWorkflow { workflow_id: id })
            .is_err()
    );

    // A person saving an enabled workflow immediately updates the live version for new streams,
    // while existing streams keep their snapshotted version.
    definition.name = "Renamed by a person".to_owned();
    h.edit_current(definition);
    let updated_revision = h.core.workflow(id).unwrap().workflow.revision;
    assert!(updated_revision > revision);
    let other = h.create("Other", Some(repo), None);
    attach(&h, other, id).unwrap();
    assert_eq!(run(&h, other).revision, updated_revision);
    assert_eq!(run(&h, other).definition.name, "Renamed by a person");
    assert_eq!(
        run(&h, stream).revision,
        revision,
        "existing streams keep their version"
    );

    // Stale ApproveWorkflow calls are still rejected.
    assert!(
        h.dispatch(Action::ApproveWorkflow {
            workflow_id: id,
            revision,
        })
        .is_err()
    );
}

#[test]
fn automatic_steps_use_the_selected_provider_and_never_queue_approvals() {
    use mergetray_core::sessions::{ExecutionPolicy, SessionItem, SessionProvider};

    // Without the command sandbox, an automatic Claude Code step has no Bash.
    let h = harness_with_tools(|tools| tools.sandbox_exec = None);
    let fixture = h.register_clone("attached-providers");
    let repo = fixture.repository;
    let _outcome = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();

    let run_auto = |provider: Option<SessionProvider>, script: &str| {
        let mut step = agent("build", script, Stage::Build, true, true);
        if let NodeBody::AgentTask { provider: slot, .. } = &mut step.node.body {
            *slot = provider;
        }
        let wf = approved(&h, repo, line(vec![step]));
        let title = provider.map_or("Default agent", SessionProvider::name);
        let stream = h.create(title, Some(repo), None);
        attach(&h, stream, wf).unwrap();
        build(&h, stream);
        until(&h, stream, title, |run| run.state() == State::Finished);
        let session_id = run(&h, stream)
            .steps
            .iter()
            .find(|step| step.node_id == "build")
            .and_then(|step| step.session_id)
            .unwrap();
        let detail = h.session(session_id);
        assert_eq!(
            detail.summary.session.execution_policy,
            ExecutionPolicy::WorktreeOnly
        );
        assert!(detail.approvals.is_empty());
        detail
    };
    let reply = |detail: &mergetray_core::queries::SessionDetail| {
        detail
            .items
            .iter()
            .find_map(|record| match &record.item {
                SessionItem::AgentMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap()
    };

    let claude = run_auto(Some(SessionProvider::ClaudeCode), "ask printf unexpected");
    assert_eq!(claude.summary.session.provider, SessionProvider::ClaudeCode);
    assert!(reply(&claude).contains("couldn't run it"));
    let args = &headless_claude::launches(&claude.summary.session)[0];
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--permission-mode", "default"])
    );
    let brief = args
        .windows(2)
        .find(|pair| pair[0] == "--append-system-prompt-file")
        .unwrap();
    assert!(
        !std::fs::read_to_string(&brief[1])
            .unwrap()
            .contains("This is an automatic workflow step.")
    );

    let outside = h.worktrees.path().join("outside.txt");
    let pi = run_auto(
        Some(SessionProvider::Pi),
        &format!("outside {}", outside.display()),
    );
    assert_eq!(pi.summary.session.provider, SessionProvider::Pi);
    assert!(!outside.exists());
    let launches = headless_pi::pi_launches(&pi.summary.session);
    let args = headless_pi::args_of(&launches[0]);
    let config = PathBuf::from(launches[0]["agentDir"].as_str().unwrap());
    assert!(config.is_dir() && !config.join("mcp.json").exists());
    assert!(args.iter().any(|arg| arg == "--no-approve"));
    assert!(args.iter().any(|arg| arg == "--offline"));
    assert!(
        args.windows(2)
            .any(|pair| pair[0] == "--tools" && !pair[1].split(',').any(|tool| tool == "bash"))
    );
    let brief = headless_pi::flag(&args, "--append-system-prompt").unwrap();
    assert!(
        !std::fs::read_to_string(brief)
            .unwrap()
            .contains("This is an automatic workflow step.")
    );

    let _outcome = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: SessionProvider::ClaudeCode,
            },
        })
        .unwrap();
    let default = run_auto(None, "reply built with default");
    assert_eq!(
        default.summary.session.provider,
        SessionProvider::ClaudeCode
    );
}

#[test]
fn automatic_antigravity_steps_use_auto_mode_and_decline_permissions() {
    use mergetray_core::sessions::{ExecutionPolicy, SessionItem, SessionProvider};

    let h = harness();
    h.set_automatic_full_access(false);
    let fixture = h.register_clone("attached-antigravity");
    let repo = fixture.repository;
    let _outcome = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();

    let run_agy = |script: &str| {
        let mut step = agent("build", script, Stage::Build, true, true);
        if let NodeBody::AgentTask { provider, .. } = &mut step.node.body {
            *provider = Some(SessionProvider::Antigravity);
        }
        let wf = approved(&h, repo, line(vec![step]));
        let stream = h.create(script, Some(repo), None);
        attach(&h, stream, wf).unwrap();
        build(&h, stream);
        until(&h, stream, script, |run| run.state() == State::Finished);
        let session_id = run(&h, stream)
            .steps
            .iter()
            .find(|step| step.node_id == "build")
            .and_then(|step| step.session_id)
            .unwrap();
        let detail = h.session(session_id);
        assert_eq!(
            detail.summary.session.provider,
            SessionProvider::Antigravity
        );
        assert_eq!(
            detail.summary.session.execution_policy,
            ExecutionPolicy::WorktreeOnly
        );
        assert!(detail.approvals.is_empty());
        detail
            .items
            .iter()
            .find_map(|record| match &record.item {
                SessionItem::AgentMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap()
    };

    assert!(run_agy("whoami").contains("mode=auto skip_permissions=false mcp=mergetray"));
    assert_eq!(run_agy("ask"), "Declined");
    assert_eq!(
        run_agy("ask-mcp mcp_mergetray_list_review_comments"),
        "Approved"
    );
    assert_eq!(
        run_agy("ask-mcp mcp_mergetray_save_preview_command"),
        "Declined"
    );
    assert_eq!(
        run_agy("ask-mcp mcp_mergetray_add_review_comment"),
        "Declined"
    );
    assert_eq!(run_agy("ask-mcp mcp_mergetray_read_session"), "Declined");
    assert_eq!(run_agy("ask-mcp mcp_mergetray_list_workflows"), "Declined");
    assert_eq!(run_agy("ask-mcp mcp_mergetray_get_metrics"), "Declined");
    assert_eq!(run_agy("ask-mcp mcp_github_list_issues"), "Declined");
    assert_eq!(run_agy("ask-mcp mcp_mergetray_evil_tool"), "Declined");
    assert_eq!(
        run_agy("ask-mcp mcp_mergetray_create_stream_workflow"),
        "Declined"
    );
    assert!(!run_agy("echo").contains("This is an automatic workflow step."));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "covers step override, global default, opt-out override, and round reuse for Antigravity approval levels"
)]
fn antigravity_approval_levels_apply_to_automatic_and_manual_attached_steps() {
    use mergetray_core::sessions::{ApprovalLevel, ExecutionPolicy, SessionItem, SessionProvider};
    use mergetray_core::settings::AgentPreference;

    let h = harness();
    h.set_automatic_full_access(false);
    let fixture = h.register_clone("attached-antigravity-approval");
    let repo = fixture.repository;
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();

    let run_step = |script: &str,
                    automatic: bool,
                    step_approval: Option<ApprovalLevel>|
     -> (mergetray_core::queries::SessionDetail, String) {
        let mut step = agent("build", script, Stage::Build, true, automatic);
        if let NodeBody::AgentTask {
            provider,
            approval_level,
            ..
        } = &mut step.node.body
        {
            *provider = Some(SessionProvider::Antigravity);
            *approval_level = step_approval;
        }
        let wf = approved(&h, repo, line(vec![step]));
        let stream = h.create(script, Some(repo), None);
        attach(&h, stream, wf).unwrap();
        build(&h, stream);
        if !automatic {
            until(&h, stream, "wait at manual step", |run| {
                run.cursor.as_deref() == Some("build") && run.state() == State::NeedsYou
            });
            choose(&h, &run(&h, stream), start()).unwrap();
        }
        until(&h, stream, script, |run| run.state() == State::Finished);
        let session_id = run(&h, stream)
            .steps
            .iter()
            .find(|step| step.node_id == "build")
            .and_then(|step| step.session_id)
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

    // 1. Per-step Full access on an automatic step launches with --dangerously-skip-permissions
    // while keeping WorktreeOnly MCP scoping.
    let (auto_full, reply) = run_step("whoami", true, Some(ApprovalLevel::AntigravityFullAccess));
    assert_eq!(
        auto_full.summary.session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert_eq!(
        auto_full.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(
        reply.contains("mode=default skip_permissions=true mcp=mergetray"),
        "{reply}"
    );
    let (_auto_mcp, mcp_reply) = run_step(
        "ask-mcp mcp_mergetray_create_stream_workflow",
        true,
        Some(ApprovalLevel::AntigravityFullAccess),
    );
    assert_eq!(mcp_reply, "Declined");

    // 2. Per-step Full access on a person-started step uses Ordinary + Full access.
    let (manual_full, reply) =
        run_step("whoami", false, Some(ApprovalLevel::AntigravityFullAccess));
    assert_eq!(
        manual_full.summary.session.execution_policy,
        ExecutionPolicy::Ordinary
    );
    assert_eq!(
        manual_full.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(
        reply.contains("mode=default skip_permissions=true mcp=mergetray"),
        "{reply}"
    );

    // 3. Global Settings -> Agents default Full access applies to person-started (Ordinary)
    // steps, but automatic (WorktreeOnly) steps with no step override must NOT silently inherit it.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let (auto_no_inherit, reply) = run_step("whoami", true, None);
    assert_eq!(
        auto_no_inherit.summary.session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert_eq!(
        auto_no_inherit.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityAuto)
    );
    assert!(
        reply.contains("mode=auto skip_permissions=false mcp=mergetray"),
        "{reply}"
    );
    let (inherited_manual, reply) = run_step("whoami", false, None);
    assert_eq!(
        inherited_manual.summary.session.execution_policy,
        ExecutionPolicy::Ordinary
    );
    assert_eq!(
        inherited_manual.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(
        reply.contains("mode=default skip_permissions=true mcp=mergetray"),
        "{reply}"
    );

    // 4. Turning on allow_automatic_full_access lets automatic Antigravity steps with no
    // step override run end-to-end with --dangerously-skip-permissions without prompts,
    // even when the interactive Settings -> Agents default is NOT Full access.
    let _clear_pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityDefault),
            },
        })
        .unwrap();
    let mut settings = h.core.settings().unwrap();
    settings.allow_automatic_full_access = true;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();

    let (opted_in_auto, reply) = run_step("whoami", true, None);
    assert_eq!(
        opted_in_auto.summary.session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert_eq!(
        opted_in_auto.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(
        reply.contains("mode=default skip_permissions=true mcp=mergetray"),
        "{reply}"
    );
    // Running a command step under opted-in automatic Full access completes without prompts.
    let (auto_cmd, cmd_reply) = run_step("ask", true, None);
    assert!(auto_cmd.approvals.is_empty(), "{:?}", auto_cmd.approvals);
    assert_eq!(cmd_reply, "Approved");

    // 5. An explicit step override to Auto/Default still opts out of automatic Full access.
    let (opted_out_auto, reply) = run_step("whoami", true, Some(ApprovalLevel::AntigravityAuto));
    assert_eq!(
        opted_out_auto.summary.session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert!(
        reply.contains("mode=auto skip_permissions=false mcp=mergetray"),
        "{reply}"
    );
    let (opted_out_manual, reply) =
        run_step("whoami", false, Some(ApprovalLevel::AntigravityDefault));
    assert_eq!(
        opted_out_manual.summary.session.execution_policy,
        ExecutionPolicy::Ordinary
    );
    assert!(
        reply.contains("mode=default skip_permissions=false mcp=mergetray"),
        "{reply}"
    );

    // 6. With automatic Full access off, a non-full-access global default (e.g. Plan)
    // does not break automatic WorktreeOnly steps.
    let mut settings = h.core.settings().unwrap();
    settings.allow_automatic_full_access = false;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityPlan),
            },
        })
        .unwrap();
    let (plan_default_auto, reply) = run_step("whoami", true, None);
    assert_eq!(
        plan_default_auto.summary.session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert!(
        reply.contains("mode=auto skip_permissions=false mcp=mergetray"),
        "{reply}"
    );
}

fn with_session_from(mut step: Placed, source: &str) -> Placed {
    if let NodeBody::AgentTask { session_from, .. } = &mut step.node.body {
        *session_from = Some(source.to_owned());
    }
    step
}

#[test]
fn step_session_from_reuses_planning_and_earlier_step_sessions() {
    let h = harness();
    let fixture = h.register_clone("attached-session-from");
    let repo = fixture.repository;
    let graph = line(vec![
        with_session_from(
            agent("build", "reply built", Stage::Build, true, false),
            "planning",
        ),
        agent("review", "reply reviewed", Stage::LocalReview, true, false),
        with_session_from(
            agent("fix", "reply fixed", Stage::LocalReview, false, false),
            "build",
        ),
    ]);
    let id = draft(&h, repo, graph).id;
    approve(&h, id);
    let stream = h.create("Session choice", Some(repo), None);
    attach(&h, stream, id).unwrap();

    // Session A plans via StartPlanning.
    let ActionOutcome::SessionStarted {
        session: planning_session,
        ..
    } = h
        .dispatch(Action::StartPlanning {
            stream_id: stream,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
            prompt: String::new(),
            files: Vec::new(),
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    let _idle = h.wait_for_state(planning_session.id, SessionState::Idle);

    // An unrelated regular chat opened afterwards must not hijack Planning's session.
    let (unrelated_chat, _) = h.start_session(stream, "reply unrelated chat").unwrap();
    let _idle = h.wait_for_state(unrelated_chat.id, SessionState::Idle);
    assert_ne!(unrelated_chat.id, planning_session.id);

    // Build continues Planning's session A, not the unrelated chat.
    let ActionOutcome::SessionStarted {
        session: build_session,
        ..
    } = h
        .dispatch(Action::StartStreamWork {
            stream_id: stream,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
            cols: 80,
            rows: 24,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    assert_eq!(build_session.id, planning_session.id);
    until(&h, stream, "build to reach review", |run| {
        run.cursor.as_deref() == Some("review") && run.state() == State::NeedsYou
    });
    let after_build = run(&h, stream);
    assert_eq!(
        after_build
            .steps
            .iter()
            .find(|step| step.node_id == "build")
            .and_then(|step| step.session_id),
        Some(planning_session.id)
    );

    // Review starts a fresh session C.
    choose(&h, &after_build, start()).unwrap();
    until(&h, stream, "review to reach fix", |run| {
        run.cursor.as_deref() == Some("fix") && run.state() == State::NeedsYou
    });
    let after_review = run(&h, stream);
    let review_session = after_review
        .steps
        .iter()
        .find(|step| step.node_id == "review")
        .and_then(|step| step.session_id)
        .expect("review should record its session");
    assert_ne!(review_session, planning_session.id);

    // Fix continues Build's session (A), not Review's session (C).
    choose(&h, &after_review, start()).unwrap();
    until(&h, stream, "fix to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    let fix_session = finished
        .steps
        .iter()
        .find(|step| step.node_id == "fix")
        .and_then(|step| step.session_id)
        .expect("fix should record its session");
    assert_eq!(fix_session, planning_session.id);
    assert_ne!(fix_session, review_session);
}

#[test]
fn step_session_from_falls_back_when_missing_or_incompatible() {
    let h = harness();
    let fixture = h.register_clone("attached-session-fallback");
    let repo = fixture.repository;
    let graph = line(vec![
        with_session_from(
            agent("build", "reply built", Stage::Build, true, false),
            "planning",
        ),
        with_session_from(
            agent("fix", "reply fixed", Stage::LocalReview, true, true),
            "build",
        ),
    ]);
    let id = draft(&h, repo, graph).id;
    approve(&h, id);
    let stream = h.create("Fallback", Some(repo), None);
    attach(&h, stream, id).unwrap();

    // No planning session exists, so Build falls back to a fresh Ordinary session B.
    let ActionOutcome::SessionStarted {
        session: build_session,
        ..
    } = h
        .dispatch(Action::StartStreamWork {
            stream_id: stream,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            model: None,
            effort: None,
            approval_level: None,
            cols: 80,
            rows: 24,
        })
        .unwrap()
    else {
        panic!("expected SessionStarted");
    };
    until(&h, stream, "fix to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    // Automatic Fix runs with WorktreeOnly, so it cannot reuse Ordinary build_session
    // and must start a fresh WorktreeOnly session instead of failing.
    let fix_session = finished
        .steps
        .iter()
        .find(|step| step.node_id == "fix")
        .and_then(|step| step.session_id)
        .expect("fix should record its session");
    assert_ne!(fix_session, build_session.id);
}

#[test]
fn manual_session_code_change_moves_planning_to_build_and_reuses_build_session() {
    let h = harness();
    let fixture = h.register_clone("attached-manual-build");
    let repo = fixture.repository;
    let graph = line(vec![
        agent("build", "reply built", Stage::Build, true, false),
        agent("review", "reply reviewed", Stage::LocalReview, true, true),
        with_session_from(
            agent("fix", "reply fixed", Stage::LocalReview, false, false),
            "build",
        ),
    ]);
    let id = approved(&h, repo, graph);
    let stream = h.create("Manual build", Some(repo), None);
    attach(&h, stream, id).unwrap();

    // Chatting without changing code keeps the workflow in Planning.
    let (session, _) = h
        .start_session(stream, "reply Thinking through the approach")
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("planning"));
    assert_eq!(
        h.detail(stream).stream_workflow.current,
        Some(Tracked::Planning)
    );

    // The first code edit moves the workflow into Build, records this session on Build,
    // and waits at Build until the person marks it ready for review.
    let _edited = h.follow_up(session.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    pass(&h);

    let at_build = run(&h, stream);
    assert_eq!(at_build.cursor.as_deref(), Some("build"));
    assert_eq!(at_build.state(), State::NeedsYou);
    assert_eq!(at_build.detail(), None);
    let build_step = at_build
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == "build")
        .expect("Build step should be recorded");
    assert_eq!(build_step.visit, at_build.visit);
    assert_eq!(build_step.status, Step::Succeeded);
    assert_eq!(build_step.session_id, Some(session.id));
    assert_ne!(
        h.detail(stream).stream_workflow.current,
        Some(Tracked::Planning)
    );

    // Stopping replaces the choice with a reason. Working in the session again brings it back.
    let _stopped = h
        .dispatch(Action::StopStreamRun {
            run_id: at_build.id,
        })
        .unwrap();
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
    let _edited = h.follow_up(session.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);

    // Readiness exposes Ready for review so the person can advance without hunting in Workflow.
    let ready_action = h
        .detail(stream)
        .summary
        .readiness
        .actions
        .into_iter()
        .find_map(|step| match step.action {
            mergetray_core::readiness::CallToAction::RunAction { name, action }
                if name == "Ready for review" =>
            {
                Some(*action)
            }
            _ => None,
        })
        .expect("Ready for review action should be offered while waiting in manual Build");
    let _advanced = h.dispatch(ready_action).unwrap();

    // Automatic review runs after Ready for review, then reaches Fix.
    until(
        &h,
        stream,
        "automatic review to finish and reach fix",
        |run| run.cursor.as_deref() == Some("fix") && run.state() == State::NeedsYou,
    );

    // Fix is configured with Same session as Build and reuses the manual session.
    let at_fix = run(&h, stream);
    choose(&h, &at_fix, start()).unwrap();
    until(&h, stream, "fix to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    let fix_step = finished
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == "fix")
        .expect("Fix step should be recorded");
    assert_eq!(fix_step.session_id, Some(session.id));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end routine test checks turned-off, explicit per-step Full access, and turned-on global Full access"
)]
fn automatic_routine_uses_antigravity_full_access_only_when_allowed() {
    use mergetray_core::sessions::{ApprovalLevel, ExecutionPolicy, SessionItem, SessionProvider};
    use mergetray_core::settings::AgentPreference;
    use mergetray_core::workflows::{
        EndOutcome, WorkflowEdge, WorkflowNode, WorkflowRunStatus, WorkflowTarget,
    };

    let h = harness();
    h.set_automatic_full_access(false);
    let fixture = h.register_clone("routine-antigravity-approval");
    let repo = fixture.repository;
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();

    let run_routine = |script: &str,
                       step_approval: Option<ApprovalLevel>|
     -> (mergetray_core::queries::SessionDetail, String) {
        let mut definition = h.create_workflow(Some(repo)).definition;
        definition.name = format!("Routine {script}");
        definition.target = WorkflowTarget::NewStream;
        definition.memory_enabled = false;
        definition.nodes = vec![
            WorkflowNode {
                id: "trigger".to_owned(),
                label: "Manual".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Trigger {
                    source: WorkflowTriggerSource::Manual,
                    bindings: Vec::new(),
                },
            },
            WorkflowNode {
                id: "work".to_owned(),
                label: "Work".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::AgentTask {
                    instructions: script.to_owned(),
                    prompt: None,
                    task_definition_id: None,
                    continue_session: Some(false),
                    session_from: None,
                    execution_policy: ExecutionPolicy::WorktreeOnly,
                    approval_level: step_approval,
                    provider: Some(SessionProvider::Antigravity),
                    model: None,
                    effort: None,
                    purpose: None,
                    result_schema: None,
                    outputs: Vec::new(),
                },
            },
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
        definition.edges = vec![
            WorkflowEdge {
                id: "e1".to_owned(),
                from: "trigger".to_owned(),
                port: "next".to_owned(),
                to: "work".to_owned(),
            },
            WorkflowEdge {
                id: "e2".to_owned(),
                from: "work".to_owned(),
                port: "next".to_owned(),
                to: "end".to_owned(),
            },
        ];
        h.edit_current(definition.clone());
        let _run = h
            .dispatch(Action::RunWorkflowNow {
                workflow_id: definition.id,
                request_id: format!("req-{script}-{step_approval:?}"),
            })
            .unwrap();
        wait_until("routine step finishes", || {
            let _pass = h.core.run_workflows();
            let runs = h.core.workflow(definition.id).unwrap().runs;
            if let Some(run) = runs.first() {
                assert_ne!(
                    run.status,
                    WorkflowRunStatus::Failed,
                    "routine failed: {run:?}"
                );
                run.status == WorkflowRunStatus::Succeeded
            } else {
                false
            }
        });
        let session_id = h.core.workflow(definition.id).unwrap().runs[0]
            .steps
            .iter()
            .find(|step| step.node_id == "work")
            .and_then(|step| step.session_id)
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

    // Default off: routine with approval_level: None must NOT inherit interactive Full access.
    let (default_off, reply) = run_routine("whoami", None);
    assert_eq!(
        default_off.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityAuto)
    );
    assert!(
        reply.contains("mode=auto skip_permissions=false"),
        "{reply}"
    );

    // Explicit per-step Full access still works even when the global setting is off.
    let (explicit, reply) = run_routine("whoami", Some(ApprovalLevel::AntigravityFullAccess));
    assert_eq!(
        explicit.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(
        reply.contains("mode=default skip_permissions=true"),
        "{reply}"
    );

    // Opting in allows automatic routine steps with approval_level: None to run end-to-end with Full access.
    let mut settings = h.core.settings().unwrap();
    settings.allow_automatic_full_access = true;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();
    let (opted_in, reply) = run_routine("ask", None);
    assert_eq!(
        opted_in.summary.session.approval_level,
        Some(ApprovalLevel::AntigravityFullAccess)
    );
    assert!(opted_in.approvals.is_empty(), "{:?}", opted_in.approvals);
    assert_eq!(reply, "Approved");
}

#[test]
fn resuming_or_starting_a_session_clears_a_stopped_step_error() {
    let h = harness();
    let fixture = h.register_clone("attached-clear-error-on-resume");
    let repo = fixture.repository;

    // A local review step that finishes without calling report_review_coverage.
    let mut review_node = task_node("review", "reply looks good".to_owned());
    if let NodeBody::AgentTask { purpose, .. } = &mut review_node.body {
        *purpose = Some(mergetray_core::prompts::AgentTaskKind::LocalReview);
    }
    let review_workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "edit feature.txt", Stage::Build, true, true),
            placed(review_node, Stage::LocalReview, true, true),
        ]),
    );

    // 1. Resuming the incomplete review session with a follow-up clears the error.
    let stream = h.create("Resume review follow-up", Some(repo), None);
    attach(&h, stream, review_workflow).unwrap();
    build(&h, stream);
    until(&h, stream, "the incomplete review to stop the run", |run| {
        run.cursor.as_deref() == Some("review") && run.state() == State::NeedsYou
    });
    let stopped = run(&h, stream);
    assert_eq!(
        stopped.detail(),
        Some("The agent finished without reporting review completion.")
    );
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
    let review_session = stopped.steps.last().unwrap().session_id.unwrap();

    let _resumed = h.follow_up(review_session, "reply finished").unwrap();
    let _idle = h.wait_for_state(review_session, SessionState::Idle);
    let after_follow_up = run(&h, stream);
    assert_eq!(after_follow_up.detail(), None);
    assert_eq!(after_follow_up.visit, stopped.visit);
    assert_eq!(
        after_follow_up.steps.last().unwrap().detail.as_deref(),
        Some("The agent finished without reporting review completion.")
    );
    assert_ne!(
        h.detail(stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );

    // 2. Retrying a failed step's session clears the error.
    let failing_workflow = approved(
        &h,
        repo,
        line(vec![agent("build", "fail", Stage::Build, true, true)]),
    );
    let retry_stream = h.create("Retry failed session", Some(repo), None);
    attach(&h, retry_stream, failing_workflow).unwrap();
    build(&h, retry_stream);
    until(&h, retry_stream, "the build step to fail", |run| {
        run.cursor.as_deref() == Some("build") && run.state() == State::NeedsYou
    });
    let failed = run(&h, retry_stream);
    assert!(failed.detail().is_some());
    assert_eq!(
        h.detail(retry_stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
    let failed_session = failed.steps.last().unwrap().session_id.unwrap();
    let _retried = h
        .dispatch(Action::RetrySession {
            approval_level: None,
            session_id: failed_session,
            model: None,
            effort: None,
        })
        .unwrap();
    let _idle = h.wait_for_state(failed_session, SessionState::Idle);
    assert_eq!(run(&h, retry_stream).detail(), None);
    assert_ne!(
        h.detail(retry_stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );

    // 3. Starting a new session manually in the stream clears the error.
    let manual_stream = h.create("Start manual session", Some(repo), None);
    attach(&h, manual_stream, failing_workflow).unwrap();
    build(&h, manual_stream);
    until(&h, manual_stream, "the build step to fail", |run| {
        run.cursor.as_deref() == Some("build") && run.state() == State::NeedsYou
    });
    assert!(run(&h, manual_stream).detail().is_some());
    assert_eq!(
        h.detail(manual_stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
    let (manual_session, _) = h.start_session(manual_stream, "reply manual fix").unwrap();
    let _idle = h.wait_for_state(manual_session.id, SessionState::Idle);
    assert_eq!(run(&h, manual_stream).detail(), None);
    assert_ne!(
        h.detail(manual_stream).summary.readiness.rule,
        RuleId::WorkflowStopped
    );
}

#[test]
fn prepare_pr_step_fails_when_structured_result_is_invalid() {
    let h = harness();
    let fixture = h.register_clone("attached-prepare-pr-invalid");
    let repo = fixture.repository;
    let mut prepare_node = task_node("prepare-pr", "reply not valid json".to_owned());
    if let NodeBody::AgentTask {
        purpose, provider, ..
    } = &mut prepare_node.body
    {
        *purpose = Some(mergetray_core::prompts::AgentTaskKind::PreparePullRequest);
        *provider = Some(mergetray_core::sessions::SessionProvider::Pi);
    }
    let workflow = approved(
        &h,
        repo,
        line(vec![
            placed(prepare_node, Stage::Review, true, true),
            agent("after-prepare", "reply ok", Stage::Review, false, false),
        ]),
    );
    let stream = h.create("Invalid prepare PR", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    pass(&h);
    until(&h, stream, "prepare-pr to fail on invalid JSON", |run| {
        run.cursor.as_deref() == Some("prepare-pr") && run.state() == State::NeedsYou
    });
    let current = run(&h, stream);
    assert_eq!(current.steps.last().unwrap().status, Step::Failed);
    assert!(
        current
            .detail()
            .is_some_and(|detail| detail.contains("Final answer is not JSON")),
        "expected structured result error detail, got {:?}",
        current.detail()
    );
}

#[path = "workflow_attached_loops.rs"]
mod loops;

#[path = "workflow_state_actions.rs"]
mod state_actions;

fn set_attention(h: &Harness, stream_id: StreamId, change: AttentionChange) {
    let _outcome = h
        .dispatch(Action::SetAttention { stream_id, change })
        .unwrap();
}

#[test]
fn closing_a_stream_ends_its_run_and_reopening_picks_up_where_it_was() {
    let h = harness();
    let fixture = h.register_clone("attached-closing");
    let repo = fixture.repository;
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "reply built", Stage::Build, true, false),
            agent("respond", "reply fixed", Stage::PullRequest, true, false),
        ]),
    );
    for change in [AttentionChange::Done, AttentionChange::Cancelled] {
        let stream = h.create("Close mid-flow", Some(repo), None);
        attach(&h, stream, workflow).unwrap();
        build(&h, stream);
        let waiting = run(&h, stream);
        assert_eq!(
            (waiting.cursor.as_deref(), waiting.state()),
            (Some("build"), State::NeedsYou)
        );

        let history = h.core.stream_runs(stream).unwrap().len();
        set_attention(&h, stream, change);
        for _ in 0..2 {
            pass(&h);
        }
        let ended = run(&h, stream);
        assert_eq!(ended.id, waiting.id);
        assert_eq!(ended.state(), State::Finished);
        assert!(ended.finished_at().is_some());
        assert_eq!(ended.detail(), Some("The stream was closed."));
        assert!(h.detail(stream).summary.status.pending_actions.is_empty());

        // Reopening attaches the same workflow again, at the step it was on.
        set_attention(&h, stream, AttentionChange::Active);
        let runs = h.core.stream_runs(stream).unwrap();
        assert_eq!(runs.len(), history + 1, "the ended run stays as history");
        let resumed = &runs[0];
        assert_ne!(resumed.id, waiting.id);
        assert_eq!(resumed.workflow_id, workflow);
        assert_eq!(
            (resumed.cursor.as_deref(), resumed.state()),
            (Some("build"), State::NeedsYou)
        );
        assert_eq!(runs[1].id, waiting.id);
        assert_eq!(runs[1].state(), State::Finished);
    }
}

#[test]
fn starting_up_ends_runs_left_on_closed_streams() {
    let mut h = harness();
    let database = h.worktrees.path().join("attached-stale.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("attached-stale");
    let repo = fixture.repository;
    let workflow = approved(
        &h,
        repo,
        line(vec![agent(
            "build",
            "reply built",
            Stage::Build,
            true,
            false,
        )]),
    );
    let stale = h.create("Closed before the fix", Some(repo), None);
    let open = h.create("Still open", Some(repo), None);
    for stream in [stale, open] {
        attach(&h, stream, workflow).unwrap();
        build(&h, stream);
    }

    // Closed by an older version, which left the run waiting.
    tasks::release(&mut h);
    let conn = rusqlite::Connection::open(&database).unwrap();
    let _rows = conn
        .execute(
            "UPDATE streams SET attention = 'done' WHERE id = ?1",
            [stale.to_string()],
        )
        .unwrap();
    drop(conn);
    tasks::reopen(&mut h, &database);

    let ended = run(&h, stale);
    assert_eq!(ended.state(), State::Finished);
    assert_eq!(ended.detail(), Some("The stream was closed."));
    assert_eq!(run(&h, open).state(), State::NeedsYou);
}

#[test]
fn a_workflow_that_closes_its_own_stream_keeps_its_steps() {
    let h = harness();
    let fixture = h.register_clone("attached-self-closing");
    let repo = fixture.repository;
    let _outcome = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();
    let mark_done = || {
        let body = NodeBody::DirectAction {
            action: mergetray_core::workflows::DirectActionKind::MarkStreamDone,
        };
        placed(plain("close", body), Stage::Build, true, true)
    };
    let closed = |h: &Harness, stream| h.detail(stream).summary.stream.attention == Attention::Done;
    let step = |run: &StreamRun, node: &str| {
        run.steps
            .iter()
            .rev()
            .find(|step| step.node_id == node)
            .map(|step| step.status)
    };

    // Mark done, then the steps after it still run, and the run ends normally.
    let wf = approved(&h, repo, line(vec![mark_done()]));
    let stream = h.create("Marks itself done", Some(repo), None);
    attach(&h, stream, wf).unwrap();
    build(&h, stream);
    until(&h, stream, "mark done to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    assert!(closed(&h, stream));
    assert_eq!(finished.detail(), None);
    assert_eq!(step(&finished, "close"), Some(Step::Succeeded));
    assert_eq!(step(&finished, "end"), Some(Step::Succeeded));
    // A finished workflow isn't attached again when the stream reopens.
    set_attention(&h, stream, AttentionChange::Active);
    assert_eq!(run(&h, stream).id, finished.id);

    // An end step that resolves the stream records itself as succeeded.
    let mut end = done();
    end.node.body = NodeBody::End {
        outcome: EndOutcome::Succeeded,
        resolve_stream: true,
        handoff: None,
    };
    let (mut steps, edges) = line(vec![agent(
        "build",
        "reply built",
        Stage::Build,
        true,
        true,
    )]);
    let _plain_end = steps.pop();
    steps.push(end);
    let wf = approved(&h, repo, (steps, edges));
    let stream = h.create("Resolves at its end", Some(repo), None);
    attach(&h, stream, wf).unwrap();
    build(&h, stream);
    until(&h, stream, "the end step to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    assert!(closed(&h, stream));
    assert_eq!(finished.detail(), None);
    assert_eq!(step(&finished, "end"), Some(Step::Succeeded));
    set_attention(&h, stream, AttentionChange::Active);
    assert_eq!(run(&h, stream).id, finished.id);

    // A step after Mark done that waits for a person ends the run instead:
    // nothing waits on a closed stream. Reopening picks it up there.
    let wf = approved(
        &h,
        repo,
        line(vec![
            mark_done(),
            agent("respond", "reply fixed", Stage::PullRequest, true, false),
        ]),
    );
    let stream = h.create("Marks done, then asks", Some(repo), None);
    attach(&h, stream, wf).unwrap();
    build(&h, stream);
    until(&h, stream, "mark done to finish", |run| {
        run.state() == State::Finished
    });
    let ended = run(&h, stream);
    assert!(closed(&h, stream));
    assert_eq!(ended.detail(), Some("The stream was closed."));
    assert_eq!(step(&ended, "close"), Some(Step::Succeeded));
    assert_eq!(ended.cursor.as_deref(), Some("respond"));
    set_attention(&h, stream, AttentionChange::Active);
    let resumed = run(&h, stream);
    assert_ne!(resumed.id, ended.id);
    assert_eq!(
        (resumed.cursor.as_deref(), resumed.state()),
        (Some("respond"), State::NeedsYou)
    );
}

#[test]
fn an_automatic_step_that_would_wait_after_mark_done_ends_the_run() {
    let h = harness();
    let fixture = h.register_clone("attached-self-closing-waits");
    let repo = fixture.repository;
    let _outcome = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: repo,
            trusted: true,
        })
        .unwrap();
    let mut settings = h.core.settings().unwrap();
    settings.automatic_step_limit = 1;
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();

    // Another stream takes the only automatic slot.
    let busy_wf = approved(
        &h,
        repo,
        line(vec![agent("build", "hang", Stage::Build, true, true)]),
    );
    let busy = h.create("Takes the slot", Some(repo), None);
    attach(&h, busy, busy_wf).unwrap();
    build(&h, busy);
    let _session = working(&h, busy, "build");

    let mark_done = placed(
        plain(
            "close",
            NodeBody::DirectAction {
                action: mergetray_core::workflows::DirectActionKind::MarkStreamDone,
            },
        ),
        Stage::Build,
        true,
        true,
    );
    let wf = approved(
        &h,
        repo,
        line(vec![
            mark_done,
            agent("respond", "reply fixed", Stage::PullRequest, true, true),
        ]),
    );
    let stream = h.create("Marks done, then waits for a slot", Some(repo), None);
    attach(&h, stream, wf).unwrap();
    build(&h, stream);
    until(&h, stream, "the waiting step to end the run", |run| {
        run.state() == State::Finished
    });
    let ended = run(&h, stream);
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
    assert_eq!(ended.detail(), Some("The stream was closed."));
    assert_eq!(ended.cursor.as_deref(), Some("respond"));
    assert!(ended.steps.iter().all(|step| step.node_id != "respond"));
}
