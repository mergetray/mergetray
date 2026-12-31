//! Review loops, facts, and the shipped workflows, for attached workflows.
use super::*;
use mergetray_core::ids::{ReviewCommentId, SessionId};
use mergetray_core::prompts::AgentTaskKind;
use mergetray_core::readiness::CallToAction;
use mergetray_core::review_comments::{
    CommentProgress, CommentSeverity as Severity, CommentSide, CommentStatus,
};
use mergetray_core::sessions::{ApprovalStatus, ExecutionPolicy, SessionProvider};
use mergetray_core::time::Clock as _;
use mergetray_core::workflows::attached::StepAgent;

/// Works until the test answers its question.
const ASK: &str = "ask now";

fn purposeful(id: &str, purpose: AgentTaskKind, stage: Stage, starts: bool, auto: bool) -> Placed {
    let mut step = agent(id, ASK, stage, starts, auto);
    if let NodeBody::AgentTask { purpose: body, .. } = &mut step.node.body {
        *body = Some(purpose);
    }
    step
}

fn check(id: &str, stage: Stage) -> Placed {
    let fact = |id: &str, fact| FactCheck {
        id: id.to_owned(),
        label: id.to_owned(),
        fact,
    };
    let body = NodeBody::Check {
        checks: vec![
            fact("clean", WorkflowFact::ReviewClean),
            fact("findings", WorkflowFact::FindingsOpen),
        ],
    };
    placed(plain(id, body), stage, false, true)
}

fn your_turn(id: &str, task: PersonTask, stage: Stage, starts: bool) -> Placed {
    placed(plain(id, NodeBody::YourTurn { task }), stage, starts, false)
}

/// Build, then review and fix until it's clean, then the person's pull request.
fn review_loop(h: &Harness, repo: RepositoryId, rounds: u32) -> WorkflowId {
    let local = Stage::LocalReview;
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, true),
        purposeful("review", AgentTaskKind::LocalReview, local, true, true),
        check("check", local),
        purposeful("fix", AgentTaskKind::AddressComments, local, false, true),
        your_turn("open-pr", PersonTask::OpenPullRequest, local, false),
        your_turn(
            "respond",
            PersonTask::RespondToPullRequest,
            Stage::PullRequest,
            true,
        ),
        done(),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "review"),
        edge("review", "next", "check"),
        edge("check", "clean", "open-pr"),
        edge("check", "findings", "fix"),
        edge("check", "otherwise", "review"),
        edge("fix", "next", "review"),
        edge("open-pr", "next", "respond"),
        edge("respond", "merged", "end"),
    ];
    let mut definition = draft(h, repo, (steps, edges));
    let limit = LoopLimit {
        max_rounds: rounds,
        stop_without_progress: true,
        on_stop: None,
    };
    definition.attached.as_mut().unwrap().loops = ["findings", "otherwise"]
        .iter()
        .map(|port| {
            let id = format!("check:{port}->");
            let edge = definition.edges.iter().find(|e| e.id.starts_with(&id));
            (edge.unwrap().id.clone(), limit.clone())
        })
        .collect();
    let id = definition.id;
    h.edit_current(definition);
    approve(h, id);
    id
}

struct Loop<'a> {
    h: &'a Harness,
    stream: StreamId,
    path: PathBuf,
}

impl<'a> Loop<'a> {
    /// A built change with three lines to find problems in.
    fn start(h: &'a Harness, repo: RepositoryId, rounds: u32) -> Self {
        Self::with(h, repo, review_loop(h, repo, rounds))
    }

    fn with(h: &'a Harness, repo: RepositoryId, workflow: WorkflowId) -> Self {
        let stream = h.create("Review loop", Some(repo), None);
        let path = PathBuf::from(h.environment(stream).path).join("code.ts");
        attach(h, stream, workflow).unwrap();
        std::fs::write(&path, "one\ntwo\nthree\n").unwrap();
        build(h, stream);
        Self { h, stream, path }
    }

    /// Waits for the node's agent, returning it as an actor.
    fn agent(&self, node: &str) -> SessionId {
        until(self.h, self.stream, &format!("{node} to ask"), |run| {
            assert_ne!(run.state(), State::NeedsYou, "{:?}", run.detail());
            (run.active_state_action() == Some(node) || run.cursor.as_deref() == Some(node))
                && run.state() == State::Running
                && run.steps.last().unwrap().session_id.is_some()
        });
        let session = run(self.h, self.stream)
            .steps
            .last()
            .unwrap()
            .session_id
            .unwrap();
        let _asking = self
            .h
            .wait_for_state(session, SessionState::WaitingForInput);
        session
    }

    fn act(&self, session_id: SessionId, action: Action) -> ActionOutcome {
        self.h
            .core
            .dispatch(Actor::Agent { session_id }, action)
            .unwrap()
    }

    fn find(&self, session: SessionId, line: u32, severity: Severity) -> ReviewCommentId {
        let text = std::fs::read_to_string(&self.path).unwrap();
        let index = usize::try_from(line).unwrap() - 1;
        match self.act(
            session,
            Action::AddReviewFinding {
                stream_id: self.stream,
                path: "code.ts".to_owned(),
                side: CommentSide::New,
                line,
                line_text: text.lines().nth(index).unwrap().to_owned(),
                body: "A problem".to_owned(),
                severity,
            },
        ) {
            ActionOutcome::ReviewCommentsChanged { comment_id, .. } => comment_id,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn update(&self, session: SessionId, comment_id: ReviewCommentId, status: CommentProgress) {
        let reply = Some("Checked it.".to_owned());
        let _updated = self.act(
            session,
            Action::UpdateReviewComment {
                comment_id,
                status,
                reply,
            },
        );
    }

    fn finish_review(&self, session_id: SessionId) {
        let _reported = self.act(
            session_id,
            Action::ReportReviewCoverage {
                session_id,
                paths: vec!["code.ts".to_owned()],
                complete: true,
            },
        );
        self.finish(session_id);
    }

    /// Ends the agent's turn, and waits for its step to end too.
    fn finish(&self, session: SessionId) {
        let visit = run(self.h, self.stream).visit;
        let detail = self.h.session(session);
        let asked = detail
            .approvals
            .iter()
            .find(|approval| approval.status == ApprovalStatus::Pending)
            .unwrap();
        let _answered = self
            .h
            .dispatch(Action::AnswerSessionQuestion {
                approval_id: asked.id,
                answers: BTreeMap::from([("choice".to_owned(), vec!["Simple".to_owned()])]),
            })
            .unwrap();
        wait_until("the step to end", || run(self.h, self.stream).visit > visit);
    }

    fn change(&self, text: &str) {
        std::fs::write(&self.path, text).unwrap();
    }

    fn stopped(&self) -> StreamRun {
        until(self.h, self.stream, "the workflow to ask", |run| {
            run.state() == State::NeedsYou
        });
        for _ in 0..3 {
            pass(self.h);
        }
        run(self.h, self.stream)
    }
}

#[test]
fn a_review_loop_stops_at_its_limit_and_a_person_can_give_it_more() {
    let h = harness();
    let fixture = h.register_clone("loop-limit");
    let work = Loop::start(&h, fixture.repository, 1);
    let first = work.agent("review");
    let found = work.find(first, 1, Severity::Suggestion);
    work.finish_review(first);
    let fixer = work.agent("fix");
    work.change("fixed\ntwo\nthree\n");
    work.update(fixer, found, CommentProgress::Resolved);
    work.finish(fixer);
    let second = work.agent("review");
    work.update(second, found, CommentProgress::Resolved);
    let new = work.find(second, 1, Severity::Blocking);
    work.finish_review(second);

    // Fixing one and finding another is progress. It's the limit that stops it.
    let stopped = work.stopped();
    assert_eq!(stopped.cursor.as_deref(), Some("check"));
    assert_eq!(
        stopped.detail(),
        Some("Stopped after 1 round. 1 finding remains.")
    );
    assert_eq!(visits(&stopped, "fix"), 1);

    // That's as many rounds again, counting the one the person just started.
    choose(&h, &stopped, start()).unwrap();
    let fixer = work.agent("fix");
    work.change("fixed again\ntwo\nthree\n");
    work.update(fixer, new, CommentProgress::Resolved);
    work.finish(fixer);
    let third = work.agent("review");
    work.update(third, found, CommentProgress::Resolved);
    work.update(third, new, CommentProgress::Resolved);
    let _another = work.find(third, 2, Severity::Blocking);
    work.finish_review(third);
    let stopped = work.stopped();
    assert_eq!(
        stopped.detail(),
        Some("Stopped after 1 round. 1 finding remains.")
    );
    assert_eq!(visits(&stopped, "fix"), 2);
}

#[test]
fn a_review_loop_stops_when_a_fixed_finding_comes_back() {
    let h = harness();
    let fixture = h.register_clone("loop-returns");
    let work = Loop::start(&h, fixture.repository, 5);
    let reviewer = work.agent("review");
    let first = work.find(reviewer, 1, Severity::Blocking);
    work.finish_review(reviewer);
    let fixer = work.agent("fix");
    work.change("fixed\ntwo\nthree\n");
    work.update(fixer, first, CommentProgress::Resolved);
    work.finish(fixer);
    let reviewer = work.agent("review");
    work.update(reviewer, first, CommentProgress::Resolved);
    let second = work.find(reviewer, 2, Severity::Blocking);
    work.finish_review(reviewer);
    let fixer = work.agent("fix");
    work.change("broken\nfixed\nthree\n");
    work.update(fixer, second, CommentProgress::Resolved);
    work.finish(fixer);
    // Fixing the second finding undid the first fix.
    let reviewer = work.agent("review");
    work.update(reviewer, second, CommentProgress::Resolved);
    work.update(reviewer, first, CommentProgress::Open);
    work.finish_review(reviewer);

    let stopped = work.stopped();
    assert_eq!(
        stopped.detail(),
        Some("Stopped: a fixed finding came back. 1 finding remains.")
    );
    assert_eq!(visits(&stopped, "fix"), 2);
}

#[test]
fn a_blocking_finding_an_agent_wont_fix_needs_a_person() {
    let h = harness();
    let fixture = h.register_clone("loop-wont-fix");
    let work = Loop::start(&h, fixture.repository, 3);
    let first = work.agent("review");
    let found = work.find(first, 2, Severity::Blocking);
    work.finish_review(first);
    let fixer = work.agent("fix");
    work.update(fixer, found, CommentProgress::WontFix);
    work.finish(fixer);
    let second = work.agent("review");
    work.update(second, found, CommentProgress::WontFix);
    work.finish_review(second);

    let stopped = work.stopped();
    assert_eq!(stopped.cursor.as_deref(), Some("check"));
    assert!(stopped.detail().unwrap().contains("won't fix"));

    // A person's decision counts, so it's clean once they've made it.
    let _decided = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: found,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    choose(&h, &stopped, start()).unwrap();
    until(&h, work.stream, "the pull request", |run| {
        run.cursor.as_deref() == Some("open-pr")
    });
}

#[test]
fn open_nits_start_a_fix_round_and_are_addressed_with_other_findings() {
    let h = harness();
    let fixture = h.register_clone("loop-nits");

    // Open nits aren't a clean review: they start a fix round of their own.
    let nits_only = Loop::start(&h, fixture.repository, 3);
    let reviewer = nits_only.agent("review");
    let tidied = nits_only.find(reviewer, 1, Severity::Nit);
    let declined = nits_only.find(reviewer, 2, Severity::Nit);
    nits_only.finish_review(reviewer);

    let fixer = nits_only.agent("fix");
    let Some(mergetray_core::prompts::AgentTask::AddressComments { comment_ids, .. }) =
        h.session(fixer).summary.session.task
    else {
        panic!("expected an AddressComments task");
    };
    assert_eq!(comment_ids, vec![tidied, declined]);
    nits_only.change("fixed\ntwo\nthree\n");
    nits_only.update(fixer, tidied, CommentProgress::Resolved);
    nits_only.update(fixer, declined, CommentProgress::WontFix);
    nits_only.finish(fixer);

    // An agent may decline a nit; only a declined blocking finding needs a person.
    let second = nits_only.agent("review");
    nits_only.update(second, tidied, CommentProgress::Resolved);
    nits_only.update(second, declined, CommentProgress::WontFix);
    nits_only.finish_review(second);
    until(
        &h,
        nits_only.stream,
        "open-pr after addressing nits",
        |run| run.cursor.as_deref() == Some("open-pr"),
    );
    assert_eq!(visits(&run(&h, nits_only.stream), "fix"), 1);

    // A fix round for other findings includes open nits too.
    let mixed = Loop::start(&h, fixture.repository, 3);
    let reviewer = mixed.agent("review");
    let blocking = mixed.find(reviewer, 1, Severity::Blocking);
    let nit = mixed.find(reviewer, 2, Severity::Nit);
    mixed.finish_review(reviewer);

    let fixer = mixed.agent("fix");
    let detail = h.session(fixer);
    let Some(mergetray_core::prompts::AgentTask::AddressComments {
        snapshot,
        comment_ids,
    }) = detail.summary.session.task
    else {
        panic!(
            "expected AddressComments task, got {:?}",
            detail.summary.session.task
        );
    };
    assert_eq!(comment_ids, vec![blocking, nit]);
    assert!(snapshot.prompt.contains(&nit.to_string()));

    // The fixer can mark and resolve both the blocking finding and the nit.
    let _fixing_nit = mixed.act(
        fixer,
        Action::UpdateReviewComment {
            comment_id: nit,
            status: CommentProgress::Fixing,
            reply: None,
        },
    );
    mixed.change("fixed one\nfixed two\nthree\n");
    mixed.update(fixer, blocking, CommentProgress::Resolved);
    mixed.update(fixer, nit, CommentProgress::Resolved);
    mixed.finish(fixer);

    let second = mixed.agent("review");
    mixed.update(second, blocking, CommentProgress::Resolved);
    mixed.update(second, nit, CommentProgress::Resolved);
    mixed.finish_review(second);
    until(
        &h,
        mixed.stream,
        "open-pr after fixing all findings",
        |run| run.cursor.as_deref() == Some("open-pr"),
    );
}

#[test]
fn a_clean_review_of_no_changes_goes_back_to_build_instead_of_asking_for_a_pull_request() {
    let h = harness();
    let fixture = h.register_clone("loop-no-changes");
    let workflow = review_loop(&h, fixture.repository, 3);
    let stream = h.create("Research only", Some(fixture.repository), None);
    let path = PathBuf::from(h.environment(stream).path).join("code.ts");
    attach(&h, stream, workflow).unwrap();
    // The build writes nothing, and the review finds nothing.
    build(&h, stream);
    let work = Loop {
        h: &h,
        stream,
        path,
    };
    let reviewer = work.agent("review");
    work.finish_review(reviewer);

    let stopped = work.stopped();
    assert_eq!(stopped.cursor.as_deref(), Some("build"));
    assert_eq!(stopped.state(), State::NeedsYou);
    assert_eq!(
        stopped.detail(),
        Some(
            "The build left no changes, so there's no pull request to open. Build again, or mark the stream Done."
        )
    );
    assert_eq!(visits(&stopped, "open-pr"), 0);
}

#[test]
fn an_automatic_step_stops_at_its_time_limit_and_one_a_person_starts_does_not() {
    for automatic in [true, false] {
        let h = harness();
        let fixture = h.register_clone("time-limit");
        let repo = fixture.repository;
        let mut step = agent("build", "hang", Stage::Build, true, automatic);
        step.placement.time_limit_minutes = Some(10);
        let workflow = approved(&h, repo, line(vec![step]));
        let stream = h.create("Time limit", Some(repo), None);
        attach(&h, stream, workflow).unwrap();
        build(&h, stream);
        if !automatic {
            choose(&h, &run(&h, stream), start()).unwrap();
        }
        let session = working(&h, stream, "build");
        h.clock.advance_millis(9 * 60_000);
        pass(&h);
        assert_eq!(run(&h, stream).state(), State::Running);
        h.clock.advance_millis(2 * 60_000);
        pass(&h);
        if automatic {
            let _stopped = h.wait_for_state(session, SessionState::Interrupted);
            let stopped = run(&h, stream);
            assert_eq!(stopped.state(), State::NeedsYou);
            assert!(stopped.detail().unwrap().contains("10 minutes"));
        } else {
            assert_eq!(run(&h, stream).state(), State::Running);
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "exercises PR state-action agent override, default agent fallback, and while_changed handoff"
)]
fn pull_request_problems_are_handed_to_an_agent_then_the_run_waits_again() {
    let h = harness();
    let fixture = h.register_clone("hand-off");
    let repo = fixture.repository;
    let stage = Stage::PullRequest;
    let mut update = your_turn("update", PersonTask::UpdatePullRequest, stage, false);
    update.placement.while_changed = true;
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, true),
        your_turn("respond", PersonTask::RespondToPullRequest, stage, true),
        update,
        done(),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "respond"),
        edge("respond", "merged", "end"),
        edge("update", "next", "respond"),
    ];
    let mut definition = draft(&h, repo, (steps, edges));
    definition.attached.as_mut().unwrap().state_actions =
        vec![mergetray_core::workflows::StateActionRule {
            id: "fix-checks".to_owned(),
            state: RuleId::PrChecksFailing,
            automatic: false,
            then_node: Some("update".to_owned()),
            time_limit_minutes: None,
            node: task_node("fix-checks", "reply fixed".to_owned()),
        }];
    h.edit_current(definition.clone());
    approve(&h, definition.id);
    let workflow = definition.id;
    let stream = h.create("Hand off", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    build(&h, stream);
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(path.join("a.txt"), "a\n").unwrap();
    git(&path, &["add", "."]);
    git(&path, &["commit", "-m", "A"]);
    let pull = h.open_pr(stream, "Hand off").unwrap();
    h.github.update_pull_request(pull.snapshot.number, |pr| {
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
            pull_request_id: pull.id,
        })
        .unwrap();
    until(&h, stream, "your turn", |run| {
        run.cursor.as_deref() == Some("respond")
    });

    // Merging is what finishes it, so it can't be skipped.
    assert!(choose(&h, &run(&h, stream), follow("merged")).is_err());

    let _settings = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: SessionProvider::ClaudeCode,
            },
        })
        .unwrap();

    // With local changes the pull request doesn't have, starting the state
    // action with an explicit agent runs it with Ordinary policy and then
    // waits on `update` (`while_changed`).
    std::fs::write(path.join("a.txt"), "fixed\n").unwrap();
    choose(
        &h,
        &run(&h, stream),
        Choice::StartStateAction {
            rule_id: "fix-checks".to_owned(),
            agent: Some(StepAgent {
                approval_level: None,
                provider: SessionProvider::Codex,
                model: Some("fake-fast".to_owned()),
                effort: None,
            }),
            comment_ids: None,
        },
    )
    .unwrap();
    until(&h, stream, "update step after state action", |run| {
        run.cursor.as_deref() == Some("update") && run.state() == State::NeedsYou
    });
    let first_step = run(&h, stream)
        .steps
        .iter()
        .find(|s| s.node_id == "fix-checks")
        .cloned()
        .expect("fix-checks step recorded");
    let session = h
        .session(first_step.session_id.expect("session recorded"))
        .summary
        .session;
    assert_eq!(session.provider, SessionProvider::Codex);
    assert_eq!(session.execution_policy, ExecutionPolicy::Ordinary);
    assert_eq!(session.model.as_deref(), Some("fake-fast"));

    // Once local changes are gone, `while_changed` returns to waiting on `respond`.
    git(&path, &["checkout", "--", "a.txt"]);
    until(&h, stream, "your turn again", |run| {
        run.cursor.as_deref() == Some("respond")
    });
    assert_eq!(run(&h, stream).state(), State::NeedsYou);

    // Without an override, the state action uses the default agent.
    choose(
        &h,
        &run(&h, stream),
        Choice::StartStateAction {
            rule_id: "fix-checks".to_owned(),
            agent: None,
            comment_ids: None,
        },
    )
    .unwrap();
    until(&h, stream, "second fix-checks step", |run| {
        run.steps
            .iter()
            .filter(|s| s.node_id == "fix-checks" && s.status == Step::Succeeded)
            .count()
            == 2
            && run.state() == State::NeedsYou
    });
    let second_step = run(&h, stream)
        .steps
        .iter()
        .rfind(|s| s.node_id == "fix-checks")
        .cloned()
        .expect("second fix-checks step recorded");
    let session = h
        .session(second_step.session_id.expect("session recorded"))
        .summary
        .session;
    assert_eq!(session.provider, SessionProvider::ClaudeCode);
    assert_eq!(session.execution_policy, ExecutionPolicy::Ordinary);
}

/// Pushing is what the step waits for, so the stream moves on with the action
/// itself, even while GitHub still reports the commit from before the push.
#[test]
fn updating_the_pull_request_leaves_the_update_step_at_once() {
    let h = harness();
    let fixture = h.register_clone("update-step");
    let repo = fixture.repository;
    let stage = Stage::PullRequest;
    let mut update = your_turn("update", PersonTask::UpdatePullRequest, stage, false);
    update.placement.while_changed = true;
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, true),
        your_turn("respond", PersonTask::RespondToPullRequest, stage, true),
        update,
        done(),
    ];
    let edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "respond"),
        edge("respond", "merged", "end"),
        edge("update", "next", "respond"),
    ];
    let mut definition = draft(&h, repo, (steps, edges));
    definition.attached.as_mut().unwrap().state_actions =
        vec![mergetray_core::workflows::StateActionRule {
            id: "fix-checks".to_owned(),
            state: RuleId::PrChecksFailing,
            automatic: false,
            then_node: Some("update".to_owned()),
            time_limit_minutes: None,
            node: task_node("fix-checks", "reply fixed".to_owned()),
        }];
    let workflow = definition.id;
    h.edit_current(definition);
    approve(&h, workflow);
    let stream = h.create("Update step", Some(repo), None);
    let path = PathBuf::from(h.environment(stream).path);
    git(&path, &["commit", "--allow-empty", "-m", "A"]);
    let pull = h.open_pr(stream, "Update step").unwrap();
    let before = git_output(&path, &["rev-parse", "HEAD"]);
    h.github
        .update_pull_request(pull.snapshot.number, |pr| pr.head_sha.clone_from(&before));
    let _report = h.core.sync_pull_requests();
    attach(&h, stream, workflow).unwrap();
    until(&h, stream, "your turn", |run| {
        run.cursor.as_deref() == Some("respond")
    });

    std::fs::write(path.join("a.txt"), "fixed\n").unwrap();
    choose(
        &h,
        &run(&h, stream),
        Choice::Move {
            node_id: "update".to_owned(),
            agent: None,
            start: false,
        },
    )
    .unwrap();
    let offers_update = || {
        h.detail(stream)
            .attached_workflow
            .actions
            .iter()
            .any(|item| item.action == CallToAction::UpdatePullRequest)
    };
    assert!(offers_update());
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrPushNeeded
    );

    let _updated = h
        .dispatch(Action::UpdatePullRequest {
            stream_id: stream,
            title: "Fix".to_owned(),
            body: String::new(),
            reply_comment_ids: Vec::new(),
        })
        .unwrap();

    // No runner pass, no git check since, and GitHub hasn't caught up.
    let shown = h.core.stream_detail_cached(stream).unwrap();
    assert_ne!(shown.summary.readiness.rule, RuleId::PrPushNeeded);
    let detail = h.detail(stream);
    assert_eq!(
        detail.pull_request.as_ref().unwrap().snapshot.head_sha,
        before
    );
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("respond"));
    assert!(!offers_update());
    assert_ne!(detail.summary.readiness.rule, RuleId::PrPushNeeded);

    // A commit made after the push is still something to push.
    git(&path, &["commit", "--allow-empty", "-m", "Later"]);
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrPushNeeded
    );
}

#[test]
fn build_it_in_the_header_is_the_workflows_build_step() {
    let h = harness();
    let fixture = h.register_clone("header-build");
    let repo = fixture.repository;
    let workflow = approved(
        &h,
        repo,
        line(vec![
            agent("build", "hang", Stage::Build, true, true),
            agent("review", "reply ok", Stage::LocalReview, true, false),
        ]),
    );
    let stream = h.create("Header", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    let build_it = |model: Option<&str>| Action::StartStreamWork {
        approval_level: None,
        stream_id: stream,
        provider: SessionProvider::Codex,
        rows: 0,
        cols: 0,
        model: model.map(str::to_owned),
        effort: None,
    };
    let ActionOutcome::SessionStarted { session, .. } =
        h.dispatch(build_it(Some("fake-fast"))).unwrap()
    else {
        panic!("Expected a building session");
    };
    for _ in 0..3 {
        pass(&h);
    }
    let building = run(&h, stream);
    assert_eq!(
        (building.cursor.as_deref(), building.state()),
        (Some("build"), State::Running)
    );
    assert_eq!(building.steps.last().unwrap().session_id, Some(session.id));
    assert_eq!(visits(&building, "build"), 1, "only one agent builds it");
    // A person started it, so it's the agent they chose, with its usual access.
    assert_eq!(session.model.as_deref(), Some("fake-fast"));
    assert_eq!(session.execution_policy, ExecutionPolicy::Ordinary);
    assert_eq!(
        h.detail(stream).stream_workflow.instance.unwrap().stage,
        Tracked::Implement
    );
}

#[test]
fn repositories_without_a_github_remote_are_never_offered_pull_request_steps() {
    let h = harness();
    let dir = make_repo(None, false);
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&dir),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    let repo = repository.id;
    for (task, offered, stage) in [
        (PersonTask::OpenPullRequest, "Create PR", Stage::LocalReview),
        (
            PersonTask::UpdatePullRequest,
            "Update PR",
            Stage::PullRequest,
        ),
    ] {
        let workflow = approved(
            &h,
            repo,
            line(vec![
                your_turn("pr-step", task, stage, true),
                // The Pull request stage starts at the step itself when it's there.
                agent(
                    "respond",
                    "reply ok",
                    Stage::PullRequest,
                    stage == Stage::LocalReview,
                    false,
                ),
            ]),
        );
        let stream = h.create("Local work", Some(repo), None);
        attach(&h, stream, workflow).unwrap();
        let at_planning = run(&h, stream);
        choose(
            &h,
            &at_planning,
            Choice::Move {
                node_id: "pr-step".to_owned(),
                agent: None,
                start: false,
            },
        )
        .unwrap();
        assert_eq!(
            run(&h, stream).cursor.as_deref(),
            Some("pr-step"),
            "{offered}"
        );
        let actions = h.detail(stream).attached_workflow.actions;
        assert!(
            actions.iter().all(|item| !matches!(
                item.action,
                CallToAction::PreparePullRequest | CallToAction::UpdatePullRequest
            ) && !item.id.starts_with("flow:pr-step")),
            "{offered}: {actions:?}"
        );
    }
}

#[test]
fn create_pr_leaves_the_header_as_soon_as_the_pull_request_opens() {
    let h = harness();
    let fixture = h.register_clone("header-create-pr");
    let repo = fixture.repository;
    let workflow = approved(
        &h,
        repo,
        line(vec![
            your_turn(
                "open-pr",
                PersonTask::OpenPullRequest,
                Stage::LocalReview,
                true,
            ),
            agent("respond", "reply ok", Stage::PullRequest, true, false),
        ]),
    );
    let stream = h.create("Create PR", Some(repo), None);
    attach(&h, stream, workflow).unwrap();
    let at_planning = run(&h, stream);
    choose(
        &h,
        &at_planning,
        Choice::Move {
            node_id: "open-pr".to_owned(),
            agent: None,
            start: false,
        },
    )
    .unwrap();
    let offers_create_pr = || {
        h.detail(stream)
            .attached_workflow
            .actions
            .iter()
            .any(|item| matches!(item.action, CallToAction::PreparePullRequest))
    };
    assert!(
        offers_create_pr(),
        "the step offers Create PR before the PR opens"
    );

    let path = h.environment(stream).path;
    std::fs::write(Path::new(&path).join("change.txt"), "change\n").unwrap();
    git(Path::new(&path), &["add", "change.txt"]);
    git(Path::new(&path), &["commit", "-m", "Change"]);
    let _pull = h.open_pr(stream, "Create PR").unwrap();

    // The run is still at the step until the runner's next pass, but the
    // pull request is open, so there's nothing to create.
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("open-pr"));
    assert!(!offers_create_pr());
}

/// The shipped Semi-automatic graph, with each agent's prompt scripted for the
/// fake agent. Its steps, purposes, loops and automatic flags are the seed's.
fn scripted_semi_automatic(h: &Harness, repo: RepositoryId, stream: StreamId) -> WorkflowId {
    let choices = h.detail(stream).attached_workflow.choices;
    let shipped = choices.iter().find(|c| c.name == "Semi-automatic").unwrap();
    let shipped = h.core.workflow(shipped.workflow_id).unwrap().workflow;
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.target = shipped.definition.target;
    definition.attached = shipped.definition.attached;
    definition.edges = shipped.definition.edges;
    definition.nodes = shipped.definition.nodes;
    for node in &mut definition.nodes {
        if let NodeBody::AgentTask {
            instructions,
            purpose,
            ..
        } = &mut node.body
            && *purpose != Some(AgentTaskKind::PreparePullRequest)
        {
            ASK.clone_into(instructions);
        }
    }
    if let Some(attached) = &mut definition.attached {
        for rule in &mut attached.state_actions {
            if let NodeBody::AgentTask {
                instructions,
                prompt,
                ..
            } = &mut rule.node.body
            {
                ASK.clone_into(instructions);
                *prompt = None;
            }
        }
    }
    let id = definition.id;
    h.edit_current(definition);
    approve(h, id);
    id
}

#[test]
fn semi_automatic_builds_reviews_and_fixes_until_the_pull_request_is_yours() {
    let h = harness();
    let fixture = h.register_clone("semi-automatic");
    let repo = fixture.repository;
    let stream = h.create("Semi-automatic", Some(repo), None);
    let path = PathBuf::from(h.environment(stream).path).join("code.ts");
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path,
    };

    // One person's click starts it. Everything until the pull request runs
    // on its own.
    build(&h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let first = work.agent("review");
    let found = work.find(first, 2, Severity::Blocking);
    work.finish_review(first);
    let fixer = work.agent("fix");
    let task = serde_json::to_value(h.session(fixer).summary.session.task.unwrap()).unwrap();
    assert_eq!(task["commentIds"], serde_json::json!([found]));
    work.change("one\nfixed\nthree\n");
    work.update(fixer, found, CommentProgress::Resolved);
    work.finish(fixer);
    let second = work.agent("review");
    work.update(second, found, CommentProgress::Resolved);
    work.finish_review(second);

    let stopped = work.stopped();
    assert_eq!(
        stopped.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        stopped.detail()
    );
    let order: Vec<_> = stopped
        .steps
        .iter()
        .map(|step| step.node_id.as_str())
        .filter(|node| *node != "planning")
        .collect();
    assert_eq!(
        order,
        [
            "build",
            "review",
            "check",
            "fix",
            "review",
            "check",
            "prepare-pr"
        ]
    );
    assert_eq!(fixer, builder);
    assert_ne!(first, builder);
    assert_eq!(second, first);
    for step in &stopped.steps {
        let Some(session) = step.session_id else {
            continue;
        };
        assert!(step.automatic, "{} was started by a person", step.node_id);
        assert_eq!(
            h.session(session).summary.session.execution_policy,
            ExecutionPolicy::WorktreeOnly,
            "{}",
            step.node_id
        );
    }
    let preparer = stopped
        .steps
        .iter()
        .find(|step| step.node_id == "prepare-pr")
        .and_then(|step| step.session_id)
        .unwrap();
    assert_ne!(preparer, builder);
    assert_ne!(preparer, first);

    // Codex ran its own checks, so there's nothing to remind about.
    assert_eq!(stopped.unchecked_fixes, None);
    let view = h.detail(stream).attached_workflow.run.unwrap();
    assert_eq!(view.detail(), None);
}

/// The shipped Semi-automatic workflow, with its fix steps on `provider`
/// waiting for `gate`. Every other agent step is Codex, and asks.
fn semi_automatic_fixing_with(
    h: &Harness,
    repo: RepositoryId,
    stream: StreamId,
    provider: SessionProvider,
    gate: &Path,
) -> WorkflowId {
    let id = scripted_semi_automatic(h, repo, stream);
    let mut definition = h.core.workflow(id).unwrap().workflow.definition;
    for node in &mut definition.nodes {
        if let NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::AddressComments),
            provider: slot,
            instructions,
            ..
        } = &mut node.body
        {
            *slot = Some(provider);
            *instructions = format!("wait {}", gate.display());
        }
    }
    h.edit_current(definition);
    approve(h, id);
    id
}

/// A computer without the command sandbox, where automatic Claude Code and
/// Pi steps can't run commands.
fn shell_free_harness() -> Harness {
    harness_with_tools(|tools| tools.sandbox_exec = None)
}

/// Waits for the automatic fix at `node` on a shell-free agent to start
/// working, returning it.
fn shell_free_fixer(work: &Loop, node: &str) -> SessionId {
    until(work.h, work.stream, &format!("{node} to start"), |run| {
        assert_ne!(run.state(), State::NeedsYou, "{:?}", run.detail());
        run.cursor.as_deref() == Some(node)
            && run.state() == State::Running
            && run.steps.last().unwrap().session_id.is_some()
    });
    let fixer = run(work.h, work.stream)
        .steps
        .last()
        .unwrap()
        .session_id
        .unwrap();
    let _working = work.h.wait_for_state(fixer, SessionState::Working);
    fixer
}

/// Waits for the automatic fix at `node` on a shell-free agent, makes its
/// change and resolves the finding as that agent, and lets it end its turn.
fn shell_free_fix(work: &Loop, gate: &Path, node: &str, text: &str, found: ReviewCommentId) {
    let fixer = shell_free_fixer(work, node);
    work.change(text);
    work.update(fixer, found, CommentProgress::Resolved);
    open_gate(gate);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "walks the full local-fix and PR-fix loop across both shell-free providers"
)]
fn shell_free_automatic_fixes_continue_and_remind_at_the_pull_request() {
    let h = shell_free_harness();
    let fixture = h.register_clone("shell-free-fix");
    let repo = fixture.repository;
    for provider in [SessionProvider::ClaudeCode, SessionProvider::Pi] {
        let stream = h.create(provider.name(), Some(repo), None);
        let path = PathBuf::from(h.environment(stream).path);
        let gate = h.worktrees.path().join(format!("{provider:?}-gate"));
        let workflow = semi_automatic_fixing_with(&h, repo, stream, provider, &gate);
        attach(&h, stream, workflow).unwrap();
        let work = Loop {
            h: &h,
            stream,
            path: path.join("code.ts"),
        };
        build(&h, stream);
        let builder = work.agent("build");
        work.change("one\ntwo\nthree\n");
        work.finish(builder);
        let first = work.agent("review");
        let found = work.find(first, 2, Severity::Blocking);
        work.finish_review(first);

        // The fix goes straight on to the re-review, without stopping.
        shell_free_fix(&work, &gate, "fix", "one\nfixed\nthree\n", found);
        let second = work.agent("review");
        // Its turn is over, so the next fix can wait at the gate again.
        std::fs::remove_file(&gate).unwrap();
        let fixed = run(&h, stream);
        let fix = fixed
            .steps
            .iter()
            .find(|step| step.node_id == "fix")
            .unwrap();
        assert_eq!(fix.status, Step::Succeeded);
        assert_eq!(fixed.unchecked_fixes, Some(provider));
        work.update(second, found, CommentProgress::Resolved);
        work.finish_review(second);

        // The pull request is where it reminds the person, once.
        let stopped = work.stopped();
        assert_eq!(
            stopped.cursor.as_deref(),
            Some("open-pr"),
            "{:?}",
            stopped.detail()
        );
        assert_eq!(stopped.detail(), None, "a reminder isn't a stop");
        let view = h.detail(stream).attached_workflow.run.unwrap();
        assert_eq!(
            view.detail(),
            Some(
                format!(
                    "MergeTray didn't see checks pass on automatic {} fixes. Run your repository checks before opening the pull request.",
                    provider.name()
                )
                .as_str()
            )
        );

        // Opening it is the person's checkpoint, so the reminder goes.
        git(&path, &["add", "."]);
        git(&path, &["commit", "-m", "Fixed"]);
        let _pull = h.open_pr(stream, provider.name()).unwrap();
        until(&h, stream, "the pull request stage", |run| {
            run.cursor.as_deref() == Some("respond")
        });
        assert_eq!(run(&h, stream).unchecked_fixes, None);

        // A pull request round's fixes are just as unchecked, so updating
        // the pull request reminds the person too.
        choose(
            &h,
            &run(&h, stream),
            Choice::StartStateAction {
                rule_id: "pr-failing-checks".to_owned(),
                agent: None,
                comment_ids: None,
            },
        )
        .unwrap();
        let address = work.agent("pr-failing-checks");
        work.finish(address);
        let pr_review = work.agent("pr-review");
        let again = work.find(pr_review, 3, Severity::Blocking);
        // A re-review verifies every earlier finding before it completes.
        work.update(pr_review, found, CommentProgress::Resolved);
        work.finish_review(pr_review);
        shell_free_fix(&work, &gate, "pr-fix", "one\nfixed\nfixed too\n", again);
        let pr_review = work.agent("pr-review");
        assert_eq!(run(&h, stream).unchecked_fixes, Some(provider));
        work.update(pr_review, found, CommentProgress::Resolved);
        work.update(pr_review, again, CommentProgress::Resolved);
        work.finish_review(pr_review);
        until(&h, stream, "the update", |run| {
            run.cursor.as_deref() == Some("update-pr") && run.state() == State::NeedsYou
        });
        let waiting = run(&h, stream);
        assert_eq!(waiting.detail(), None, "a reminder isn't a stop");
        let view = h.detail(stream).attached_workflow.run.unwrap();
        assert_eq!(
            view.detail(),
            Some(
                format!(
                    "MergeTray didn't see checks pass on automatic {} fixes. Run your repository checks before updating the pull request.",
                    provider.name()
                )
                .as_str()
            )
        );

        // Pushing them is the person's checkpoint, so the reminder goes.
        let branch = h.environment(stream).branch;
        git(&path, &["add", "."]);
        git(&path, &["commit", "-m", "Fixed too"]);
        git(&path, &["push", "--quiet", "origin", &branch]);
        until(&h, stream, "the pull request stage again", |run| {
            run.cursor.as_deref() == Some("respond")
        });
        assert_eq!(run(&h, stream).unchecked_fixes, None);
    }
}

#[test]
fn sandboxed_automatic_fixes_remind_unless_their_checks_passed() {
    for provider in [SessionProvider::ClaudeCode, SessionProvider::Pi] {
        // Only whether the sandbox exists matters here: the fake agents run
        // their scripted commands themselves.
        let h = harness_with_tools(|tools| {
            tools.sandbox_exec = Some("/usr/bin/sandbox-exec".into());
        });
        let fixture = h.register_clone("sandboxed-fix");
        let repo = fixture.repository;
        let check = h.worktrees.path().join("check.sh");
        mergetray_core::test_support::write_executable(&check, "#!/bin/sh\nexit 0\n").unwrap();
        let ran = format!("run {}", check.display());
        // It could run commands, but that alone doesn't mean it did.
        for (script, unchecked) in [("reply done", Some(provider)), (ran.as_str(), None)] {
            let name = format!("{provider:?}-{}", unchecked.is_none());
            let stream = h.create(&name, Some(repo), None);
            let path = PathBuf::from(h.environment(stream).path);
            let gate = h.worktrees.path().join(format!("{name}-gate"));
            let workflow = semi_automatic_fixing_with(&h, repo, stream, provider, &gate);
            attach(&h, stream, workflow).unwrap();
            let work = Loop {
                h: &h,
                stream,
                path: path.join("code.ts"),
            };
            build(&h, stream);
            let builder = work.agent("build");
            work.change("one\ntwo\nthree\n");
            work.finish(builder);
            let first = work.agent("review");
            let found = work.find(first, 2, Severity::Blocking);
            work.finish_review(first);
            let agent = shell_free_fixer(&work, "fix");
            work.change("one\nfixed\nthree\n");
            work.update(agent, found, CommentProgress::Resolved);
            open_gate_to(&gate, script);
            let _second = work.agent("review");
            let fixed = run(&h, stream);
            let fix = fixed
                .steps
                .iter()
                .find(|step| step.node_id == "fix")
                .unwrap();
            assert_eq!(fix.status, Step::Succeeded);
            assert_eq!(fixed.unchecked_fixes, unchecked, "{name}");
        }
    }
}

#[test]
fn switching_workflows_keeps_the_reminder_about_unchecked_fixes() {
    let h = shell_free_harness();
    let fixture = h.register_clone("shell-free-switch");
    let repo = fixture.repository;
    let stream = h.create("Take over", Some(repo), None);
    let path = PathBuf::from(h.environment(stream).path).join("code.ts");
    let gate = h.worktrees.path().join("switch-gate");
    let provider = SessionProvider::ClaudeCode;
    let workflow = semi_automatic_fixing_with(&h, repo, stream, provider, &gate);
    attach(&h, stream, workflow).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path,
    };
    build(&h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let first = work.agent("review");
    let found = work.find(first, 2, Severity::Blocking);
    work.finish_review(first);

    // The person takes over while the fix is still working, so the switch
    // happens as soon as it ends.
    let fixer = shell_free_fixer(&work, "fix");
    let choices = h.detail(stream).attached_workflow.choices;
    let manual = choices.iter().find(|c| c.name == "Manual").unwrap();
    attach(&h, stream, manual.workflow_id).unwrap();
    work.change("one\nfixed\nthree\n");
    work.update(fixer, found, CommentProgress::Resolved);
    open_gate(&gate);
    until(&h, stream, "the switch", |run| {
        run.definition.name == "Manual"
    });
    assert_eq!(run(&h, stream).unchecked_fixes, Some(provider));
}

#[test]
fn a_review_loop_that_stops_after_shell_free_fixes_reminds_about_checks() {
    let h = shell_free_harness();
    let fixture = h.register_clone("shell-free-stop");
    let repo = fixture.repository;
    let gate = h.worktrees.path().join("stop-gate");
    let workflow = review_loop(&h, repo, 1);
    let mut definition = h.core.workflow(workflow).unwrap().workflow.definition;
    for node in &mut definition.nodes {
        if let NodeBody::AgentTask {
            purpose: Some(AgentTaskKind::AddressComments),
            provider,
            instructions,
            ..
        } = &mut node.body
        {
            *provider = Some(SessionProvider::ClaudeCode);
            *instructions = format!("wait {}", gate.display());
        }
    }
    h.edit_current(definition);
    approve(&h, workflow);
    let work = Loop::with(&h, repo, workflow);
    let first = work.agent("review");
    let found = work.find(first, 2, Severity::Suggestion);
    work.finish_review(first);
    shell_free_fix(&work, &gate, "fix", "one\nfixed\nthree\n", found);
    let second = work.agent("review");
    work.update(second, found, CommentProgress::Resolved);
    let _new = work.find(second, 1, Severity::Blocking);
    work.finish_review(second);

    let stopped = work.stopped();
    assert_eq!(stopped.cursor.as_deref(), Some("check"));
    assert_eq!(
        stopped.detail(),
        Some(
            "Stopped after 1 round. 1 finding remains. MergeTray didn't see checks pass on automatic Claude Code fixes. Run your repository checks before you continue."
        )
    );
}

#[test]
fn new_streams_get_the_repositorys_default_and_only_a_person_changes_it() {
    let h = harness();
    let fixture = h.register_clone("defaults");
    let repo = fixture.repository;
    let names = |stream| {
        let view = h.detail(stream).attached_workflow;
        view.run.map(|run| run.definition.name)
    };
    let manual = h.create("Manual", Some(repo), None);
    assert_eq!(names(manual).as_deref(), Some("Manual"));

    let choices = h.detail(manual).attached_workflow.choices;
    let semi = choices.iter().find(|c| c.name == "Semi-automatic").unwrap();
    let set = || Action::SetRepositoryWorkflow {
        repository_id: repo,
        workflow_id: semi.workflow_id,
        kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
    };
    let (session, _) = h.start_session(manual, "reply hello").unwrap();
    let agent = Actor::Agent {
        session_id: session.id,
    };
    for actor in [agent, Actor::Automation] {
        assert!(h.core.dispatch(actor, set()).is_err());
    }
    let _set = h.dispatch(set()).unwrap();
    let log = h.log("set_repository_workflow");
    let saved = log
        .iter()
        .find(|record| record.status == ActionStatus::Succeeded)
        .unwrap();
    assert_eq!(saved.repository_id, Some(repo));
    assert_eq!(
        h.detail(manual).attached_workflow.default_workflow,
        semi.workflow_id
    );
    let later = h.create("Later", Some(repo), None);
    assert_eq!(names(later).as_deref(), Some("Semi-automatic"));
    // Nothing that already exists becomes more automatic.
    assert_eq!(names(manual).as_deref(), Some("Manual"));

    // An unused stream can still be discarded with its workflow attached.
    let _discarded = h
        .dispatch(Action::DiscardStream { stream_id: later })
        .unwrap();
}

#[test]
fn choosing_a_repository_before_work_starts_uses_that_repositorys_default() {
    let h = harness();
    let first = h.register_clone("first").repository;
    let second = h.register_clone("second").repository;
    let third = h.register_clone("third").repository;
    let active_name = |stream| {
        let view = h.detail(stream).attached_workflow;
        view.run
            .filter(|run| !matches!(run.state(), State::Finished | State::Replaced))
            .map(|run| run.definition.name)
    };
    let probe = h.create("Probe", Some(first), None);
    let semi = h
        .detail(probe)
        .attached_workflow
        .choices
        .into_iter()
        .find(|c| c.name == "Semi-automatic")
        .unwrap()
        .workflow_id;
    let _set = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: second,
            workflow_id: semi,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let move_to = |stream, repository_id| {
        h.dispatch(Action::MoveStream {
            stream_id: stream,
            repository_id,
        })
        .unwrap()
    };

    // A stream made without a repository gets one when it's chosen.
    let unplaced = h.create("Unplaced", None, None);
    assert_eq!(active_name(unplaced), None);
    let _moved = move_to(unplaced, Some(second));
    assert_eq!(active_name(unplaced).as_deref(), Some("Semi-automatic"));

    // The wrong repository's default gives way to the right one's, both ways.
    let wrong = h.create("Wrong repository", Some(first), None);
    assert_eq!(active_name(wrong).as_deref(), Some("Manual"));
    let _moved = move_to(wrong, Some(second));
    assert_eq!(active_name(wrong).as_deref(), Some("Semi-automatic"));
    let _moved = move_to(wrong, Some(first));
    assert_eq!(active_name(wrong).as_deref(), Some("Manual"));
    let runs = h.core.stream_runs(wrong).unwrap();
    let ended = |run: &&StreamRun| matches!(run.state(), State::Finished | State::Replaced);
    assert_eq!(runs.iter().filter(|run| !ended(run)).count(), 1);

    // Moving to No repository clears an untouched repository default, so picking
    // another repository afterward gives that repository's default.
    let via_none = h.create("Via no repo", Some(second), None);
    assert_eq!(active_name(via_none).as_deref(), Some("Semi-automatic"));
    let _moved = move_to(via_none, None);
    assert_eq!(active_name(via_none), None);
    let _moved = move_to(via_none, Some(first));
    assert_eq!(active_name(via_none).as_deref(), Some("Manual"));

    // A global workflow a person chose stays, even when moving to another
    // repository or to No repository.
    let chosen = h.create("Chosen", Some(first), None);
    attach(&h, chosen, semi).unwrap();
    let _moved = move_to(chosen, Some(third));
    assert_eq!(active_name(chosen).as_deref(), Some("Semi-automatic"));
    let _moved = move_to(chosen, None);
    assert_eq!(active_name(chosen).as_deref(), Some("Semi-automatic"));

    // A repository-scoped workflow is cleared when moving to No repository and
    // replaced by the destination's default when moving to another repository.
    let scoped_def = draft(
        &h,
        first,
        (
            vec![
                planning(),
                agent("build", "reply built", Stage::Build, true, false),
                done(),
            ],
            vec![
                edge("planning", "build", "build"),
                edge("build", "next", "end"),
            ],
        ),
    );
    let scoped = scoped_def.id;
    approve(&h, scoped);

    let scoped_to_none = h.create("Scoped to none", Some(first), None);
    attach(&h, scoped_to_none, scoped).unwrap();
    assert_eq!(
        active_name(scoped_to_none).as_deref(),
        Some(scoped_def.name.as_str())
    );
    let _moved = move_to(scoped_to_none, None);
    assert_eq!(active_name(scoped_to_none), None);

    let scoped_to_second = h.create("Scoped to second", Some(first), None);
    attach(&h, scoped_to_second, scoped).unwrap();
    let _moved = move_to(scoped_to_second, Some(second));
    assert_eq!(
        active_name(scoped_to_second).as_deref(),
        Some("Semi-automatic")
    );

    let log = h.log("move_stream");
    assert!(
        log.iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );
}

#[test]
fn a_move_tells_a_persons_choice_from_an_inherited_default_and_keeps_a_stop() {
    let h = harness();
    let first = h.register_clone("first").repository;
    let second = h.register_clone("second").repository;
    let probe = h.create("Probe", Some(first), None);
    let choices = h.detail(probe).attached_workflow.choices;
    let id_of = |name: &str| choices.iter().find(|c| c.name == name).unwrap().workflow_id;
    let (manual, semi) = (id_of("Manual"), id_of("Semi-automatic"));
    let set_default = |repository_id, workflow_id| {
        let _set = h
            .dispatch(Action::SetRepositoryWorkflow {
                repository_id,
                workflow_id,
                kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
            })
            .unwrap();
    };
    let move_to = |stream, repository_id| {
        let _moved = h
            .dispatch(Action::MoveStream {
                stream_id: stream,
                repository_id,
            })
            .unwrap();
    };
    let active = |stream| {
        h.core
            .stream_runs(stream)
            .unwrap()
            .into_iter()
            .find(|run| !matches!(run.state(), State::Finished | State::Replaced))
    };
    let active_name = |stream| active(stream).map(|run| run.definition.name);

    // A person's choice stays, even after it becomes the repository's default.
    let chosen = h.create("Chosen", Some(first), None);
    attach(&h, chosen, semi).unwrap();
    // Older versions didn't save whether a person picked the workflow.
    let mut legacy = serde_json::to_value(active(chosen).unwrap()).unwrap();
    let _origin = legacy.as_object_mut().unwrap().remove("origin");
    let legacy: StreamRun = serde_json::from_value(legacy).unwrap();
    assert_ne!(legacy.origin, active(probe).unwrap().origin);
    set_default(first, semi);
    move_to(chosen, Some(second));
    assert_eq!(active_name(chosen).as_deref(), Some("Semi-automatic"));

    // An inherited default still follows the move after its repository's
    // default changes.
    let inherited = h.create("Inherited", Some(first), None);
    assert_eq!(active_name(inherited).as_deref(), Some("Semi-automatic"));
    set_default(first, manual);
    set_default(second, manual);
    move_to(inherited, Some(second));
    assert_eq!(active_name(inherited).as_deref(), Some("Manual"));

    // A stopped run stays stopped through every move.
    set_default(second, semi);
    let stopped = h.create("Stopped", Some(first), None);
    let run = active(stopped).unwrap();
    let _stopped = h
        .dispatch(Action::StopStreamRun { run_id: run.id })
        .unwrap();
    move_to(stopped, None);
    assert!(active(stopped).is_some_and(|run| run.held()));
    move_to(stopped, Some(second));
    let run = active(stopped).unwrap();
    assert_eq!(run.definition.name, "Semi-automatic");
    assert!(run.held());
}

#[test]
fn moving_cannot_discard_a_queued_start() {
    let h = harness();
    let first = h.register_clone("first").repository;
    let stream = h.create("Queued", Some(first), None);
    let pending = run(&h, stream);
    choose(
        &h,
        &pending,
        Choice::StartStateAction {
            rule_id: "pr-failing-checks".to_owned(),
            agent: Some(StepAgent::default()),
            comment_ids: None,
        },
    )
    .unwrap();
    assert!(
        h.dispatch(Action::MoveStream {
            stream_id: stream,
            repository_id: None
        })
        .is_err()
    );
    assert_eq!(run(&h, stream).id, pending.id);
}

#[test]
fn moving_requires_a_compatible_starting_step() {
    let h = harness();
    let first = h.register_clone("first").repository;
    let second = h.register_clone("second").repository;
    let build_only = approved(
        &h,
        second,
        line(vec![agent(
            "build",
            "reply built",
            Stage::Build,
            true,
            false,
        )]),
    );
    let _set = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: second,
            workflow_id: build_only,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let id = h.create("Review", Some(first), None);
    choose(
        &h,
        &run(&h, id),
        Choice::Move {
            node_id: "review".to_owned(),
            agent: None,
            start: false,
        },
    )
    .unwrap();
    let error = h
        .dispatch(Action::MoveStream {
            stream_id: id,
            repository_id: Some(second),
        })
        .unwrap_err();
    assert!(error.to_string().contains("has no"), "{error}");
    assert_eq!(h.detail(id).summary.stream.repository_id, Some(first));

    // Linking an issue from there still links; only the move is left out.
    let issue = IssueRef {
        repo: RepoRef::new("acme", "second").unwrap(),
        number: 7,
    };
    h.github.add_issue(&issue, "Elsewhere");
    let before = run(&h, id);
    let _linked = h
        .dispatch(Action::LinkSource {
            stream_id: id,
            source: SourceInput::GithubIssue { issue },
        })
        .unwrap();
    let detail = h.detail(id);
    assert_eq!(detail.links.len(), 1);
    assert_eq!(detail.summary.stream.repository_id, Some(first));
    assert_eq!(run(&h, id).id, before.id);
}

fn pr_check_loop(h: &Harness, repo: RepositoryId) -> WorkflowId {
    // As in the app. It's how a pull request ends Planning without Build it.
    let stage = Stage::PullRequest;
    let fact = |id: &str, fact| FactCheck {
        id: id.to_owned(),
        label: id.to_owned(),
        fact,
    };
    // Listed the other way round from their priority.
    let body = NodeBody::Check {
        checks: vec![
            fact("comments", WorkflowFact::CommentsOpen),
            fact("checks", WorkflowFact::ChecksFailing),
            fact("conflicts", WorkflowFact::Conflicts),
        ],
    };
    let wait = |id: &str| agent(id, "reply ok", stage, false, false);
    let steps = vec![
        planning(),
        agent("build", "reply built", Stage::Build, true, true),
        placed(plain("which", body), stage, true, true),
        wait("comments"),
        agent("checks", ASK, stage, false, true),
        wait("conflicts"),
        wait("nothing"),
        done(),
    ];
    let mut edges = vec![
        edge("planning", "build", "build"),
        edge("build", "next", "which"),
        edge("which", "otherwise", "nothing"),
    ];
    for id in ["comments", "checks", "conflicts"] {
        edges.push(edge("which", id, id));
    }
    for id in ["comments", "conflicts", "nothing"] {
        edges.push(edge(id, "next", "end"));
    }
    edges.push(edge("checks", "next", "which"));
    let mut definition = draft(h, repo, (steps, edges));
    let _previous = definition.attached.as_mut().unwrap().loops.insert(
        "which:checks->checks".to_owned(),
        LoopLimit {
            max_rounds: 2,
            stop_without_progress: true,
            on_stop: None,
        },
    );
    let workflow = definition.id;
    h.edit_current(definition);
    approve(h, workflow);
    workflow
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies priority ordering and check-freshness wait transitions in one PR workflow"
)]
fn pr_checks_use_button_priority_and_wait_for_current_results() {
    let h = harness();
    let fixture = h.register_clone("check-facts");
    let repo = fixture.repository;
    let workflow = pr_check_loop(&h, repo);
    let prepare = |name: &str, change: &dyn Fn(&mut PullRequestSnapshot)| {
        let stream = h.create(name, Some(repo), None);
        let path = PathBuf::from(h.environment(stream).path);
        std::fs::write(path.join("a.txt"), name).unwrap();
        git(&path, &["add", "."]);
        git(&path, &["commit", "-m", name]);
        let pull = h.open_pr(stream, name).unwrap();
        let number = pull.snapshot.number;
        h.github.update_pull_request(number, |pr| {
            pr.head_sha = git_output(&path, &["rev-parse", "HEAD"]);
            change(pr);
        });
        let _report = h.core.sync_pull_requests();
        (stream, path, number)
    };
    let reaches = |name: &str, change: &dyn Fn(&mut PullRequestSnapshot)| {
        let (stream, _, _) = prepare(name, change);
        attach(&h, stream, workflow).unwrap();
        until(&h, stream, "the check", |run| {
            run.cursor.as_deref().is_some_and(|cursor| {
                ["comments", "checks", "conflicts", "nothing"].contains(&cursor)
            })
        });
        run(&h, stream).cursor.unwrap()
    };
    let failing = |pr: &mut PullRequestSnapshot| {
        pr.checks.state = ChecksState::Failing;
        pr.checks.failed = 1;
    };
    let conflicting = |pr: &mut PullRequestSnapshot| {
        pr.mergeable = Mergeability::Conflicting;
    };
    assert_eq!(reaches("Fine", &|_| {}), "nothing");
    assert_eq!(reaches("Failing", &failing), "checks");
    // Conflicts come first, as they do for the buttons.
    assert_eq!(
        reaches("Both", &|pr| {
            failing(pr);
            conflicting(pr);
        }),
        "conflicts"
    );

    let (stream, path, number) = prepare("Stale failure", &failing);
    let work = Loop {
        h: &h,
        stream,
        path: path.join("a.txt"),
    };
    let _comment = h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "a.txt".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "Stale failure".to_owned(),
            body: "An unrelated local finding.".to_owned(),
        })
        .unwrap();
    attach(&h, stream, workflow).unwrap();
    let fixer = work.agent("checks");
    git(&path, &["commit", "--allow-empty", "-m", "Fix checks"]);
    let assert_wait = |reason| {
        let history = run(&h, stream);
        let current = h.detail(stream).attached_workflow.run.unwrap();
        for waiting in [history, current] {
            assert_eq!(waiting.cursor.as_deref(), Some("which"));
            assert_eq!(waiting.state(), State::Ready);
            assert_eq!(waiting.detail(), Some(reason));
        }
    };
    work.finish(fixer);
    pass(&h);
    assert_wait("Waiting for GitHub to report on the current commit.");

    h.github.update_pull_request(number, |pr| {
        pr.head_sha = git_output(&path, &["rev-parse", "HEAD"]);
        pr.checks.state = ChecksState::Pending;
        pr.checks.failed = 0;
        pr.checks.pending = 1;
    });
    let _report = h.core.sync_pull_requests();
    pass(&h);
    assert_wait("Waiting for the pull request's checks to finish.");

    h.github.update_pull_request(number, |pr| {
        failing(pr);
        pr.checks.pending = 0;
    });
    let _report = h.core.sync_pull_requests();
    let second = work.agent("checks");

    h.github.update_pull_request(number, |pr| {
        pr.checks.state = ChecksState::Passing;
        pr.checks.failed = 0;
        pr.checks.pending = 0;
        pr.checks.passed = 1;
    });
    let _report = h.core.sync_pull_requests();
    work.finish(second);
    until(&h, stream, "passing checks", |run| {
        run.cursor.as_deref() == Some("nothing")
    });
    assert_eq!(visits(&run(&h, stream), "checks"), 2);
}

#[test]
fn archiving_a_stream_workflow_requires_no_repo_default_or_active_streams() {
    let h = harness();
    let fixture = h.register_clone("archive-guard");
    let repo = fixture.repository;
    let manual = h
        .core
        .attached_workflows()
        .unwrap()
        .into_iter()
        .find(|summary| summary.definition.name == "Manual")
        .unwrap()
        .definition
        .id;
    let id = approved(
        &h,
        repo,
        line(vec![agent("build", "reply ok", Stage::Build, true, false)]),
    );

    let _default = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: repo,
            workflow_id: id,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let err = h
        .dispatch(Action::ArchiveWorkflow { workflow_id: id })
        .unwrap_err();
    assert!(
        err.to_string().contains("archive-guard"),
        "expected repository name in error, got: {err}"
    );
    assert_eq!(
        h.core.workflow(id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    let _reset = h
        .dispatch(Action::SetRepositoryWorkflow {
            repository_id: repo,
            workflow_id: manual,
            kind: mergetray_core::workflows::RepositoryWorkflowKind::OwnStreams,
        })
        .unwrap();
    let stream = h.create("Using custom", Some(repo), None);
    attach(&h, stream, id).unwrap();
    let err = h
        .dispatch(Action::ArchiveWorkflow { workflow_id: id })
        .unwrap_err();
    assert!(
        err.to_string().contains("1 active stream"),
        "expected active stream count in error, got: {err}"
    );
    assert_eq!(
        h.core.workflow(id).unwrap().workflow.state,
        WorkflowState::Enabled
    );

    let _closed = h
        .dispatch(Action::SetAttention {
            stream_id: stream,
            change: AttentionChange::Done,
        })
        .unwrap();
    assert_eq!(
        h.core
            .attached_workflows()
            .unwrap()
            .into_iter()
            .find(|summary| summary.definition.id == id)
            .unwrap()
            .active_streams,
        0
    );

    let _archived = h
        .dispatch(Action::ArchiveWorkflow { workflow_id: id })
        .unwrap();
    assert_eq!(
        h.core.workflow(id).unwrap().workflow.state,
        WorkflowState::Archived
    );
    assert!(
        !h.core
            .attached_workflows()
            .unwrap()
            .iter()
            .any(|summary| summary.definition.id == id)
    );
    let log = h.log("archive_workflow");
    assert_eq!(log.len(), 3);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[1].status, ActionStatus::Failed);
    assert_eq!(log[2].status, ActionStatus::Failed);
}

/// A pull request an agent opened in its own shell skips Semi-automatic's
/// local review. Branch sync moves the run to the Pull request stage, where
/// it waits for the person: nothing starts on its own, and Agent review stays
/// offered until an agent has reviewed it.
#[test]
fn semi_automatic_waits_for_the_person_when_a_pull_request_appears_during_build() {
    let h = harness();
    let fixture = h.register_clone("semi-early-pr");
    let stream = h.create("Early PR", Some(fixture.repository), None);
    h.attach_semi_automatic(stream);

    // A plain chat's code change moves the run into Build, where it waits.
    let (session, _created) = h.start_session(stream, "edit code.ts").unwrap();
    let session_id = session.id;
    let _idle = h.wait_for_state(session_id, SessionState::Idle);
    let at_build = run(&h, stream);
    assert_eq!(
        (at_build.cursor.as_deref(), at_build.state()),
        (Some("build"), State::NeedsYou)
    );

    // The agent committed and opened a pull request itself.
    let path = h.environment(stream).path;
    std::fs::write(Path::new(&path).join("code.ts"), "change\n").unwrap();
    git(Path::new(&path), &["add", "code.ts"]);
    git(Path::new(&path), &["commit", "-m", "Change"]);
    let branch = h.environment(stream).branch;
    git(Path::new(&path), &["push", "--quiet", "origin", &branch]);
    let number = h
        .github
        .add_pull_request(&branch, "main", "Early PR", false);
    // Its checks have just started.
    h.github
        .update_pull_request(number, |pr| pr.checks.state = ChecksState::Pending);
    let report = h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert!(h.detail(stream).pull_request.is_some());

    pass(&h);
    pass(&h);
    let moved = run(&h, stream);
    assert_eq!(
        (moved.cursor.as_deref(), moved.state()),
        (Some("respond"), State::NeedsYou),
        "{:?}",
        moved.detail()
    );
    assert!(
        moved
            .steps
            .iter()
            .all(|step| step.session_id.is_none() || step.session_id == Some(session.id)),
        "no agent started: {:?}",
        moved.steps
    );
    assert_eq!(h.detail(stream).sessions.len(), 1);
    // Reading the build's answer leaves it unreviewed while checks run.
    let unread = h.detail(stream).summary.status.unread_sources;
    if !unread.is_empty() {
        let _read = h
            .dispatch(Action::SetSourcesRead {
                stream_id: stream,
                sources: unread,
                read: true,
            })
            .unwrap();
    }
    assert!(!h.session(session.id).summary.reviewed);
    // Agent review is offered beside the step without taking the lead, and
    // only a person starts it.
    assert_eq!(
        h.detail(stream).summary.readiness.rule,
        RuleId::PrChecksPending
    );
    let actions = h.detail(stream).attached_workflow.actions;
    let agent_review = actions
        .iter()
        .find(|item| item.label == "Agent review")
        .unwrap_or_else(|| panic!("{actions:?}"));
    assert!(!agent_review.primary);
    let CallToAction::RunAction { action, .. } = &agent_review.action else {
        panic!("{agent_review:?}");
    };
    let _started = h.dispatch((**action).clone()).unwrap();
    wait_until("the agent review to start", || {
        pass(&h);
        h.detail(stream).sessions.len() == 2
    });
    let reviewer = h
        .detail(stream)
        .sessions
        .into_iter()
        .map(|summary| summary.session)
        .find(|session| session.id != session_id)
        .unwrap();
    assert_eq!(
        reviewer.task.map(|task| task.kind()),
        Some(AgentTaskKind::LocalReview)
    );
}

/// Out of the box, Semi-automatic archives its stream when the pull request
/// merges; Manual leaves that to the person.
#[test]
fn shipped_semi_automatic_archives_the_stream_when_its_pull_request_merges() {
    let h = harness();
    let fixture = h.register_clone("semi-merged");
    for (name, archives) in [("Semi-automatic", true), ("Manual", false)] {
        let stream = h.create(name, Some(fixture.repository), None);
        let choices = h.detail(stream).attached_workflow.choices;
        let shipped = choices.iter().find(|choice| choice.name == name).unwrap();
        attach(&h, stream, shipped.workflow_id).unwrap();
        let pull = h.open_pr(stream, name).unwrap();
        pass(&h);
        assert_eq!(run(&h, stream).cursor.as_deref(), Some("respond"), "{name}");

        set_pr(&h, &pull, PullRequestState::Merged);
        pass(&h);
        let merged = run(&h, stream);
        assert_eq!(merged.cursor.as_deref(), Some("merged"), "{name}");
        assert_eq!(merged.state(), State::Finished, "{name}");
        let attention = h.detail(stream).summary.stream.attention;
        assert_eq!(
            attention == Attention::Done,
            archives,
            "{name}: {attention:?}"
        );
    }
    let archived = h.log("set_attention");
    assert_eq!(archived.len(), 1, "{archived:?}");
    assert_eq!(archived[0].actor, ActorKind::Automation);
    assert_eq!(archived[0].status, ActionStatus::Succeeded);
}

/// A merge that lands while one of Semi-automatic's own steps is mid-turn
/// stops that step and still archives the stream: the stopped agent winding
/// its turn down, working or waiting for an approval the stop expired,
/// doesn't hold the stream open.
#[test]
fn semi_automatic_archives_a_merged_stream_while_its_own_step_is_mid_turn() {
    let h = harness();
    let fixture = h.register_clone("semi-merged-working");
    for (archived, (script, state)) in [
        ("hang", SessionState::Working),
        ("run true", SessionState::WaitingForApproval),
    ]
    .into_iter()
    .enumerate()
    {
        merge_mid_turn(&h, fixture.repository, script, state);
        let archives = h.log("set_attention");
        assert_eq!(archives.len(), archived + 1, "{state:?}: {archives:?}");
        assert!(
            archives
                .iter()
                .all(|record| record.actor == ActorKind::Automation
                    && record.status == ActionStatus::Succeeded),
            "{state:?}: {archives:?}"
        );
    }
}

/// Merges the pull request while Semi-automatic's failing-checks fix, running
/// `script`, is in `state`.
fn merge_mid_turn(h: &Harness, repo: RepositoryId, script: &str, state: SessionState) {
    let stream = h.create(&format!("Merged while {state:?}"), Some(repo), None);
    let workflow = scripted_semi_automatic(h, repo, stream);
    let mut definition = h.core.workflow(workflow).unwrap().workflow.definition;
    for rule in &mut definition.attached.as_mut().unwrap().state_actions {
        if let NodeBody::AgentTask { instructions, .. } = &mut rule.node.body {
            script.clone_into(instructions);
        }
    }
    h.edit_current(definition);
    approve(h, workflow);
    attach(h, stream, workflow).unwrap();
    let pull = h.open_pr(stream, "Merged mid-fix").unwrap();
    until(h, stream, "the pull request stage", |run| {
        run.cursor.as_deref() == Some("respond")
    });
    choose(
        h,
        &run(h, stream),
        Choice::StartStateAction {
            rule_id: "pr-failing-checks".to_owned(),
            agent: None,
            comment_ids: None,
        },
    )
    .unwrap();
    until(h, stream, "the fix to start", |run| {
        run.active_state_action() == Some("pr-failing-checks")
            && run.state() == State::Running
            && run.steps.last().unwrap().session_id.is_some()
    });
    let fixer = run(h, stream).steps.last().unwrap().session_id.unwrap();
    let _mid_turn = h.wait_for_state(fixer, state);

    set_pr(h, &pull, PullRequestState::Merged);
    pass(h);
    let merged = run(h, stream);
    assert_eq!(
        (merged.cursor.as_deref(), merged.state()),
        (Some("merged"), State::Finished),
        "{state:?}: {:?}",
        merged.detail()
    );
    assert_eq!(
        h.detail(stream).summary.stream.attention,
        Attention::Done,
        "{state:?}"
    );
    let _interrupted = h.wait_for_state(fixer, SessionState::Interrupted);
}

/// A session waiting for input doesn't hold a merged stream open: the merge
/// ends Semi-automatic's run, archives the stream, and ends the session.
#[test]
fn semi_automatic_archives_a_merged_stream_and_ends_a_session_waiting_for_input() {
    let h = harness();
    let fixture = h.register_clone("semi-merged-asking");
    let stream = h.create("Merged while asking", Some(fixture.repository), None);
    h.attach_semi_automatic(stream);
    let pull = h.open_pr(stream, "Merged while asking").unwrap();
    pass(&h);
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("respond"));
    let (session, _created) = h.start_session(stream, ASK).unwrap();
    let _asking = h.wait_for_state(session.id, SessionState::WaitingForInput);

    set_pr(&h, &pull, PullRequestState::Merged);
    pass(&h);
    let merged = run(&h, stream);
    assert_eq!(
        (merged.cursor.as_deref(), merged.state()),
        (Some("merged"), State::Finished)
    );
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
    let archived = h.log("set_attention");
    assert_eq!(archived.len(), 1, "{archived:?}");
    assert_eq!(archived[0].actor, ActorKind::Automation);
    assert_eq!(archived[0].status, ActionStatus::Succeeded);
    wait_until("the waiting session ends", || {
        let _pass = h.core.run_workflows();
        h.core
            .session_detail(session.id)
            .unwrap()
            .summary
            .session
            .ended_at
            .is_some()
    });
    assert!(
        h.log("advance_stream_run")
            .iter()
            .all(|record| record.status == ActionStatus::Succeeded)
    );
}

/// A repository with no GitHub remote, registered from a plain local clone.
fn register_local(h: &Harness) -> (RepositoryId, TempDir) {
    let dir = make_repo(None, false);
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&dir),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    (repository.id, dir)
}

#[test]
fn repositories_without_a_github_remote_start_with_the_repository_default_like_any_other() {
    let h = harness();
    let (local, _dir) = register_local(&h);
    let name = |stream| {
        h.detail(stream)
            .attached_workflow
            .run
            .map(|run| run.definition.name)
    };
    let local_stream = h.create("Local", Some(local), None);
    assert_eq!(name(local_stream).as_deref(), Some("Manual"));
    // There's no workflow of their own: they use the shipped ones.
    let offered: Vec<String> = h
        .detail(local_stream)
        .attached_workflow
        .choices
        .into_iter()
        .map(|choice| choice.name)
        .collect();
    assert!(
        offered.contains(&"Semi-automatic".to_owned()),
        "{offered:?}"
    );
    assert!(!offered.contains(&"Local".to_owned()), "{offered:?}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one walk through Semi-automatic without a GitHub remote, from build to merge"
)]
fn semi_automatic_without_a_github_remote_finishes_once_a_person_merges() {
    let h = harness();
    let (repo, dir) = register_local(&h);
    let stream = h.create("Add code", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    build(&h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let reviewer = work.agent("review");
    work.finish_review(reviewer);

    // Reviewed, then the person's turn, where a pull request would open.
    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.detail()
    );
    let _probed = h.core.inspect_environment_and_probe(stream).unwrap();
    let detail = h.detail(stream);
    assert_eq!(detail.summary.readiness.rule, RuleId::LocalReadyToCommit);
    let header = &detail.attached_workflow.actions;
    assert!(
        header.iter().all(|item| !matches!(
            item.action,
            CallToAction::PreparePullRequest | CallToAction::UpdatePullRequest
        )),
        "{header:#?}"
    );
    assert_eq!(
        header.first().map(|item| item.label.as_str()),
        Some("Commit")
    );

    let _committed = h
        .dispatch(Action::CommitChanges {
            stream_id: stream,
            paths: vec!["code.ts".to_owned()],
            title: "Add code".to_owned(),
            body: String::new(),
            staged: false,
        })
        .unwrap();
    assert!(!dir.path().join("code.ts").exists());

    // Readiness asks for the merge: the header shows it once, and so does
    // the Next card.
    let _probed = h.core.inspect_environment_and_probe(stream).unwrap();
    let detail = h.detail(stream);
    assert_eq!(
        (
            detail.summary.readiness.rule,
            detail.summary.readiness.next_action.as_str()
        ),
        (
            RuleId::LocalReadyToMerge,
            "Continue building or merge into main"
        )
    );
    let merges = |actions: Vec<&CallToAction>| {
        actions
            .into_iter()
            .filter(|action| {
                matches!(
                    action,
                    CallToAction::RunAction { action, .. }
                        if **action == Action::MergeIntoBase { stream_id: stream }
                )
            })
            .count()
    };
    let header = &detail.attached_workflow.actions;
    assert_eq!(
        merges(header.iter().map(|item| &item.action).collect()),
        1,
        "{header:#?}"
    );
    let merge = header
        .iter()
        .find(|item| item.label == "Merge into main")
        .unwrap();
    assert!(merge.primary && merge.caution.is_some(), "{merge:?}");
    assert_eq!(
        merges(
            detail
                .summary
                .readiness
                .actions
                .iter()
                .map(|step| &step.action)
                .collect()
        ),
        1
    );

    // Merging locally ends the run at Merged, as a merged pull request does.
    let _merged = h
        .dispatch(Action::MergeIntoBase { stream_id: stream })
        .unwrap();
    until(&h, stream, "the run to finish", |run| {
        run.state() == State::Finished
    });
    let finished = run(&h, stream);
    assert_eq!(finished.cursor.as_deref(), Some("merged"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("code.ts")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(h.detail(stream).summary.stream.attention, Attention::Done);
    assert_eq!(h.log("merge_into_base")[0].actor, ActorKind::Human);
}

#[test]
fn a_stream_merged_locally_attaches_a_workflow_at_done() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let stream = h.create("Merged already", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    let other = approved(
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
    std::fs::write(worktree.join("code.ts"), "one\n").unwrap();
    git(&worktree, &["add", "code.ts"]);
    git(&worktree, &["commit", "-q", "-m", "Add code"]);
    let _merged = h
        .dispatch(Action::MergeIntoBase { stream_id: stream })
        .unwrap();

    attach(&h, stream, other).unwrap();
    let attached = run(&h, stream);
    let cursor = attached.cursor.clone().unwrap();
    let place = &attached.definition.attached.as_ref().unwrap().nodes[&cursor];
    assert_eq!(place.stage, Stage::Done, "{cursor}");
}

/// What the stream offers while it waits in a Build the person did in a
/// session: the header's workflow actions and the Next card's buttons.
fn manual_build_buttons(h: &Harness, stream: StreamId) -> (Vec<String>, Vec<String>) {
    let (session, _) = h
        .start_session(stream, "reply Thinking it through")
        .unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _edited = h.follow_up(session.id, "edit feature.txt").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    until(h, stream, "the run to wait in Build", |run| {
        run.cursor.as_deref() == Some("build") && run.state() == State::NeedsYou
    });
    // The person has read what the agent did.
    let _read = h
        .dispatch(Action::MarkSessionReviewed {
            session_id: session.id,
        })
        .unwrap();
    // What the build left uncommitted.
    std::fs::write(
        PathBuf::from(h.environment(stream).path).join("feature.txt"),
        "built\n",
    )
    .unwrap();
    let _probed = h.core.inspect_environment_and_probe(stream).unwrap();
    let detail = h.detail(stream);
    let header = detail
        .attached_workflow
        .actions
        .iter()
        .map(|item| format!("{}{}", if item.primary { "*" } else { "" }, item.label))
        .collect();
    let next = detail
        .summary
        .readiness
        .actions
        .iter()
        .map(|step| {
            let label = match &step.action {
                CallToAction::RunAction { name, .. } => name.clone(),
                CallToAction::Commit => "Commit".to_owned(),
                CallToAction::CommitAndMerge { into } => format!("Commit and merge into {into}"),
                other => format!("{other:?}"),
            };
            format!("{}{label}", if step.primary { "*" } else { "" })
        })
        .collect();
    (header, next)
}

#[test]
fn a_local_build_offers_agent_review_commit_and_commit_and_merge() {
    let h = harness();
    let dir = make_repo(None, false);
    // The repository's own default branch names the button.
    git(dir.path(), &["branch", "-m", "main", "trunk"]);
    let ActionOutcome::RepositoryRegistered { repository } = h
        .dispatch(Action::RegisterRepository {
            path: path_of(&dir),
        })
        .unwrap()
    else {
        panic!("expected repository");
    };
    assert_eq!(repository.default_branch, "trunk");
    let stream = h.create("Feature", Some(repository.id), None);
    assert_eq!(
        run(&h, stream).definition.name,
        "Manual",
        "local repositories start with the repository's default"
    );
    let three = vec![
        "*Agent review".to_owned(),
        "Commit".to_owned(),
        "Commit and merge into trunk".to_owned(),
    ];
    let (header, next) = manual_build_buttons(&h, stream);
    let _once = buttons_once(&h, stream, "after a build in a session");
    let readiness = h.detail(stream).summary.readiness;
    assert_eq!(
        readiness.next_action, "Review changes before committing",
        "{:#?}",
        readiness.explanation
    );
    assert_eq!(header, three);
    assert_eq!(next, three);

    // Agent review starts the workflow's review step.
    let review = h
        .detail(stream)
        .summary
        .readiness
        .actions
        .into_iter()
        .find_map(|step| match step.action {
            CallToAction::RunAction { name, action } if name == "Agent review" => Some(*action),
            _ => None,
        })
        .unwrap();
    let _started = h.dispatch(review).unwrap();
    until(&h, stream, "the review to start", |run| {
        run.cursor.as_deref() == Some("review") && run.state() == State::Running
    });
}

#[test]
fn a_github_build_keeps_ready_for_review_and_run_build() {
    let h = harness();
    let fixture = h.register_clone("github-manual-build");
    let stream = h.create("Feature", Some(fixture.repository), None);
    attach(
        &h,
        stream,
        scripted_semi_automatic(&h, fixture.repository, stream),
    )
    .unwrap();
    let (header, next) = manual_build_buttons(&h, stream);
    assert_eq!(header, ["*Ready for review", "Run build"]);
    assert!(
        next.first()
            .is_some_and(|first| first == "*Ready for review"),
        "{next:?}"
    );
    assert!(
        !next
            .iter()
            .any(|label| label.starts_with("Commit and merge")),
        "{next:?}"
    );
}

/// The header's and the Next card's buttons now, checking neither offers
/// the same action twice.
fn buttons_once(h: &Harness, stream: StreamId, when: &str) -> (Vec<String>, Vec<String>) {
    let _probed = h.core.inspect_environment_and_probe(stream);
    let detail = h.detail(stream);
    let header: Vec<_> = detail.attached_workflow.actions.iter().collect();
    for (index, item) in header.iter().enumerate() {
        assert!(
            !header
                .iter()
                .take(index)
                .any(|earlier| earlier.action == item.action),
            "{when}: the header offers {:?} twice: {header:#?}",
            item.label
        );
    }
    let next = &detail.summary.readiness.actions;
    for (index, step) in next.iter().enumerate() {
        assert!(
            !next
                .iter()
                .take(index)
                .any(|earlier| earlier.action == step.action),
            "{when}: the Next card offers {:?} twice: {next:#?}",
            step.action
        );
    }
    (
        header
            .iter()
            .map(|item| format!("{}{}", if item.primary { "*" } else { "" }, item.label))
            .collect(),
        next.iter()
            .map(|step| {
                format!(
                    "{}{}",
                    if step.primary { "*" } else { "" },
                    cta_label(&step.action)
                )
            })
            .collect(),
    )
}

#[test]
fn semi_automatic_without_a_github_remote_never_offers_a_button_twice() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let stream = h.create("Add code", Some(repo), None);
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let worktree = PathBuf::from(h.environment(stream).path);
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };
    let _planning = buttons_once(&h, stream, "planning");

    build(&h, stream);
    let builder = work.agent("build");
    let _building = buttons_once(&h, stream, "building");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);

    // A finding: fixed, then reviewed again.
    let first = work.agent("review");
    let _reviewing = buttons_once(&h, stream, "reviewing");
    let found = work.find(first, 2, Severity::Blocking);
    work.finish_review(first);
    let fixer = work.agent("fix");
    let _fixing = buttons_once(&h, stream, "fixing");
    work.change("one\nfixed\nthree\n");
    work.update(fixer, found, CommentProgress::Resolved);
    work.finish(fixer);
    let second = work.agent("review");
    work.update(second, found, CommentProgress::Resolved);
    work.finish_review(second);

    // Reviewed, at the person's turn: commit, then one merge button.
    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.detail()
    );
    let (header, next) = buttons_once(&h, stream, "reviewed");
    assert_eq!(
        header.first().map(String::as_str),
        Some("*Commit"),
        "{header:?}"
    );
    assert_eq!(
        next.first().map(String::as_str),
        Some("*Commit"),
        "{next:?}"
    );
    let _committed = h
        .dispatch(Action::CommitChanges {
            stream_id: stream,
            paths: vec!["code.ts".to_owned()],
            title: "Add code".to_owned(),
            body: String::new(),
            staged: false,
        })
        .unwrap();
    let (header, next) = buttons_once(&h, stream, "committed");
    assert_eq!(header, ["*Merge into main"]);
    assert_eq!(next, ["*Merge into main"]);

    let _merged = h
        .dispatch(Action::MergeIntoBase { stream_id: stream })
        .unwrap();
    until(&h, stream, "the run to finish", |run| {
        run.state() == State::Finished
    });
    let (header, _) = buttons_once(&h, stream, "after merge");
    assert!(
        !header.iter().any(|label| label.contains("Merge into")),
        "{header:?}"
    );
}

/// A button's text, as the header shows it.
fn cta_label(action: &CallToAction) -> String {
    match action {
        CallToAction::RunAction { name, .. } | CallToAction::OpenPlace { name, .. } => name.clone(),
        CallToAction::Commit => "Commit".to_owned(),
        CallToAction::CommitAndMerge { into } => format!("Commit and merge into {into}"),
        other => format!("{other:?}"),
    }
}

/// Semi-automatic in a repository with no GitHub remote, built and reviewed
/// with no findings: waiting at the person's turn, where a pull request would
/// open, with the build uncommitted.
fn local_at_merge_gate(h: &Harness, repo: RepositoryId) -> (StreamId, PathBuf) {
    let stream = h.create("Add code", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(h, stream, scripted_semi_automatic(h, repo, stream)).unwrap();
    let work = Loop {
        h,
        stream,
        path: worktree.join("code.ts"),
    };
    build(h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let reviewer = work.agent("review");
    work.finish_review(reviewer);
    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.detail()
    );
    (stream, worktree)
}

/// The shipped Manual graph, with each agent's prompt scripted for the fake agent.
fn scripted_manual(h: &Harness, repo: RepositoryId, stream: StreamId) -> WorkflowId {
    let choices = h.detail(stream).attached_workflow.choices;
    let shipped = choices.iter().find(|c| c.name == "Manual").unwrap();
    let shipped = h.core.workflow(shipped.workflow_id).unwrap().workflow;
    let mut definition = h.create_workflow(Some(repo)).definition;
    definition.target = shipped.definition.target;
    definition.attached = shipped.definition.attached;
    definition.edges = shipped.definition.edges;
    definition.nodes = shipped.definition.nodes;
    for node in &mut definition.nodes {
        if let NodeBody::AgentTask { instructions, .. } = &mut node.body {
            ASK.clone_into(instructions);
        }
    }
    let id = definition.id;
    h.edit_current(definition);
    approve(h, id);
    id
}

/// Semi-automatic in a GitHub repository, built and reviewed with no findings:
/// parked at Open the pull request (`open-pr`) with the build uncommitted.
fn github_at_open_pr(h: &Harness, repo: RepositoryId) -> (StreamId, PathBuf) {
    let stream = h.create("Add code", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(h, stream, scripted_semi_automatic(h, repo, stream)).unwrap();
    let work = Loop {
        h,
        stream,
        path: worktree.join("code.ts"),
    };
    build(h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let reviewer = work.agent("review");
    work.finish_review(reviewer);
    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.detail()
    );
    (stream, worktree)
}

#[test]
fn edits_at_the_merge_gate_return_to_review() {
    let h = harness();
    let (repo, dir) = register_local(&h);
    let (stream, worktree) = local_at_merge_gate(&h, repo);
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    // A follow-up, or a person, changes the code after it was reviewed.
    // Semi-automatic returns to check and starts Agent review automatically.
    work.change("one\ntwo\nthree\nfour\n");
    assert!(!dir.path().join("code.ts").exists(), "nothing merged");
    let reviewer = work.agent("review");
    work.finish_review(reviewer);

    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.detail()
    );
    assert_eq!(visits(&waiting, "review"), 2);
}

#[test]
fn a_new_commit_at_the_merge_gate_returns_to_review() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let (stream, worktree) = local_at_merge_gate(&h, repo);
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };
    std::fs::write(worktree.join("code.ts"), "one\ntwo\nthree\nfour\n").unwrap();
    git(&worktree, &["add", "-A"]);
    git(&worktree, &["commit", "-qm", "More"]);

    let reviewer = work.agent("review");
    work.finish_review(reviewer);
    let waiting = work.stopped();
    assert_eq!(waiting.cursor.as_deref(), Some("open-pr"));
    assert_eq!(visits(&waiting, "review"), 2);
}

#[test]
fn edits_during_the_review_are_reviewed_before_they_are_committed() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let stream = h.create("Add code", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };
    build(&h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let reviewer = work.agent("review");
    // The reviewer edits as well as reviewing.
    work.change("one\ntwo\nchanged by the review\n");
    work.finish_review(reviewer);

    // Check sees the review is not clean and starts another review round
    // instead of proceeding to prepare-pr or committing.
    let second = work.agent("review");
    assert_eq!(second, reviewer);
    let running = run(&h, stream);
    assert!(
        !running
            .steps
            .iter()
            .any(|step| step.node_id == "prepare-pr"),
        "{:?}",
        running.steps
    );
    assert_ne!(
        git_output(&worktree, &["status", "--porcelain"]),
        "",
        "the edits stay uncommitted"
    );
    work.finish_review(second);
    let waiting = work.stopped();
    assert_eq!(waiting.cursor.as_deref(), Some("open-pr"));
}

#[test]
fn a_fix_round_still_goes_back_to_review_not_build() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let stream = h.create("Add code", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };
    build(&h, stream);
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    let first = work.agent("review");
    let found = work.find(first, 2, Severity::Blocking);
    work.finish_review(first);
    let fixer = work.agent("fix");
    work.change("one\nfixed\nthree\n");
    work.update(fixer, found, CommentProgress::Resolved);
    work.finish(fixer);
    // The fix changed the code since the review: it's reviewed again, in the loop.
    let second = work.agent("review");
    work.update(second, found, CommentProgress::Resolved);
    work.finish_review(second);
    let waiting = work.stopped();
    assert_eq!(
        waiting.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        waiting.steps
    );
    assert!(
        !waiting
            .steps
            .iter()
            .any(|step| step.node_id == "build" && step.visit > 2)
    );
}

/// A follow-up in the review session edited the code, as a person asked. The
/// next review in that session, clean over those uncommitted edits, goes to
/// Commit: what the session did before the review doesn't count against it.
#[test]
fn a_clean_review_after_the_reviewer_edited_goes_to_commit_not_round_again() {
    let h = harness();
    let (repo, _dir) = register_local(&h);
    let (stream, worktree) = local_at_merge_gate(&h, repo);
    let reviewer = run(&h, stream)
        .steps
        .iter()
        .rev()
        .find(|step| step.node_id == "review")
        .and_then(|step| step.session_id)
        .unwrap();
    let before_followup = run(&h, stream).steps.len();

    let _edited = h.follow_up(reviewer, "edit code.ts").unwrap();
    let _idle = h.wait_for_state(reviewer, SessionState::Idle);
    // The fake reports the edit; this is it on disk.
    std::fs::write(worktree.join("code.ts"), "one\ntwo\nthree\nfour\n").unwrap();

    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };
    let again = work.agent("review");
    assert_eq!(again, reviewer, "the review step keeps its session");
    work.finish_review(again);
    let waiting = work.stopped();
    let since: Vec<_> = waiting
        .steps
        .iter()
        .skip(before_followup)
        .map(|step| (step.node_id.as_str(), step.port.as_deref()))
        .collect();
    assert_eq!(
        since,
        [
            ("check", Some("otherwise")),
            ("review", Some("next")),
            ("check", Some("clean")),
            ("prepare-pr", Some("next")),
        ],
        "{:?}",
        waiting.detail()
    );
    assert_eq!(waiting.cursor.as_deref(), Some("open-pr"));

    // The opposite: changing the code after that review triggers another review.
    std::fs::write(worktree.join("code.ts"), "changed after review\n").unwrap();
    let third = work.agent("review");
    assert_eq!(third, reviewer);
}

#[test]
fn semi_automatic_on_github_returns_to_review_and_fixes_after_outside_changes() {
    let h = harness();
    let fixture = h.register_clone("github-rework");
    let (stream, worktree) = github_at_open_pr(&h, fixture.repository);
    let builder = run(&h, stream)
        .steps
        .iter()
        .find(|step| step.node_id == "build")
        .and_then(|step| step.session_id)
        .unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    // While a follow-up session is still active, editing code does not pull the
    // workflow back into review prematurely.
    let _asking = h.follow_up(builder, ASK).unwrap();
    let _waiting_input = h.wait_for_state(builder, SessionState::WaitingForInput);
    work.change("one\ntwo\nthree\nmerged from main\n");
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("open-pr"));
    assert_eq!(run(&h, stream).state(), State::NeedsYou);

    // Once the follow-up finishes, the workflow returns to check -> review ->
    // fix -> review -> clean -> prepare-pr -> open-pr on its own.
    let asked = h
        .session(builder)
        .approvals
        .into_iter()
        .find(|approval| approval.status == ApprovalStatus::Pending)
        .unwrap();
    let _answered = h
        .dispatch(Action::AnswerSessionQuestion {
            approval_id: asked.id,
            answers: BTreeMap::from([("choice".to_owned(), vec!["Simple".to_owned()])]),
        })
        .unwrap();
    let _idle = h.wait_for_state(builder, SessionState::Idle);

    let re_reviewer = work.agent("review");
    let found = work.find(re_reviewer, 4, Severity::Blocking);
    work.finish_review(re_reviewer);
    let fixer = work.agent("fix");
    work.change("one\ntwo\nthree\nfixed after merge\n");
    work.update(fixer, found, CommentProgress::Resolved);
    work.finish(fixer);
    let final_reviewer = work.agent("review");
    work.update(final_reviewer, found, CommentProgress::Resolved);
    work.finish_review(final_reviewer);

    let parked = work.stopped();
    assert_eq!(
        parked.cursor.as_deref(),
        Some("open-pr"),
        "{:?}",
        parked.detail()
    );
    assert_eq!(visits(&parked, "review"), 3);
    assert_eq!(visits(&parked, "fix"), 1);
}

#[test]
fn manual_workflow_returns_to_review_button_without_starting_automatically() {
    let h = harness();
    let fixture = h.register_clone("manual-rework");
    let repo = fixture.repository;
    let stream = h.create("Manual rework", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(&h, stream, scripted_manual(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    build(&h, stream);
    choose(&h, &run(&h, stream), start()).unwrap();
    let builder = work.agent("build");
    work.change("one\ntwo\nthree\n");
    work.finish(builder);
    choose(&h, &run(&h, stream), start()).unwrap();
    let first = work.agent("review");
    work.finish_review(first);
    let parked = work.stopped();
    assert_eq!(parked.cursor.as_deref(), Some("open-pr"));

    // Outside edit moves Manual back through check to review, waiting for the
    // person to click Agent review instead of launching an agent on its own.
    work.change("one\ntwo\nthree\noutside edit\n");
    until(&h, stream, "manual workflow to wait at review", |run| {
        run.cursor.as_deref() == Some("review") && run.state() == State::NeedsYou
    });
    for _ in 0..3 {
        pass(&h);
    }
    let waiting = run(&h, stream);
    assert_eq!(
        (waiting.cursor.as_deref(), waiting.state()),
        (Some("review"), State::NeedsYou)
    );
    assert_eq!(visits(&waiting, "review"), 1);
    let actions = h.detail(stream).attached_workflow.actions;
    assert_eq!(
        actions
            .first()
            .map(|item| (item.label.as_str(), item.primary)),
        Some(("Agent review", true)),
        "{actions:#?}"
    );

    // Clicking Agent review before the runner runs on a later edit also succeeds.
    choose(&h, &waiting, start()).unwrap();
    let second = work.agent("review");
    work.finish_review(second);
    let parked_again = work.stopped();
    assert_eq!(parked_again.cursor.as_deref(), Some("open-pr"));

    work.change("one\ntwo\nthree\nclicked before runner\n");
    choose(
        &h,
        &parked_again,
        Choice::Move {
            node_id: "review".to_owned(),
            agent: None,
            start: true,
        },
    )
    .unwrap();
    let third = work.agent("review");
    work.finish_review(third);
    assert_eq!(work.stopped().cursor.as_deref(), Some("open-pr"));
}

#[test]
fn non_code_excluded_and_same_tree_changes_do_not_retrigger_review() {
    let h = harness();
    let fixture = h.register_clone("non-code-rework");
    let repo = fixture.repository;
    let _excluded = h
        .dispatch(Action::SetRepositoryExcludedFiles {
            repository_id: repo,
            patterns: vec!["generated/**".to_owned()],
        })
        .unwrap();
    let (stream, worktree) = github_at_open_pr(&h, repo);
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    // Committing the exact reviewed tree does not re-trigger review.
    git(&worktree, &["add", "code.ts"]);
    git(&worktree, &["commit", "-qm", "Reviewed code"]);
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("open-pr"));
    assert_eq!(visits(&run(&h, stream), "review"), 1);

    // Editing only non-code files (docs, image, excluded path) does not loop.
    std::fs::write(worktree.join("README.md"), "# Notes\n").unwrap();
    std::fs::create_dir_all(worktree.join("generated")).unwrap();
    std::fs::write(worktree.join("generated/out.ts"), "export const x = 1;\n").unwrap();
    std::fs::write(worktree.join("preview.png"), [0x89, b'P', b'N', b'G']).unwrap();
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(run(&h, stream).cursor.as_deref(), Some("open-pr"));
    assert_eq!(visits(&run(&h, stream), "review"), 1);

    // Editing a real code file alongside those non-code changes does loop.
    work.change("one\ntwo\nthree\nreal change\n");
    let reviewer = work.agent("review");
    work.finish_review(reviewer);
    assert_eq!(work.stopped().cursor.as_deref(), Some("open-pr"));
    assert_eq!(visits(&run(&h, stream), "review"), 2);
}

#[test]
fn held_snoozed_or_interrupted_streams_do_not_auto_return_to_review() {
    let h = harness();
    let fixture = h.register_clone("guarded-rework");
    let repo = fixture.repository;

    // Stopped (held) run stays stopped.
    let (held_stream, held_wt) = github_at_open_pr(&h, repo);
    let _stopped = h
        .dispatch(Action::StopStreamRun {
            run_id: run(&h, held_stream).id,
        })
        .unwrap();
    std::fs::write(held_wt.join("code.ts"), "held edit\n").unwrap();
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(run(&h, held_stream).cursor.as_deref(), Some("open-pr"));
    assert!(run(&h, held_stream).held());

    // Snoozed stream stays parked until woken.
    let (snoozed_stream, snoozed_wt) = github_at_open_pr(&h, repo);
    let _snoozed = h
        .dispatch(Action::SetAttention {
            stream_id: snoozed_stream,
            change: AttentionChange::Snoozed {
                until: Some(h.clock.now().plus_millis(60_000)),
                scope: None,
            },
        })
        .unwrap();
    std::fs::write(snoozed_wt.join("code.ts"), "snoozed edit\n").unwrap();
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(run(&h, snoozed_stream).cursor.as_deref(), Some("open-pr"));

    // Interrupted follow-up session does not launch a review over half-finished work.
    let (interrupted_stream, interrupted_wt) = github_at_open_pr(&h, repo);
    let (session, _) = h.start_session(interrupted_stream, "hang").unwrap();
    let _working = h.wait_for_state(session.id, SessionState::Working);
    std::fs::write(interrupted_wt.join("code.ts"), "half done\n").unwrap();
    let _interrupted = h
        .dispatch(Action::InterruptSession {
            session_id: session.id,
        })
        .unwrap();
    let _state = h.wait_for_state(session.id, SessionState::Interrupted);
    for _ in 0..3 {
        pass(&h);
    }
    assert_eq!(
        run(&h, interrupted_stream).cursor.as_deref(),
        Some("open-pr")
    );
}

#[test]
fn outside_changes_after_clean_review_get_fresh_loop_rounds() {
    let h = harness();
    let fixture = h.register_clone("fresh-rounds");
    let work = Loop::start(&h, fixture.repository, 1);

    // Exhaust the 1 allowed fix round in the first cycle, then pass clean.
    let first = work.agent("review");
    let f1 = work.find(first, 1, Severity::Blocking);
    work.finish_review(first);
    let fixer = work.agent("fix");
    work.change("fixed\ntwo\nthree\n");
    work.update(fixer, f1, CommentProgress::Resolved);
    work.finish(fixer);
    let second = work.agent("review");
    work.update(second, f1, CommentProgress::Resolved);
    work.finish_review(second);
    assert_eq!(work.stopped().cursor.as_deref(), Some("open-pr"));

    // A later outside edit should get a fresh fix round instead of stopping on
    // the pre-clean round count.
    work.change("fixed\noutside\nthree\n");
    let third = work.agent("review");
    work.update(third, f1, CommentProgress::Resolved);
    let f2 = work.find(third, 2, Severity::Blocking);
    work.finish_review(third);
    let second_fixer = work.agent("fix");
    work.change("fixed\nfixed two\nthree\n");
    work.update(second_fixer, f2, CommentProgress::Resolved);
    work.finish(second_fixer);
    let fourth = work.agent("review");
    work.update(fourth, f1, CommentProgress::Resolved);
    work.update(fourth, f2, CommentProgress::Resolved);
    work.finish_review(fourth);

    let parked = work.stopped();
    assert_eq!(parked.cursor.as_deref(), Some("open-pr"));
    assert_eq!(visits(&parked, "fix"), 2);
}

#[test]
fn semi_automatic_returns_to_pr_review_when_worktree_changes_at_update_pr() {
    let h = harness();
    let fixture = h.register_clone("update-pr-rework");
    let repo = fixture.repository;
    let stream = h.create("PR rework", Some(repo), None);
    let worktree = PathBuf::from(h.environment(stream).path);
    attach(&h, stream, scripted_semi_automatic(&h, repo, stream)).unwrap();
    let work = Loop {
        h: &h,
        stream,
        path: worktree.join("code.ts"),
    };

    // Open a PR and run through PR fix -> pr-review (clean) -> parked at update-pr.
    work.change("one\ntwo\nthree\n");
    git(&worktree, &["add", "code.ts"]);
    git(&worktree, &["commit", "-qm", "Initial"]);
    let _pull = h.open_pr(stream, "PR rework").unwrap();
    until(&h, stream, "respond stage", |run| {
        run.cursor.as_deref() == Some("respond")
    });
    choose(
        &h,
        &run(&h, stream),
        Choice::StartStateAction {
            rule_id: "pr-failing-checks".to_owned(),
            agent: None,
            comment_ids: None,
        },
    )
    .unwrap();
    let address = work.agent("pr-failing-checks");
    work.change("one\nfixed ci\nthree\n");
    work.finish(address);
    let pr_review = work.agent("pr-review");
    work.finish_review(pr_review);
    let parked = work.stopped();
    assert_eq!(
        parked.cursor.as_deref(),
        Some("update-pr"),
        "{:?}",
        parked.detail()
    );

    // An outside edit before pushing returns to pr-check -> pr-review -> update-pr.
    work.change("one\nfixed ci\nextra edit\n");
    let second_pr_review = work.agent("pr-review");
    work.finish_review(second_pr_review);
    let parked_again = work.stopped();
    assert_eq!(parked_again.cursor.as_deref(), Some("update-pr"));
    assert_eq!(visits(&parked_again, "pr-review"), 2);
}
