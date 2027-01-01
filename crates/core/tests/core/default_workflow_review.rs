//! Regressions for person-started defaults, using the real runner and fake agents.
use super::*;
use mergetray_core::sessions::{SessionProvider, SessionState};
use mergetray_core::workflows::{WorkflowRun, WorkflowRunStatus};

/// Creates and enables a person-started workflow for a rule in these review-tool tests.
fn default(h: &Harness, rule: RuleId) -> Workflow {
    if let Some(existing) = h
        .core
        .list_workflows()
        .unwrap()
        .into_iter()
        .find(|view| button_rule(&view.workflow) == Some(rule))
    {
        return existing.workflow;
    }
    let mut definition = h.create_workflow(None).definition;
    definition.name = format!("Test {rule:?}");
    definition.target = WorkflowTarget::TriggerStream;
    definition.failure_policy = mergetray_core::workflows::WorkflowFailurePolicy::KeepEnabled;
    definition.memory_enabled = false;
    let purpose = match rule {
        RuleId::LocalReviewAvailable
        | RuleId::LocalReReviewAvailable
        | RuleId::PrAgentReviewNeeded
        | RuleId::PrAgentReReviewNeeded => {
            Some(mergetray_core::prompts::AgentTaskKind::LocalReview)
        }
        RuleId::LocalCommentsOpen => Some(mergetray_core::prompts::AgentTaskKind::AddressComments),
        RuleId::PrChecksFailing => Some(mergetray_core::prompts::AgentTaskKind::FixFailingChecks),
        _ => None,
    };
    let continue_session = match rule {
        RuleId::LocalReviewAvailable
        | RuleId::LocalReReviewAvailable
        | RuleId::PrAgentReviewNeeded
        | RuleId::PrAgentReReviewNeeded
        | RuleId::LocalCommentsOpen => Some(true),
        _ => None,
    };
    definition.nodes = vec![
        WorkflowNode {
            id: "trigger".to_owned(),
            label: "Trigger".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::Trigger {
                source: WorkflowTriggerSource::PersonStarted { rule },
                bindings: Vec::new(),
            },
        },
        WorkflowNode {
            id: "task".to_owned(),
            label: "Task".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::AgentTask {
                prompt: Some(mergetray_core::prompts::PromptSettings {
                    context: None,
                    plain_text: false,
                    parameters: Vec::new(),
                    result_schema: None,
                }),
                task_definition_id: None,
                purpose,
                instructions: "reply ok".to_owned(),
                provider: None,
                continue_session,
                session_from: None,
                execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
                approval_level: None,
                model: None,
                effort: None,
                result_schema: None,
                outputs: Vec::new(),
            },
        },
        WorkflowNode {
            id: "end".to_owned(),
            label: "End".to_owned(),
            max_iterations: None,
            shared: None,
            body: NodeBody::End {
                outcome: EndOutcome::Succeeded,
                resolve_stream: false,
                handoff: None,
            },
        },
    ];
    definition.edges = vec![edge("trigger", "next", "task"), edge("task", "next", "end")];
    h.edit_current(definition.clone());
    let _enabled = h
        .dispatch(Action::EnableWorkflow {
            workflow_id: definition.id,
        })
        .unwrap();
    h.core.workflow(definition.id).unwrap().workflow
}

fn failing(h: &Harness, repository: RepositoryId, title: &str) -> StreamId {
    let stream = h.create(title, Some(repository), None);
    let pull = h.open_pr(stream, title).unwrap();
    h.github.update_pull_request(pull.snapshot.number, |pull| {
        pull.checks.state = ChecksState::Failing;
    });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pull.id,
        })
        .unwrap();
    stream
}

fn start(
    h: &Harness,
    workflow_id: WorkflowId,
    stream_id: StreamId,
    provider: SessionProvider,
) -> WorkflowRun {
    let action = serde_json::from_value(serde_json::json!({
        "type": "start_workflow_in_stream", "workflowId": workflow_id,
        "streamId": stream_id, "provider": provider,
    }))
    .unwrap();
    match h.dispatch(action).unwrap() {
        ActionOutcome::WorkflowRunUpdated { run } => *run,
        other => panic!("unexpected {other:?}"),
    }
}

fn current(h: &Harness, run: &WorkflowRun) -> WorkflowRun {
    h.core
        .workflow(run.workflow_id)
        .unwrap()
        .runs
        .into_iter()
        .find(|record| record.id == run.id)
        .unwrap()
}

fn settled(h: &Harness, run: &WorkflowRun) -> WorkflowRun {
    wait_until("person-started run settled", || {
        let _pass = h.core.run_workflows();
        current(h, run).finished_at.is_some()
    });
    current(h, run)
}

fn session(run: &WorkflowRun) -> mergetray_core::ids::SessionId {
    run.steps.iter().find_map(|step| step.session_id).unwrap()
}

fn task(h: &Harness, rule: RuleId, prompt: &str) {
    let mut definition = default(h, rule).definition;
    for node in &mut definition.nodes {
        if let NodeBody::AgentTask { instructions, .. } = &mut node.body {
            prompt.clone_into(instructions);
        }
    }
    h.edit_current(definition);
}

#[test]
fn one_default_runs_in_parallel_across_streams_but_serializes_the_same_stream() {
    let h = harness();
    let first = h.register_clone("parallel-default-a");
    let second = h.register_clone("parallel-default-b");
    let a = failing(&h, first.repository, "A");
    let b = failing(&h, second.repository, "B");
    let workflow = default(&h, RuleId::PrChecksFailing);
    task(&h, RuleId::PrChecksFailing, "hang");
    let first = start(&h, workflow.definition.id, a, SessionProvider::Codex);
    let second = start(&h, workflow.definition.id, b, SessionProvider::Codex);
    let same_stream = start(&h, workflow.definition.id, a, SessionProvider::Codex);
    let _pass = h.core.run_workflows();
    let runs = h.core.workflow(workflow.definition.id).unwrap().runs;
    for id in [first.id, second.id] {
        assert_eq!(
            runs.iter().find(|run| run.id == id).unwrap().status,
            WorkflowRunStatus::Running
        );
    }
    assert_eq!(
        runs.iter()
            .find(|run| run.id == same_stream.id)
            .unwrap()
            .status,
        WorkflowRunStatus::Queued
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end contract covers review evidence and the different terminal outcomes"
)]
fn workflow_review_preserves_findings_coverage_snapshot_and_completion() {
    use super::external_actions::{body, tool};
    use mergetray_core::external_actions::ControlServer;
    use serde_json::json;

    for outcome in ["completed", "empty", "incomplete", "interrupted", "restart"] {
        let mut h = harness();
        let database = h.worktrees.path().join("review.sqlite");
        tasks::reopen(&mut h, &database);
        let fixture = h.register_clone("review-history");
        if outcome == "completed" {
            std::fs::write(fixture.seed.join("removed.ts"), "obsolete\n").unwrap();
            git(&fixture.seed, &["add", "removed.ts"]);
            let _base = fixture.advance_origin("Add file to delete");
            git(&fixture.clone, &["fetch", "-q", "origin", "main"]);
        }
        let stream = h.create("Review", Some(fixture.repository), None);
        let _pull = h.open_pr(stream, "Review").unwrap();
        let environment = h.environment(stream);
        let path = Path::new(&environment.path);
        if outcome == "completed" {
            std::fs::remove_file(path.join("removed.ts")).unwrap();
        }
        std::fs::write(path.join("review.ts"), "uncommitted\n").unwrap();
        std::fs::write(path.join("staged.ts"), "staged\n").unwrap();
        git(path, &["add", "staged.ts"]);
        std::fs::write(path.join("staged.ts"), "unstaged\n").unwrap();
        let index_before = git_output(path, &["diff", "--cached"]);
        let ActionOutcome::ReviewCommentsChanged {
            comment_id: existing,
            ..
        } = h
            .dispatch(Action::AddReviewComment {
                stream_id: stream,
                path: "review.ts".to_owned(),
                side: mergetray_core::review_comments::CommentSide::New,
                line: 1,
                line_text: "uncommitted".to_owned(),
                body: "Existing human comment".to_owned(),
            })
            .unwrap()
        else {
            panic!("comment")
        };
        let _resolved = h
            .dispatch(Action::SetReviewCommentStatus {
                comment_id: existing,
                status: mergetray_core::review_comments::CommentStatus::Resolved,
            })
            .unwrap();
        let mut workflow = default(&h, RuleId::PrAgentReviewNeeded);
        for node in &mut workflow.definition.nodes {
            if let NodeBody::AgentTask {
                provider,
                instructions,
                ..
            } = &mut node.body
            {
                *provider = Some(SessionProvider::Codex);
                (if matches!(outcome, "interrupted" | "restart") {
                    "hang review"
                } else {
                    "ask review"
                })
                .clone_into(instructions);
            }
        }
        h.edit_current(workflow.definition.clone());
        let run = start(&h, workflow.definition.id, stream, SessionProvider::Codex);
        let _pass = h.core.run_workflows();
        let run = h
            .core
            .workflow(run.workflow_id)
            .unwrap()
            .runs
            .into_iter()
            .find(|r| r.id == run.id)
            .unwrap();
        let session_id = session(&run);
        let waiting = h.wait_for_state(
            session_id,
            if matches!(outcome, "interrupted" | "restart") {
                SessionState::Working
            } else {
                SessionState::WaitingForInput
            },
        );
        let params = sessions::thread_start_params(&waiting.summary.session);
        if outcome == "completed" {
            let Some(mergetray_core::prompts::AgentTask::LocalReview { snapshot, .. }) =
                &waiting.summary.session.task
            else {
                panic!("expected LocalReview task");
            };
            for tool_name in [
                "read_review_diff",
                "list_review_comments",
                "add_review_comment",
                "report_review_coverage",
            ] {
                assert!(
                    snapshot.prompt.contains(tool_name),
                    "LocalReview prompt missing injected tool {tool_name}:\n{}",
                    snapshot.prompt
                );
            }
        }
        let token = &external_actions::read_thread_token(&params);
        let socket = h.worktrees.path().join("review.sock");
        let server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
        let code = || {
            serde_json::to_value(
                h.core
                    .stream_code(stream, mergetray_core::stream_code::CodeScope::Branch)
                    .unwrap()
                    .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(code()["reviews"][0]["status"], "running");
        let snapshot = code()["reviews"][0]["snapshot"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            git_output(path, &["show", &format!("{snapshot}:review.ts")]).trim(),
            "uncommitted"
        );
        assert_eq!(git_output(path, &["diff", "--cached"]), index_before);
        assert_eq!(
            git_output(path, &["show", &format!("{snapshot}:staged.ts")]),
            "unstaged"
        );
        assert!(
            h.dispatch(Action::ClearReviewComments { stream_id: stream })
                .is_err()
        );
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
        let review_id = code()["reviews"][0]["id"].as_str().unwrap().to_owned();
        assert_eq!(
            git_output(
                path,
                &["rev-parse", &format!("refs/mergetray/reviews/{review_id}")]
            ),
            snapshot
        );
        if outcome == "completed" {
            let changed = body(&tool(&socket, token, "read_review_diff", &json!({})));
            let changed = changed["files"].as_array().unwrap();
            assert!(changed.contains(&json!("review.ts")));
            let deleted = changed.iter().find(|file| **file == "removed.ts").unwrap();
            let deletion = body(&tool(
                &socket,
                token,
                "read_review_diff",
                &json!({"comparison": "branch_base", "path": deleted}),
            ));
            let deletion = deletion["patch"].as_str().unwrap();
            assert!(deletion.contains("+++ /dev/null") && deletion.contains("\n-obsolete\n"));
            let finding = body(&tool(
                &socket,
                token,
                "add_review_comment",
                &json!({
                    "path":"review.ts", "side":"new", "line":1, "lineText":"uncommitted",
                    "severity":"blocking", "body":"Handle the missing case."
                }),
            ));
            let _reply = body(&tool(
                &socket,
                token,
                "update_review_comment",
                &json!({"commentId":existing, "reply":"Read the earlier discussion."}),
            ));
            let all = body(&tool(&socket, token, "list_review_comments", &json!({})));
            assert_eq!(all[0]["body"], "Existing human comment");
            assert_eq!(all[0]["status"], "resolved");
            assert_eq!(all[0]["replies"][0]["body"], "Read the earlier discussion.");
            let listed = json!([all[1]]);
            assert_eq!(listed[0]["id"], finding["commentId"]);
            assert_eq!(listed[0]["severity"], "blocking");
            assert_eq!(listed[0]["author"]["sessionId"], json!(session_id));
            assert_eq!(listed[0]["reviewId"], code()["reviews"][0]["id"]);
            assert_eq!(
                h.core.action_log(1).unwrap()[0].actor_session_id,
                Some(session_id)
            );
        }
        let _coverage = body(&tool(
            &socket,
            token,
            "report_review_coverage",
            &json!({
                "paths":["review.ts"],
                "complete":matches!(outcome, "completed" | "empty" | "interrupted"),
            }),
        ));
        if outcome == "interrupted" {
            let _stopped = h.dispatch(Action::InterruptSession { session_id }).unwrap();
            let _stopped = h.wait_for_state(session_id, SessionState::Interrupted);
        } else if outcome != "restart" {
            let _answered = h
                .dispatch(Action::AnswerSessionQuestion {
                    approval_id: waiting.approvals[0].id,
                    answers: std::collections::BTreeMap::from([(
                        "choice".to_owned(),
                        vec!["Simple".to_owned()],
                    )]),
                })
                .unwrap();
            let _idle = h.wait_for_state(session_id, SessionState::Idle);
        }
        if outcome != "restart" {
            let finished = settled(&h, &run);
            assert_eq!(
                finished.status,
                match outcome {
                    "completed" | "empty" => WorkflowRunStatus::Succeeded,
                    "interrupted" => WorkflowRunStatus::Interrupted,
                    _ => WorkflowRunStatus::Failed,
                }
            );
        }
        let saved = code();
        let review = &saved["reviews"][0];
        assert_eq!(
            review["status"],
            if outcome == "empty" {
                "completed"
            } else if outcome == "interrupted" {
                "failed"
            } else if outcome == "restart" {
                "running"
            } else {
                outcome
            }
        );
        assert_eq!(review["reviewedFiles"], json!(["review.ts"]));
        assert_eq!(
            review["turnId"],
            json!(waiting.summary.session.current_turn_id)
        );
        assert_eq!(saved["openComments"], i32::from(outcome == "completed"));
        if outcome != "restart" {
            let late = tool(
                &socket,
                token,
                "add_review_comment",
                &json!({"path":"review.ts","line":1,"lineText":"uncommitted","severity":"nit","body":"Late"}),
            );
            assert_eq!(late["result"]["isError"], true);
            let late_coverage = tool(
                &socket,
                token,
                "report_review_coverage",
                &json!({"paths":["review.ts"], "complete":false}),
            );
            assert_eq!(late_coverage["result"]["isError"], true);
            assert_eq!(
                h.core.action_log(1).unwrap()[0].status,
                ActionStatus::Failed
            );
        }
        drop(server);
        tasks::reopen(&mut h, &database);
        let reopened = serde_json::to_value(
            h.core
                .stream_code(stream, mergetray_core::stream_code::CodeScope::Branch)
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        if outcome == "restart" {
            assert_eq!(reopened["reviews"][0]["status"], "failed");
            assert!(h.detail(stream).events.iter().any(|event| matches!(
                event.payload,
                EventPayload::CodeReviewChanged {
                    status: mergetray_core::code_reviews::ReviewStatus::Failed,
                    ..
                }
            )));
            assert_eq!(
                reopened["reviews"][0]["snapshot"],
                saved["reviews"][0]["snapshot"]
            );
            assert_eq!(
                reopened["reviews"][0]["reviewedFiles"],
                saved["reviews"][0]["reviewedFiles"]
            );
        } else {
            assert_eq!(reopened["reviews"], saved["reviews"]);
        }
    }
}

fn local_comment(
    h: &Harness,
    stream: StreamId,
    body: &str,
) -> mergetray_core::ids::ReviewCommentId {
    let ActionOutcome::ReviewCommentsChanged { comment_id, .. } = h
        .dispatch(Action::AddReviewComment {
            stream_id: stream,
            path: "README.md".to_owned(),
            side: mergetray_core::review_comments::CommentSide::New,
            line: 1,
            line_text: "line".to_owned(),
            body: body.to_owned(),
        })
        .unwrap()
    else {
        panic!("comment")
    };
    comment_id
}

#[test]
fn local_comment_selection_uses_saved_workflow_and_continues_coding_session() {
    use mergetray_core::review_comments::CommentStatus;
    use serde_json::json;
    let h = harness();
    let fixture = h.register_clone("address-selection");
    let stream = h.create("Address", Some(fixture.repository), None);
    let (coding, _) = h.start_session(stream, "reply implementation").unwrap();
    let _idle = h.wait_for_state(coding.id, SessionState::Idle);
    let ids = ["First issue", "Second issue"].map(|body| local_comment(&h, stream, body));
    let workflow = default(&h, RuleId::LocalCommentsOpen);
    task(&h, RuleId::LocalCommentsOpen, "reply Saved instructions");
    let admit = |ids: Vec<mergetray_core::ids::ReviewCommentId>| {
        h.dispatch(serde_json::from_value(json!({
        "type":"start_workflow_in_stream", "streamId":stream, "workflowId":workflow.definition.id,
        "provider":"codex", "commentIds":ids,
    })).unwrap())
    };
    assert!(admit(vec![mergetray_core::ids::ReviewCommentId::generate()]).is_err());
    let ActionOutcome::WorkflowRunUpdated { run } = admit(vec![ids[0]]).unwrap() else {
        panic!("run")
    };
    let finished = settled(&h, &run);
    assert_eq!(session(&finished), coding.id);
    assert_eq!(finished.status, WorkflowRunStatus::Failed); // A reply alone does not resolve the selected issue.
    let detail = h.core.session_detail(coding.id).unwrap();
    let Some(mergetray_core::prompts::AgentTask::AddressComments { snapshot, .. }) =
        detail.summary.session.task
    else {
        panic!("addressing task")
    };
    let prompt = snapshot.prompt;
    assert!(prompt.contains("Saved instructions"));
    assert!(prompt.contains("update_review_comment"), "{prompt}");
    assert!(prompt.contains("First issue"));
    assert!(!prompt.contains("Second issue"));
    let code = h
        .core
        .stream_code(stream, mergetray_core::stream_code::CodeScope::Branch)
        .unwrap()
        .unwrap();
    let history = serde_json::to_value(&code.reviews).unwrap();
    assert_eq!(history[0]["kind"], "address");
    assert_eq!(history[0]["commentIds"], json!([ids[0]]));
    assert_eq!(history[0]["status"], "incomplete");
    assert!(history[0]["snapshot"].is_string());
    assert_eq!(code.open_comments, 2);
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id: ids[0],
            status: CommentStatus::Resolved,
        })
        .unwrap();
    assert!(admit(vec![ids[0]]).is_err());
    let ActionOutcome::WorkflowRunUpdated { run } = admit(vec![]).unwrap() else {
        panic!("run")
    };
    let _finished = settled(&h, &run);
    let code = h
        .core
        .stream_code(stream, mergetray_core::stream_code::CodeScope::Branch)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&code.reviews).unwrap()[1]["commentIds"],
        json!([ids[1]])
    );
    let _paused = h
        .dispatch(Action::PauseWorkflow {
            workflow_id: workflow.definition.id,
        })
        .unwrap();
    assert!(admit(vec![]).is_err());
}

#[test]
fn addressing_tool_requires_explanation_and_retains_stopped_attempt() {
    use super::external_actions::{body, tool};
    use mergetray_core::external_actions::ControlServer;
    use mergetray_core::review_comments::CommentStatus;
    use serde_json::json;
    for status in ["resolved", "wont_fix"] {
        let h = harness();
        let fixture = h.register_clone("address-tools");
        let stream = h.create("Address", Some(fixture.repository), None);
        let ids = ["Fix this", "Leave this open"].map(|body| local_comment(&h, stream, body));
        task(&h, RuleId::LocalCommentsOpen, "hang work");
        let run = start(
            &h,
            default(&h, RuleId::LocalCommentsOpen).definition.id,
            stream,
            SessionProvider::Codex,
        );
        let _pass = h.core.run_workflows();
        let running = current(&h, &run);
        let session_id = session(&running);
        let waiting = h.wait_for_state(session_id, SessionState::Working);
        let params = sessions::thread_start_params(&waiting.summary.session);
        let token = &external_actions::read_thread_token(&params);
        let socket = h.worktrees.path().join("address.sock");
        let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
        let update = |id, status, reply: Option<&str>| {
            tool(
                &socket,
                token,
                "update_review_comment",
                &json!({"commentId":id, "status":status, "reply":reply}),
            )
        };
        let _fixing = body(&update(ids[0], "fixing", None));
        let listed = body(&tool(&socket, token, "list_review_comments", &json!({})));
        assert_eq!(listed[0]["fixingBy"], json!(session_id));
        assert_eq!(
            update(ids[0], "resolved", Some(" "))["result"]["isError"],
            true
        );
        assert!(
            h.core
                .dispatch(
                    Actor::Agent { session_id },
                    Action::SetReviewCommentStatus {
                        comment_id: ids[0],
                        status: CommentStatus::Resolved
                    }
                )
                .is_err()
        );
        let _resolved = body(&update(
            ids[0],
            status,
            Some("Explanation of the decision."),
        ));
        let listed = body(&tool(&socket, token, "list_review_comments", &json!({})));
        assert_eq!(listed[0]["status"], status);
        assert_eq!(listed[0]["resolvedBy"]["sessionId"], json!(session_id));
        assert_eq!(
            listed[0]["replies"][0]["body"],
            "Explanation of the decision."
        );
        let log = h.core.action_log(1).unwrap();
        assert_eq!(log[0].actor_session_id, Some(session_id));
        assert_eq!(log[0].status, ActionStatus::Succeeded);
        let other = h.create("Other", Some(fixture.repository), None);
        let (outsider, _) = h.start_session(other, "reply outsider").unwrap();
        let _idle = h.wait_for_state(outsider.id, SessionState::Idle);
        let action = serde_json::from_value(json!({"type":"update_review_comment", "commentId":ids[1], "status":"fixing", "reply":null})).unwrap();
        assert!(
            h.core
                .dispatch(
                    Actor::Agent {
                        session_id: outsider.id
                    },
                    action
                )
                .is_err()
        );
        let _fixing = body(&update(ids[1], "fixing", None));
        let _cancelled = h
            .dispatch(Action::CancelWorkflowRun { run_id: run.id })
            .unwrap();
        let stopped = settled(&h, &run);
        assert_eq!(stopped.status, WorkflowRunStatus::Cancelled);
        let code = h
            .core
            .stream_code(stream, mergetray_core::stream_code::CodeScope::Branch)
            .unwrap()
            .unwrap();
        let history = serde_json::to_value(code.reviews).unwrap();
        assert_eq!(history[0]["status"], "failed");
        assert!(history[0]["detail"].is_string());
        let listed = body(&tool(&socket, token, "list_review_comments", &json!({})));
        assert_eq!(listed[1]["status"], "open");
        assert_eq!(listed[1]["fixingBy"], serde_json::Value::Null);
    }
}

#[test]
fn review_diff_of_a_merged_branch_reads_against_the_base_it_merged_from() {
    use mergetray_core::code_reviews::{ReviewComparison, ReviewDiff};

    let mut h = harness();
    let database = h.worktrees.path().join("merged-review.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("merged-review");
    let stream = h.create("Merged review", Some(fixture.repository), None);
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(path.join("feature.ts"), "broken\n").unwrap();
    git(&path, &["add", "."]);
    let head = commit(&path, "Add feature");
    let _pull = h.open_pr(stream, "Merged review").unwrap();
    task(
        &h,
        RuleId::PrAgentReviewNeeded,
        "ask Saved review instructions",
    );
    let workflow = default(&h, RuleId::PrAgentReviewNeeded).definition.id;
    let run = start(&h, workflow, stream, SessionProvider::Codex);
    let _pass = h.core.run_workflows();
    let reviewer = session(&current(&h, &run));
    let _waiting = h.wait_for_state(reviewer, SessionState::WaitingForInput);
    // The branch merges into main while the review is open.
    git(&fixture.clone, &["merge", "-q", "--ff-only", &head]);
    git(
        &fixture.clone,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let ReviewDiff::Patch { patch } = h
        .core
        .read_review_diff(reviewer, ReviewComparison::BranchBase, Some("feature.ts"))
        .unwrap()
    else {
        panic!("expected a review patch")
    };
    assert!(patch.contains("+broken"), "{patch}");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one review/fix/re-review lifecycle checks pinned evidence, thread verification and rejected findings"
)]
fn rereview_compares_pinned_snapshots_verifies_threads_and_retains_history() {
    use mergetray_core::code_reviews::{ReviewComparison, ReviewDiff};
    use mergetray_core::review_comments::{CommentSeverity, CommentSide, CommentStatus};
    use mergetray_core::stream_code::CodeScope;
    use serde_json::json;

    let mut h = harness();
    let database = h.worktrees.path().join("rereview.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone("rereview");
    std::fs::write(fixture.seed.join("removed.ts"), "keep\nremove\n").unwrap();
    git(&fixture.seed, &["add", "."]);
    let _base = fixture.advance_origin("Base file");
    git(&fixture.clone, &["fetch", "-q", "origin", "main"]);
    let stream = h.create("Review fixes", Some(fixture.repository), None);
    let _pull = h.open_pr(stream, "Review fixes").unwrap();
    let path = PathBuf::from(h.environment(stream).path);
    let file = "literal[1].ts";
    std::fs::write(path.join(file), "keep\nbroken\ntail\n").unwrap();
    std::fs::write(path.join("removed.ts"), "prefix\nkeep\nremove\n").unwrap();
    task(
        &h,
        RuleId::PrAgentReviewNeeded,
        "ask Saved review instructions",
    );
    let workflow = default(&h, RuleId::PrAgentReviewNeeded).definition.id;
    let first = start(&h, workflow, stream, SessionProvider::Codex);
    let _pass = h.core.run_workflows();
    let reviewer = session(&current(&h, &first));
    let waiting = h.wait_for_state(reviewer, SessionState::WaitingForInput);
    let review_patch = |comparison, path| {
        let ReviewDiff::Patch { patch } = h
            .core
            .read_review_diff(reviewer, comparison, Some(path))
            .unwrap()
        else {
            panic!("expected a review patch")
        };
        patch
    };
    assert!(review_patch(ReviewComparison::BranchBase, file).contains("+broken"));
    let finding = |line, text: &str, severity, body: &str| Action::AddReviewFinding {
        stream_id: stream,
        path: file.to_owned(),
        side: CommentSide::New,
        line,
        line_text: text.to_owned(),
        severity,
        body: body.to_owned(),
    };
    let agent = Actor::Agent {
        session_id: reviewer,
    };
    let ActionOutcome::ReviewCommentsChanged { comment_id, .. } = h
        .core
        .dispatch(
            agent,
            finding(
                2,
                "broken",
                CommentSeverity::Blocking,
                "Fix the broken case",
            ),
        )
        .unwrap()
    else {
        panic!("finding")
    };
    let report = |complete| Action::ReportReviewCoverage {
        session_id: reviewer,
        paths: vec![file.to_owned()],
        complete,
    };
    for (action, denial) in [
        (
            report(true),
            "Only the reviewing session can report its coverage.",
        ),
        (
            finding(2, "broken", CommentSeverity::Blocking, "Person finding"),
            "Only a reviewing agent can post findings.",
        ),
        (
            Action::UpdateReviewComment {
                comment_id,
                status: mergetray_core::review_comments::CommentProgress::Resolved,
                reply: Some("Fixed".to_owned()),
            },
            "Only an agent session can update a review comment here.",
        ),
    ] {
        assert_eq!(h.dispatch(action).unwrap_err().to_string(), denial);
    }
    let missing = h.core.dispatch(
        agent,
        Action::ReplyToReviewComment {
            comment_id: mergetray_core::ids::ReviewCommentId::generate(),
            body: "Reply to a missing comment".to_owned(),
        },
    );
    assert!(matches!(missing, Err(CoreError::NotFound { .. })));
    let _reported = h.core.dispatch(agent, report(true)).unwrap();
    let answer = |waiting: &mergetray_core::queries::SessionDetail| {
        h.dispatch(Action::AnswerSessionQuestion {
            approval_id: waiting
                .approvals
                .iter()
                .find(|a| a.status == mergetray_core::sessions::ApprovalStatus::Pending)
                .unwrap()
                .id,
            answers: std::collections::BTreeMap::from([(
                "choice".to_owned(),
                vec!["Simple".to_owned()],
            )]),
        })
        .unwrap()
    };
    let _answer = answer(&waiting);
    let _idle = h.wait_for_state(reviewer, SessionState::Idle);
    assert_eq!(settled(&h, &first).status, WorkflowRunStatus::Succeeded);
    let code = || {
        h.core
            .stream_code(stream, CodeScope::Branch)
            .unwrap()
            .unwrap()
    };
    let prior = code().reviews.remove(0);
    task(&h, RuleId::LocalCommentsOpen, "reply fix assessment");
    let fix = start(
        &h,
        default(&h, RuleId::LocalCommentsOpen).definition.id,
        stream,
        SessionProvider::Codex,
    );
    assert_eq!(settled(&h, &fix).status, WorkflowRunStatus::Failed);
    std::fs::write(path.join(file), "keep\nfixed\ntail\n").unwrap();
    std::fs::write(path.join("removed.ts"), "prefix\nkeep\n").unwrap();
    let _resolved = h
        .dispatch(Action::SetReviewCommentStatus {
            comment_id,
            status: CommentStatus::Resolved,
        })
        .unwrap();
    let index = git_output(&path, &["diff", "--cached"]);
    task(
        &h,
        RuleId::PrAgentReReviewNeeded,
        "ask Saved review instructions",
    );
    let rereview_workflow = default(&h, RuleId::PrAgentReReviewNeeded).definition.id;
    let second = start(&h, rereview_workflow, stream, SessionProvider::Codex);
    let _pass = h.core.run_workflows();
    assert_eq!(session(&current(&h, &second)), reviewer);
    let waiting = h.wait_for_state(reviewer, SessionState::WaitingForInput);
    assert!(review_patch(ReviewComparison::PreviousReview, "removed.ts").contains("\n-remove\n"));
    let snapshot = waiting.summary.session.task.as_ref().unwrap();
    let prompt = serde_json::to_value(snapshot).unwrap()["snapshot"]["prompt"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(prompt.contains("Saved review instructions"));
    assert!(prompt.contains(prior.snapshot.as_ref().unwrap()));
    assert!(prompt.contains("Fix the broken case"));
    let evidence = serde_json::to_value(code().reviews).unwrap();
    assert_eq!(evidence[2]["previousReviewId"], json!(prior.id));
    assert_ne!(evidence[2]["snapshot"], evidence[0]["snapshot"]);
    assert_ne!(evidence[2]["turnId"], evidence[0]["turnId"]);
    assert_eq!(git_output(&path, &["diff", "--cached"]), index);
    let unchanged = h
        .core
        .dispatch(agent, finding(1, "keep", CommentSeverity::Nit, "A new nit"));
    assert!(unchanged.unwrap_err().to_string().contains("unchanged"));
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    let _removed = h
        .core
        .dispatch(
            agent,
            Action::AddReviewFinding {
                stream_id: stream,
                path: "removed.ts".to_owned(),
                side: CommentSide::Old,
                line: 2,
                line_text: "remove".to_owned(),
                severity: CommentSeverity::Suggestion,
                body: "Explain the removed behavior".to_owned(),
            },
        )
        .unwrap();
    let _new = h
        .core
        .dispatch(
            agent,
            finding(
                2,
                "fixed",
                CommentSeverity::Suggestion,
                "Improve the new code",
            ),
        )
        .unwrap();
    assert!(
        h.core
            .dispatch(
                agent,
                finding(
                    2,
                    "fixed",
                    CommentSeverity::Suggestion,
                    "Improve the new code"
                )
            )
            .is_err()
    );
    // A live edit after launch must not expand this round's pinned coverage.
    std::fs::write(path.join(file), "changed after launch\nfixed\ntail\n").unwrap();
    assert!(
        h.core
            .dispatch(
                agent,
                finding(1, "changed after launch", CommentSeverity::Nit, "Late nit")
            )
            .is_err()
    );
    let _blocking = h
        .core
        .dispatch(
            agent,
            finding(
                3,
                "tail",
                CommentSeverity::Blocking,
                "Missed broken behavior",
            ),
        )
        .unwrap();
    assert!(h.core.dispatch(agent, report(true)).is_err());
    let verify = |reply: &str| {
        serde_json::from_value(json!({
            "type":"update_review_comment", "commentId":comment_id, "status":"open", "reply":reply,
        }))
        .unwrap()
    };
    assert!(h.core.dispatch(agent, verify(" ")).is_err());
    let _verified = h
        .core
        .dispatch(agent, verify("The fix still misses an edge case."))
        .unwrap();
    let _reported = h.core.dispatch(agent, report(true)).unwrap();
    let _answer = answer(&waiting);
    let _idle = h.wait_for_state(reviewer, SessionState::Idle);
    assert_eq!(settled(&h, &second).status, WorkflowRunStatus::Succeeded);
    let saved = code();
    assert_eq!(saved.reviews.len(), 3);
    let evidence = serde_json::to_value(&saved.reviews).unwrap();
    assert_eq!(evidence[2]["verifiedCommentIds"], json!([comment_id]));
    assert_eq!(evidence[2]["findingCount"], 3);
    let comment = saved
        .files
        .iter()
        .flat_map(|file| &file.comments)
        .chain(&saved.unlisted_comments)
        .find(|c| c.id == comment_id)
        .unwrap();
    assert_eq!(comment.status, CommentStatus::Open);
    assert_eq!(
        comment.replies.last().unwrap().author,
        mergetray_core::review_comments::CommentAuthor::Agent {
            session_id: reviewer
        }
    );
    tasks::reopen(&mut h, &database);
    assert_eq!(
        serde_json::to_value(
            h.core
                .stream_code(stream, CodeScope::Branch)
                .unwrap()
                .unwrap()
                .reviews
        )
        .unwrap(),
        evidence
    );
}

/// The person-started rule a workflow's button answers.
fn button_rule(workflow: &Workflow) -> Option<RuleId> {
    workflow
        .definition
        .nodes
        .iter()
        .find_map(|node| match &node.body {
            NodeBody::Trigger {
                source: WorkflowTriggerSource::PersonStarted { rule },
                ..
            } => Some(*rule),
            _ => None,
        })
}
