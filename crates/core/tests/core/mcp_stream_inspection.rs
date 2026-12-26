//! MCP stream inspection, Git/worktree & PR facts, PR sync, and local/PR review rounds.

use mergetray_core::actions::{Action, ActionOutcome, ActionStatus, Actor, ActorKind};
use mergetray_core::external_actions::ControlServer;
use mergetray_core::ids::{CodeReviewId, SessionId, StreamId};
use mergetray_core::prompts::AgentTask;
use mergetray_core::pulls::{CheckRun, ChecksState, ReviewDecision, ReviewThread};
use mergetray_core::review_comments::CommentSide;
use mergetray_core::sessions::{ApprovalLevel, ExecutionPolicy, SessionProvider, SessionState};
use mergetray_core::settings::{SessionAction, SessionReuse};
use mergetray_core::time::Clock;
use serde_json::{Value, json};

use super::external_actions::{body, mcp_request, read_thread_token, tool};
use super::*;

fn tool_names(socket: &Path, token: &str) -> Vec<String> {
    let listed = mcp_request(
        socket,
        token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    listed
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{listed}"))
        .iter()
        .map(|entry| entry["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies stream details and read-only context/review-comment scoping across own, descendant, outside, and WorktreeOnly callers"
)]
fn mcp_stream_details_and_scoped_context_and_review_reads() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("inspect-repo-a");
    let repo_b = h.register_clone("inspect-repo-b");

    let root = h.create("Coordinator", Some(repo_a.repository), None);
    let child = h.create("Delegated work", Some(repo_a.repository), Some(root));
    let outside = h.create("Other repo stream", Some(repo_b.repository), None);

    // Give child a linked issue, context doc edits, context comment, review comment, session, and PR.
    let issue = IssueRef {
        repo: RepoRef {
            owner: "acme".to_owned(),
            name: "widgets".to_owned(),
        },
        number: 42,
    };
    let _previous = h.github.issues.lock().unwrap().insert(
        issue.external_id(),
        IssueSnapshot {
            title: "Fix flaky auth".to_owned(),
            body: "Details here".to_owned(),
            url: "https://github.com/acme/widgets/issues/42".to_owned(),
            state: "open".to_owned(),
            author: Some("ana".to_owned()),
            labels: vec!["bug".to_owned()],
            comments: Vec::new(),
            reactions: Vec::new(),
            created_at: Some("2026-01-01T00:00:00Z".to_owned()),
            updated_at: "2026-01-01T00:00:00Z".to_owned(),
            fetched_at: h.clock.now(),
        },
    );
    let _linked = h
        .dispatch(Action::LinkSource {
            stream_id: child,
            source: SourceInput::GithubIssue { issue },
        })
        .unwrap();
    let _edited = h
        .dispatch(Action::EditContext {
            stream_id: child,
            base_revision: 0,
            markdown: "Child brief\n\n## Plan\nShip it.".to_owned(),
            reason: "Add plan".to_owned(),
        })
        .unwrap();
    let _commented = h
        .dispatch(Action::AddContextComment {
            stream_id: child,
            reply_to: None,
            section: Some("Plan".to_owned()),
            quote: Some("Ship it.".to_owned()),
            body: "Check edge cases.".to_owned(),
        })
        .unwrap();
    let child_pull = h.open_pr(child, "Delegated PR").unwrap();
    let _review_comment = h
        .dispatch(Action::AddReviewComment {
            stream_id: child,
            path: "work.txt".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "work".to_owned(),
            body: "Handle empty input.".to_owned(),
        })
        .unwrap();
    let (child_session, _) = h.start_session(child, "reply Child ready").unwrap();
    let _idle = h.wait_for_state(child_session.id, SessionState::Idle);

    // Give outside stream its own context doc, comment, and review comment.
    let _edited_out = h
        .dispatch(Action::EditContext {
            stream_id: outside,
            base_revision: 0,
            markdown: "Outside secret brief".to_owned(),
            reason: "Outside edit".to_owned(),
        })
        .unwrap();
    let _commented_out = h
        .dispatch(Action::AddContextComment {
            stream_id: outside,
            reply_to: None,
            section: None,
            quote: None,
            body: "Outside thread".to_owned(),
        })
        .unwrap();
    let _outside_review_comment = h
        .dispatch(Action::AddReviewComment {
            stream_id: outside,
            path: "secret.txt".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "secret".to_owned(),
            body: "Outside finding".to_owned(),
        })
        .unwrap();

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (coord, _) = h.start_session(root, "reply Coordinating").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle = h.wait_for_state(coord.id, SessionState::Idle);

    // Default (cross-stream off): coordinator reads own stream and child stream.
    let root_detail = body(&tool(&socket, &token, "get_stream", &json!({})));
    assert_eq!(root_detail["stream"]["id"], root.to_string());
    assert_eq!(root_detail["descendants"][0]["id"], child.to_string());

    let child_detail = body(&tool(
        &socket,
        &token,
        "get_stream",
        &json!({"streamId": child}),
    ));
    assert_eq!(child_detail["stream"]["id"], child.to_string());
    assert_eq!(child_detail["stream"]["title"], "Delegated work");
    assert!(
        child_detail["stream"]["intent"]
            .as_str()
            .unwrap()
            .contains("Ship it.")
    );
    assert_eq!(child_detail["ancestors"][0]["id"], root.to_string());
    assert_eq!(child_detail["links"].as_array().unwrap().len(), 1);
    assert!(child_detail["workflow"].is_object());
    assert_eq!(
        child_detail["sessions"][0]["session"]["id"],
        child_session.id.to_string()
    );
    assert!(
        child_detail["sessions"][0]["session"]
            .get("brief")
            .is_none()
    );
    assert!(child_detail["environment"]["environment"]["path"].is_string());
    assert_eq!(
        child_detail["pullRequest"]["number"],
        child_pull.snapshot.number
    );
    assert!(child_detail["pullRequest"]["fetchedAt"].is_number());

    // Scoped read-only context and review-comment tools work on child stream.
    let child_ctx = body(&tool(
        &socket,
        &token,
        "read_context",
        &json!({"streamId": child}),
    ));
    assert!(child_ctx["markdown"].as_str().unwrap().contains("Ship it."));
    let child_hist = body(&tool(
        &socket,
        &token,
        "context_history",
        &json!({"streamId": child, "limit": 5}),
    ));
    assert!(
        child_hist["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["reason"] == "Add plan")
    );
    let child_ctx_comments = body(&tool(
        &socket,
        &token,
        "list_context_comments",
        &json!({"streamId": child}),
    ));
    assert_eq!(
        child_ctx_comments["threads"][0]["comments"][0]["body"],
        "Check edge cases."
    );
    let child_rev_comments = body(&tool(
        &socket,
        &token,
        "list_review_comments",
        &json!({"streamId": child}),
    ));
    assert_eq!(child_rev_comments[0]["body"], "Handle empty input.");

    // Cross-stream off: outside stream is refused across all inspection tools.
    for (name, args) in [
        ("get_stream", json!({"streamId": outside})),
        ("read_context", json!({"streamId": outside})),
        ("context_history", json!({"streamId": outside})),
        ("list_context_comments", json!({"streamId": outside})),
        ("list_review_comments", json!({"streamId": outside})),
        ("list_reviews", json!({"streamId": outside})),
        ("get_stream", json!({"streamId": "not-a-uuid"})),
        ("get_stream", json!({"streamId": StreamId::generate()})),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
    }

    // Turn cross-stream access on: ordinary session can read outside stream.
    h.set_cross_stream_and_automation_mcp(true);
    let outside_detail = body(&tool(
        &socket,
        &token,
        "get_stream",
        &json!({"streamId": outside}),
    ));
    assert_eq!(outside_detail["stream"]["id"], outside.to_string());
    let outside_ctx = body(&tool(
        &socket,
        &token,
        "read_context",
        &json!({"streamId": outside}),
    ));
    assert_eq!(outside_ctx["markdown"], "Outside secret brief");
    let outside_hist = body(&tool(
        &socket,
        &token,
        "context_history",
        &json!({"streamId": outside}),
    ));
    assert!(
        outside_hist["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["reason"] == "Outside edit")
    );
    let outside_threads = body(&tool(
        &socket,
        &token,
        "list_context_comments",
        &json!({"streamId": outside}),
    ));
    assert_eq!(
        outside_threads["threads"][0]["comments"][0]["body"],
        "Outside thread"
    );
    let outside_comments = body(&tool(
        &socket,
        &token,
        "list_review_comments",
        &json!({"streamId": outside}),
    ));
    assert_eq!(outside_comments[0]["body"], "Outside finding");

    // WorktreeOnly session hides Ordinary stream/review-launch tools and refuses reading other streams
    // even when cross-stream MCP access is enabled, while still reading its own stream.
    let ActionOutcome::SessionStarted { session: auto, .. } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: root,
            prompt: "reply Auto".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    let auto_token = read_thread_token(&sessions::thread_start_params(&auto));
    let _idle = h.wait_for_state(auto.id, SessionState::Idle);

    let auto_tools = tool_names(&socket, &auto_token);
    for hidden in [
        "get_stream",
        "get_stream_git_status",
        "get_pull_request",
        "refresh_pull_request",
        "start_local_review",
        "re_review_pull_request",
    ] {
        assert!(
            !auto_tools.iter().any(|name| name == hidden),
            "WorktreeOnly must hide {hidden}: {auto_tools:?}"
        );
    }
    for (name, args) in [
        ("get_stream", json!({})),
        ("get_stream_git_status", json!({})),
        ("get_pull_request", json!({})),
        ("refresh_pull_request", json!({})),
        ("start_local_review", json!({})),
        ("read_context", json!({"streamId": child})),
        ("context_history", json!({"streamId": child})),
        ("list_context_comments", json!({"streamId": child})),
        ("list_review_comments", json!({"streamId": child})),
        ("list_reviews", json!({"streamId": child})),
        ("read_context", json!({"streamId": outside})),
    ] {
        let refused = tool(&socket, &auto_token, name, &args);
        assert_eq!(
            refused["result"]["isError"], true,
            "WorktreeOnly must refuse {name} {args}: {refused}"
        );
    }
    // Own-stream Session-scoped reads still work for WorktreeOnly.
    assert!(
        body(&tool(&socket, &auto_token, "read_context", &json!({})))
            .get("markdown")
            .is_some()
    );
    assert!(body(&tool(&socket, &auto_token, "list_reviews", &json!({})))["reviews"].is_array());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies git/worktree status, tracked PR facts, fresh PR sync, action log, and scope enforcement"
)]
fn mcp_git_status_pull_request_facts_and_fresh_sync() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("git-pr-a");
    let repo_b = h.register_clone("git-pr-b");

    let root = h.create("Root", Some(repo_a.repository), None);
    let child = h.create("Feature", Some(repo_a.repository), Some(root));
    let no_env = h.create("Idea", Some(repo_a.repository), Some(root));
    let outside = h.create("Outside PR", Some(repo_b.repository), None);

    let child_pr = h.open_pr(child, "Feature PR").unwrap();
    let outside_pr = h.open_pr(outside, "Outside PR").unwrap();

    // Populate checks and review threads on child PR.
    h.github
        .update_pull_request(child_pr.snapshot.number, |pr| {
            pr.review_decision = Some(ReviewDecision::ChangesRequested);
            pr.changes_requested_by = vec!["reviewer".to_owned()];
            pr.checks = ChecksSummary {
                state: ChecksState::Failing,
                passed: 1,
                failed: 1,
                pending: 0,
                failing: vec!["ci/test".to_owned()],
                runs: vec![
                    CheckRun {
                        name: "ci/build".to_owned(),
                        state: ChecksState::Passing,
                        url: Some("https://ci.example/1".to_owned()),
                    },
                    CheckRun {
                        name: "ci/test".to_owned(),
                        state: ChecksState::Failing,
                        url: Some("https://ci.example/2".to_owned()),
                    },
                ],
            };
            pr.unresolved_threads = 1;
            pr.review_threads = vec![
                ReviewThread {
                    id: Some("PRRT_open".to_owned()),
                    resolved: false,
                    outdated: false,
                    path: Some("work.txt".to_owned()),
                    line: Some(1),
                    side: Some(CommentSide::New),
                    author: Some("reviewer".to_owned()),
                    body: "Please handle errors.".to_owned(),
                    url: None,
                    created_at: "2026-01-01T00:00:00Z".to_owned(),
                    comments: 1,
                    thread_comments: Vec::new(),
                    comments_complete: true,
                    review_id: None,
                    diff_hunk: String::new(),
                },
                ReviewThread {
                    id: Some("PRRT_resolved".to_owned()),
                    resolved: true,
                    outdated: false,
                    path: Some("work.txt".to_owned()),
                    line: Some(2),
                    side: Some(CommentSide::New),
                    author: Some("reviewer".to_owned()),
                    body: "Already addressed.".to_owned(),
                    url: None,
                    created_at: "2026-01-01T00:00:00Z".to_owned(),
                    comments: 1,
                    thread_comments: Vec::new(),
                    comments_complete: true,
                    review_id: None,
                    diff_hunk: String::new(),
                },
            ];
        });
    let _synced = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: child_pr.id,
        })
        .unwrap();

    // Create a local commit plus staged, unstaged, and untracked changes in child worktree.
    let child_env = h.environment(child);
    let child_path = Path::new(&child_env.path);
    std::fs::write(child_path.join("work.txt"), "initial\n").unwrap();
    git(child_path, &["add", "work.txt"]);
    let _committed = commit(child_path, "Add work.txt");
    std::fs::write(child_path.join("staged.txt"), "staged\n").unwrap();
    git(child_path, &["add", "staged.txt"]);
    std::fs::write(child_path.join("work.txt"), "modified\n").unwrap();
    std::fs::write(child_path.join("untracked.txt"), "new\n").unwrap();

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (coord, _) = h.start_session(root, "reply Inspecting").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle = h.wait_for_state(coord.id, SessionState::Idle);

    // Git status on child stream reflects staged, unstaged, untracked, branch, head, commits.
    let git_status = body(&tool(
        &socket,
        &token,
        "get_stream_git_status",
        &json!({"streamId": child}),
    ));
    assert_eq!(git_status["streamId"], child.to_string());
    assert_eq!(git_status["branch"], child_env.branch);
    assert_eq!(git_status["health"]["state"], "ready");
    assert_eq!(git_status["dirty"], true);
    assert_eq!(git_status["staged"], json!(["staged.txt"]));
    assert_eq!(git_status["unstaged"], json!(["work.txt"]));
    assert_eq!(git_status["untracked"], json!(["untracked.txt"]));
    assert_eq!(git_status["changedPaths"], 3);
    assert_eq!(git_status["localReviewError"], Value::Null);
    assert!(git_status["commitsAheadOfBase"].as_u64().unwrap() >= 1);
    assert!(git_status["unpushedCommits"].as_u64().unwrap() >= 1);
    assert!(
        git_status["head"]
            .as_str()
            .is_some_and(|sha| sha.len() >= 7)
    );
    assert!(git_status["checkedAt"].is_number());

    // Stream without an environment returns environment: null cleanly.
    let no_env_status = body(&tool(
        &socket,
        &token,
        "get_stream_git_status",
        &json!({"streamId": no_env}),
    ));
    assert_eq!(no_env_status["environment"], Value::Null);
    let no_pr = body(&tool(
        &socket,
        &token,
        "get_pull_request",
        &json!({"streamId": no_env}),
    ));
    assert_eq!(no_pr["pullRequest"], Value::Null);

    // Tracked PR facts include checks runs, review threads, and fetchedAt.
    let pr_facts = body(&tool(
        &socket,
        &token,
        "get_pull_request",
        &json!({"streamId": child}),
    ));
    let pr = &pr_facts["pullRequest"];
    assert_eq!(pr["number"], child_pr.snapshot.number);
    assert_eq!(pr["checks"]["state"], "failing");
    assert_eq!(pr["checks"]["runs"].as_array().unwrap().len(), 2);
    assert_eq!(pr["reviewThreads"].as_array().unwrap().len(), 2);
    let fetched_before = pr["fetchedAt"].as_i64().unwrap();

    // Filtering out resolved threads works.
    let unresolved_only = body(&tool(
        &socket,
        &token,
        "get_pull_request",
        &json!({"streamId": child, "includeResolvedThreads": false}),
    ));
    assert_eq!(
        unresolved_only["pullRequest"]["reviewThreads"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        unresolved_only["pullRequest"]["reviewThreads"][0]["id"],
        "PRRT_open"
    );

    // Advance clock and update GitHub state, then request a fresh PR sync via MCP.
    h.clock.advance_millis(5_000);
    h.github
        .update_pull_request(child_pr.snapshot.number, |pr| {
            pr.checks = ChecksSummary {
                state: ChecksState::Passing,
                passed: 2,
                failed: 0,
                pending: 0,
                failing: Vec::new(),
                runs: vec![
                    CheckRun {
                        name: "ci/build".to_owned(),
                        state: ChecksState::Passing,
                        url: Some("https://ci.example/1".to_owned()),
                    },
                    CheckRun {
                        name: "ci/test".to_owned(),
                        state: ChecksState::Passing,
                        url: Some("https://ci.example/2".to_owned()),
                    },
                ],
            };
        });
    let synced = body(&tool(
        &socket,
        &token,
        "refresh_pull_request",
        &json!({"streamId": child}),
    ));
    assert_eq!(synced["pullRequest"]["checks"]["state"], "passing");
    assert!(synced["pullRequest"]["fetchedAt"].as_i64().unwrap() > fetched_before);
    assert!(
        synced["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["type"] == "checks_passed"),
        "{synced}"
    );
    let action = h.log("refresh_pull_request").remove(0);
    assert_eq!(action.actor, ActorKind::Agent);
    assert_eq!(action.actor_session_id, Some(coord.id));
    assert_eq!(action.status, ActionStatus::Succeeded);

    // Refreshing a stream without a PR fails cleanly.
    let no_pr_refresh = tool(
        &socket,
        &token,
        "refresh_pull_request",
        &json!({"streamId": no_env}),
    );
    assert_eq!(no_pr_refresh["result"]["isError"], true);

    // Outside stream is refused when cross-stream MCP access is off (both MCP and direct dispatch).
    for (name, args) in [
        ("get_stream_git_status", json!({"streamId": outside})),
        ("get_pull_request", json!({"streamId": outside})),
        ("refresh_pull_request", json!({"streamId": outside})),
    ] {
        let refused = tool(&socket, &token, name, &args);
        assert_eq!(refused["result"]["isError"], true, "{name}: {refused}");
    }
    let direct_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: coord.id,
            },
            Action::RefreshPullRequest {
                pull_request_id: outside_pr.id,
            },
        )
        .unwrap_err();
    assert!(
        direct_denied.to_string().contains("Settings"),
        "{direct_denied}"
    );

    // Turn cross-stream access on: outside stream git status, PR facts, and refresh succeed.
    h.set_cross_stream_and_automation_mcp(true);
    let outside_git = body(&tool(
        &socket,
        &token,
        "get_stream_git_status",
        &json!({"streamId": outside}),
    ));
    assert_eq!(outside_git["streamId"], outside.to_string());
    let outside_refreshed = body(&tool(
        &socket,
        &token,
        "refresh_pull_request",
        &json!({"streamId": outside}),
    ));
    assert_eq!(
        outside_refreshed["pullRequest"]["number"],
        outside_pr.snapshot.number
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test covers initial local review, findings, re-review preserving snapshots and history, session reuse, and policy boundaries"
)]
fn mcp_local_reviews_and_re_reviews_preserve_findings_snapshots_and_history() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("mcp-local-review");
    let other_repo = h.register_clone("mcp-local-review-other");

    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Implementation", Some(fixture.repository), Some(root));
    let outside = h.create("Outside", Some(other_repo.repository), None);

    // Prepare child worktree with a local change.
    let _env = h
        .dispatch(Action::EnsureEnvironment { stream_id: child })
        .unwrap();
    let child_env = h.environment(child);
    let child_path = Path::new(&child_env.path);
    std::fs::write(child_path.join("app.rs"), "fn broken() { panic!(); }\n").unwrap();
    let _outside_env = h
        .dispatch(Action::EnsureEnvironment { stream_id: outside })
        .unwrap();
    let outside_path = PathBuf::from(h.environment(outside).path);
    std::fs::write(outside_path.join("outside.rs"), "fn other() {}\n").unwrap();

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (coord, _) = h.start_session(root, "reply Coordinating").unwrap();
    let coord_token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle = h.wait_for_state(coord.id, SessionState::Idle);

    // Round 1: initiate local review on child stream via MCP.
    let round1_resp = body(&tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child, "provider": "codex"}),
    ));
    assert_eq!(round1_resp["streamId"], child.to_string());
    assert_eq!(round1_resp["isReReview"], false);
    let review1_session_id = SessionId::parse(round1_resp["sessionId"].as_str().unwrap()).unwrap();
    let review1_id = CodeReviewId::parse(round1_resp["review"]["id"].as_str().unwrap()).unwrap();
    let review1_snapshot = round1_resp["review"]["snapshot"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(round1_resp["review"]["previousReviewId"], Value::Null);
    assert_eq!(
        git_output(
            child_path,
            &["rev-parse", &format!("refs/mergetray/reviews/{review1_id}")]
        ),
        review1_snapshot
    );
    let start_action = h.log("start_local_review").remove(0);
    assert_eq!(start_action.actor, ActorKind::Agent);
    assert_eq!(start_action.actor_session_id, Some(coord.id));
    assert_eq!(start_action.status, ActionStatus::Succeeded);

    // Wait for round 1 session to become idle (fake codex replies and finishes), then record a finding
    // and check review inspection. First let's verify active-review posting by creating a review finding
    // during an active turn via a human-added or session-added comment — let's use a second round or
    // wait for round 1 and inspect `list_reviews`!
    let _idle1 = h.wait_for_state(review1_session_id, SessionState::Idle);

    // Add a local review comment and resolve/reply history to verify preservation across rounds.
    let ActionOutcome::ReviewCommentsChanged {
        comment_id: finding_id,
        ..
    } = h
        .dispatch(Action::AddReviewComment {
            stream_id: child,
            path: "app.rs".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: "fn broken() { panic!(); }".to_owned(),
            body: "Avoid panic in production.".to_owned(),
        })
        .unwrap()
    else {
        panic!("expected comment");
    };
    let _reply = h
        .dispatch(Action::ReplyToReviewComment {
            comment_id: finding_id,
            body: "Will replace with Result.".to_owned(),
        })
        .unwrap();

    let rounds_after_1 = body(&tool(
        &socket,
        &coord_token,
        "list_reviews",
        &json!({"streamId": child}),
    ));
    assert_eq!(rounds_after_1["reviews"].as_array().unwrap().len(), 1);
    assert_eq!(rounds_after_1["reviews"][0]["id"], review1_id.to_string());
    assert_eq!(rounds_after_1["reviews"][0]["snapshot"], review1_snapshot);
    assert_eq!(rounds_after_1["commentsSummary"]["open"], 1);

    // Modify code in child worktree to fix the finding, then run Round 2 (local re-review) via MCP.
    std::fs::write(
        child_path.join("app.rs"),
        "fn fixed() -> Result<(), ()> { Ok(()) }\n",
    )
    .unwrap();

    // Enable session reuse for LocalReview to also verify reused-session re-review keeps previousReviewId!
    let mut settings = h.core.settings().unwrap();
    settings.session_reuse.push(SessionReuse {
        repository_id: Some(fixture.repository),
        action: SessionAction::LocalReview,
    });
    let _saved = h.dispatch(Action::SetSettings { settings }).unwrap();

    let round2_resp = body(&tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child, "provider": "codex"}),
    ));
    assert_eq!(round2_resp["streamId"], child.to_string());
    assert_eq!(round2_resp["isReReview"], true);
    assert_eq!(round2_resp["reusedSession"], true);
    assert_eq!(round2_resp["sessionId"], review1_session_id.to_string());
    let review2_id = CodeReviewId::parse(round2_resp["review"]["id"].as_str().unwrap()).unwrap();
    let review2_snapshot = round2_resp["review"]["snapshot"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(review2_id, review1_id);
    assert_ne!(review2_snapshot, review1_snapshot);
    assert_eq!(
        round2_resp["review"]["previousReviewId"],
        review1_id.to_string()
    );
    assert!(
        round2_resp["review"]["commentIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == &json!(finding_id))
    );
    // Both pinned snapshot refs are preserved in Git!
    assert_eq!(
        git_output(
            child_path,
            &["rev-parse", &format!("refs/mergetray/reviews/{review1_id}")]
        ),
        review1_snapshot
    );
    assert_eq!(
        git_output(
            child_path,
            &["rev-parse", &format!("refs/mergetray/reviews/{review2_id}")]
        ),
        review2_snapshot
    );
    let _idle2 = h.wait_for_state(review1_session_id, SessionState::Idle);

    // Inspecting rounds and comments shows both rounds and preserves the earlier finding & reply history.
    let rounds_after_2 = body(&tool(
        &socket,
        &coord_token,
        "list_reviews",
        &json!({"streamId": child}),
    ));
    assert_eq!(rounds_after_2["reviews"].as_array().unwrap().len(), 2);
    assert_eq!(
        rounds_after_2["reviews"][1]["previousReviewId"],
        review1_id.to_string()
    );
    let comments = body(&tool(
        &socket,
        &coord_token,
        "list_review_comments",
        &json!({"streamId": child}),
    ));
    assert_eq!(comments[0]["id"], finding_id.to_string());
    assert_eq!(
        comments[0]["replies"][0]["body"],
        "Will replace with Result."
    );

    // With cross-stream reads ON and cross-stream orchestration OFF, start_local_review MUST refuse outside streams.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
    });
    let outside_denied = tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": outside}),
    );
    assert_eq!(
        outside_denied["result"]["isError"], true,
        "{outside_denied}"
    );

    // Turning cross-stream orchestration ON lets the coordinator launch a local review on out-of-tree streams
    // (such as a top-level stream created in another repository), while still refusing Full access.
    h.update_settings(|s| {
        s.allow_cross_stream_orchestration_mcp = true;
    });
    let outside_full_access = tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": outside, "provider": "codex", "approvalLevel": "codex_full_access"}),
    );
    assert_eq!(
        outside_full_access["result"]["isError"], true,
        "{outside_full_access}"
    );
    let outside_review = body(&tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": outside, "provider": "codex"}),
    ));
    assert_eq!(outside_review["streamId"], outside.to_string());
    assert_eq!(outside_review["isReReview"], false);
    let outside_review_session_id =
        SessionId::parse(outside_review["sessionId"].as_str().unwrap()).unwrap();
    let _idle_outside = h.wait_for_state(outside_review_session_id, SessionState::Idle);

    // Explicit FullAccess MUST be refused.
    let full_access_denied = tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child, "provider": "codex", "approvalLevel": "codex_full_access"}),
    );
    assert_eq!(
        full_access_denied["result"]["isError"], true,
        "{full_access_denied}"
    );
    let direct_full_access = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: coord.id,
            },
            Action::StartLocalReview {
                stream_id: child,
                provider: SessionProvider::Codex,
                model: None,
                effort: None,
                approval_level: Some(ApprovalLevel::CodexFullAccess),
            },
        )
        .unwrap_err();
    assert!(
        direct_full_access
            .to_string()
            .contains("cannot take this action"),
        "{direct_full_access}"
    );

    // Unknown model MUST be refused.
    let bad_model = tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child, "provider": "codex", "model": "does-not-exist"}),
    );
    assert_eq!(bad_model["result"]["isError"], true, "{bad_model}");

    // WorktreeOnly sessions cannot start local reviews even via direct Core::dispatch.
    let ActionOutcome::SessionStarted { session: auto, .. } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: root,
            prompt: "reply Auto".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    let _idle_auto = h.wait_for_state(auto.id, SessionState::Idle);
    let auto_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: auto.id,
            },
            Action::StartLocalReview {
                stream_id: child,
                provider: SessionProvider::Codex,
                model: None,
                effort: None,
                approval_level: None,
            },
        )
        .unwrap_err();
    assert!(
        auto_denied.to_string().contains("automatic step"),
        "{auto_denied}"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies Codex and Antigravity WorktreeOnly local review task definitions"
)]
fn mcp_start_local_review_respects_non_ordinary_task_definition_policy() {
    let h = harness();
    let fixture = h.register_clone("non-ordinary-review");
    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Child work", Some(fixture.repository), Some(root));
    let _child_env = h
        .dispatch(Action::EnsureEnvironment { stream_id: child })
        .unwrap();
    let child_path = PathBuf::from(h.environment(child).path);
    std::fs::write(child_path.join("change.txt"), "review me\n").unwrap();

    // Update the built-in local review task definition to WorktreeOnly.
    let existing = h
        .core
        .task_catalog()
        .unwrap()
        .definitions
        .into_iter()
        .find(|def| def.id.to_string() == "00000000-0000-7000-8000-000000000005")
        .expect("built-in local review task definition");
    let _saved = h
        .dispatch(Action::SaveTaskDefinition {
            id: Some(existing.id),
            expected_revision: Some(existing.revision),
            name: existing.name,
            template: "reply WorktreeOnly review\nwhoami".to_owned(),
            parameters: existing.parameters,
            result_schema: existing.result_schema,
            execution_policy: ExecutionPolicy::WorktreeOnly,
        })
        .unwrap();

    let socket = h.worktrees.path().join("non-ordinary.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    // 1. Codex caller omitting approvalLevel should NOT inherit CodexAuto into WorktreeOnly.
    let (coord, _) = h.start_session(root, "reply Coordinator").unwrap();
    let coord_token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle_coord = h.wait_for_state(coord.id, SessionState::Idle);

    let started = body(&tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child}),
    ));
    let review_session_id = SessionId::parse(started["sessionId"].as_str().unwrap()).unwrap();
    let review_session = h.session(review_session_id).summary.session;
    assert_eq!(
        review_session.execution_policy,
        ExecutionPolicy::WorktreeOnly
    );
    assert_eq!(review_session.approval_level, None);
    let _idle_review = h.wait_for_state(review_session_id, SessionState::Idle);

    // Explicit approvalLevel invalid for WorktreeOnly Codex is rejected.
    let invalid_explicit = tool(
        &socket,
        &coord_token,
        "start_local_review",
        &json!({"streamId": child, "provider": "codex", "approvalLevel": "codex_auto"}),
    );
    assert_eq!(
        invalid_explicit["result"]["isError"], true,
        "{invalid_explicit}"
    );

    // 2. Antigravity caller with AntigravityFullAccess and allow_automatic_full_access=false
    //    must NOT inherit AntigravityFullAccess into a WorktreeOnly local review.
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    h.set_automatic_full_access(false);
    let agy_root = h.create("Agy Coordinator", Some(fixture.repository), None);
    let agy_child = h.create("Agy Child", Some(fixture.repository), Some(agy_root));
    let _agy_child_env = h
        .dispatch(Action::EnsureEnvironment {
            stream_id: agy_child,
        })
        .unwrap();
    let agy_child_path = PathBuf::from(h.environment(agy_child).path);
    std::fs::write(agy_child_path.join("agy.txt"), "review agy\n").unwrap();

    let ActionOutcome::SessionStarted {
        session: agy_coord, ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: Some(ApprovalLevel::AntigravityFullAccess),
            execution_policy: ExecutionPolicy::Ordinary,
            provider: SessionProvider::Antigravity,
            stream_id: agy_root,
            prompt: "echo".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: Some("fake-gemini".into()),
            effort: Some("low".into()),
        })
        .unwrap()
    else {
        panic!("expected Antigravity SessionStarted");
    };
    let _idle_agy = h.wait_for_state(agy_coord.id, SessionState::Idle);

    let ActionOutcome::SessionStarted {
        session: agy_review,
        ..
    } = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: agy_coord.id,
            },
            Action::StartLocalReview {
                stream_id: agy_child,
                provider: SessionProvider::Antigravity,
                model: Some("fake-gemini".into()),
                effort: Some("low".into()),
                approval_level: None,
            },
        )
        .unwrap()
    else {
        panic!("expected Antigravity review SessionStarted");
    };
    assert_eq!(agy_review.execution_policy, ExecutionPolicy::WorktreeOnly);
    assert_eq!(agy_review.approval_level, None);
}

fn setup_pr_review_session(
    h: &Harness,
    fixture: &CloneFixture,
    stream: StreamId,
    branch: &str,
    title: &str,
) -> (u32, SessionId) {
    git(&fixture.seed, &["checkout", "-q", "-b", branch]);
    let sha = commit(&fixture.seed, title);
    git(&fixture.seed, &["push", "-q", "origin", branch]);
    let number = h.github.add_pull_request(branch, "main", title, false);
    h.github
        .update_pull_request(number, |pr| pr.head_sha.clone_from(&sha));
    let _attached = h
        .dispatch(Action::AttachPullRequest {
            stream_id: stream,
            number: Some(number),
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartAgentTask {
            stream_id: stream,
            task: AgentTask::ReviewPullRequest { number },
            provider: SessionProvider::Codex,
            rows: 30,
            cols: 100,
        })
        .unwrap()
    else {
        panic!("expected PR review session");
    };
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    (number, session.id)
}

fn start_worktree_only_session(
    h: &Harness,
    stream_id: StreamId,
) -> mergetray_core::sessions::Session {
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id,
            prompt: "reply Auto".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    *session
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies pull request re-review on child and cross-stream targets plus policy boundaries"
)]
fn mcp_re_review_pull_request_updates_child_pr_review_and_enforces_tree_scope() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(true);
    let fixture = h.register_clone("mcp-pr-rereview");
    let other_fixture = h.register_clone("mcp-pr-rereview-other");

    let root = h.create("Coordinator", Some(fixture.repository), None);
    let child = h.create("Child PR", Some(fixture.repository), Some(root));
    let outside = h.create("Outside PR", Some(other_fixture.repository), None);

    let (number, pr_review_session_id) =
        setup_pr_review_session(&h, &fixture, child, "feat/review-me", "Review me");
    assert_eq!(h.session(pr_review_session_id).summary.turns, 1);

    let (other_number, outside_review_session_id) =
        setup_pr_review_session(&h, &other_fixture, outside, "feat/other", "Other PR");

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (coord, _) = h.start_session(root, "reply Coordinating PR").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle_coord = h.wait_for_state(coord.id, SessionState::Idle);

    // list_reviews surfaces the pullRequestReviewSessions so the coordinator can discover sessionId.
    let reviews = body(&tool(
        &socket,
        &token,
        "list_reviews",
        &json!({"streamId": child}),
    ));
    assert_eq!(
        reviews["pullRequestReviewSessions"][0]["sessionId"],
        pr_review_session_id.to_string()
    );
    assert_eq!(
        reviews["pullRequestReviewSessions"][0]["pullRequestNumber"],
        number
    );

    // Push a follow-up commit to the PR branch on origin & fake GitHub.
    git(&fixture.seed, &["checkout", "-q", "feat/review-me"]);
    let latest_sha = commit(&fixture.seed, "address review feedback");
    git(&fixture.seed, &["push", "-q", "origin", "feat/review-me"]);
    h.github
        .update_pull_request(number, |pr| pr.head_sha.clone_from(&latest_sha));

    // Re-review the child PR via MCP.
    let rereview = body(&tool(
        &socket,
        &token,
        "re_review_pull_request",
        &json!({"sessionId": pr_review_session_id}),
    ));
    assert_eq!(rereview["streamId"], child.to_string());
    assert_eq!(rereview["sessionId"], pr_review_session_id.to_string());
    assert_eq!(rereview["pullRequestNumber"], number);
    assert_eq!(rereview["headSha"], latest_sha);

    let _idle_again = h.wait_for_state(pr_review_session_id, SessionState::Idle);
    assert_eq!(h.session(pr_review_session_id).summary.turns, 2);
    let child_path = PathBuf::from(h.environment(child).path);
    assert_eq!(git_output(&child_path, &["rev-parse", "HEAD"]), latest_sha);

    let action = h.log("re_review_pull_request").remove(0);
    assert_eq!(action.actor, ActorKind::Agent);
    assert_eq!(action.actor_session_id, Some(coord.id));
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert!(
        h.log("pull_latest").is_empty(),
        "re_review_pull_request must not log a pull_latest under Actor::Automation"
    );

    // Outside stream PR review session is refused when cross-stream orchestration is OFF (even with cross-stream reads ON).
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_cross_stream_orchestration_mcp = false;
    });
    let outside_denied = tool(
        &socket,
        &token,
        "re_review_pull_request",
        &json!({"sessionId": outside_review_session_id}),
    );
    assert_eq!(
        outside_denied["result"]["isError"], true,
        "{outside_denied}"
    );

    // Turning cross-stream orchestration ON allows re-reviewing an out-of-tree PR review session.
    h.update_settings(|s| {
        s.allow_cross_stream_orchestration_mcp = true;
    });
    git(&other_fixture.seed, &["checkout", "-q", "feat/other"]);
    let other_latest_sha = commit(&other_fixture.seed, "address outside PR feedback");
    git(&other_fixture.seed, &["push", "-q", "origin", "feat/other"]);
    h.github.update_pull_request(other_number, |pr| {
        pr.head_sha.clone_from(&other_latest_sha);
    });
    let outside_rereview = body(&tool(
        &socket,
        &token,
        "re_review_pull_request",
        &json!({"sessionId": outside_review_session_id}),
    ));
    assert_eq!(outside_rereview["streamId"], outside.to_string());
    assert_eq!(
        outside_rereview["sessionId"],
        outside_review_session_id.to_string()
    );
    assert_eq!(outside_rereview["pullRequestNumber"], other_number);
    assert_eq!(outside_rereview["headSha"], other_latest_sha);
    let _idle_outside_pr = h.wait_for_state(outside_review_session_id, SessionState::Idle);

    // Non-review session is refused.
    let non_review_denied = tool(
        &socket,
        &token,
        "re_review_pull_request",
        &json!({"sessionId": coord.id}),
    );
    assert_eq!(
        non_review_denied["result"]["isError"], true,
        "{non_review_denied}"
    );

    // WorktreeOnly sessions cannot trigger PR re-reviews via direct Core::dispatch.
    let auto = start_worktree_only_session(&h, root);
    let _idle_auto = h.wait_for_state(auto.id, SessionState::Idle);
    let auto_denied = h
        .core
        .dispatch(
            Actor::Agent {
                session_id: auto.id,
            },
            Action::ReReviewPullRequest {
                session_id: pr_review_session_id,
            },
        )
        .unwrap_err();
    assert!(
        auto_denied.to_string().contains("automatic step"),
        "{auto_denied}"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "verifies list_streams and list_workflow_targets across permission combinations and filters"
)]
fn mcp_list_streams_and_workflow_targets_respect_cross_stream_reads() {
    let h = harness();
    h.set_cross_stream_and_automation_mcp(false);
    let repo_a = h.register_clone("list-streams-repo-a");
    let repo_b = h.register_clone("list-streams-repo-b");

    let root = h.create("Coordinator", Some(repo_a.repository), None);
    let child = h.create("Open child", Some(repo_a.repository), Some(root));
    let grandchild = h.create("Open grandchild", Some(repo_a.repository), Some(child));
    let done_child = h.create("Done child", Some(repo_a.repository), Some(root));
    let outside = h.create("API root", Some(repo_b.repository), None);
    let outside_child = h.create("API sub-task", Some(repo_b.repository), Some(outside));

    let _done = h
        .dispatch(Action::SetAttention {
            stream_id: done_child,
            change: AttentionChange::Done,
        })
        .unwrap();

    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();

    let (coord, _) = h.start_session(root, "reply Listing").unwrap();
    let token = read_thread_token(&sessions::thread_start_params(&coord));
    let _idle = h.wait_for_state(coord.id, SessionState::Idle);

    // A: cross_stream_reads OFF, workflow_configuration OFF.
    let names = tool_names(&socket, &token);
    assert!(names.contains(&"list_streams".to_owned()), "{names:?}");
    assert!(
        !names.contains(&"list_workflow_targets".to_owned()),
        "{names:?}"
    );

    let tree_open = body(&tool(&socket, &token, "list_streams", &json!({})));
    let tree_open_ids: Vec<&str> = tree_open["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(tree_open_ids.contains(&root.to_string().as_str()));
    assert!(tree_open_ids.contains(&child.to_string().as_str()));
    assert!(tree_open_ids.contains(&grandchild.to_string().as_str()));
    assert!(!tree_open_ids.contains(&done_child.to_string().as_str()));
    assert!(!tree_open_ids.contains(&outside.to_string().as_str()));
    assert!(!tree_open_ids.contains(&outside_child.to_string().as_str()));

    let tree_all = body(&tool(
        &socket,
        &token,
        "list_streams",
        &json!({"includeClosed": true}),
    ));
    let tree_all_ids: Vec<&str> = tree_all["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(tree_all_ids.contains(&done_child.to_string().as_str()));
    assert!(!tree_all_ids.contains(&outside.to_string().as_str()));

    let tree_done = body(&tool(
        &socket,
        &token,
        "list_streams",
        &json!({"attention": "done"}),
    ));
    let tree_done_ids: Vec<&str> = tree_done["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(tree_done_ids, vec![done_child.to_string().as_str()]);

    let outside_parent_denied = tool(
        &socket,
        &token,
        "list_streams",
        &json!({"parentStreamId": outside}),
    );
    assert_eq!(
        outside_parent_denied["result"]["isError"], true,
        "{outside_parent_denied}"
    );

    let missing_parent_denied = tool(
        &socket,
        &token,
        "list_streams",
        &json!({"parentStreamId": StreamId::generate()}),
    );
    assert_eq!(
        missing_parent_denied["result"]["isError"], true,
        "{missing_parent_denied}"
    );

    let contradictory = tool(
        &socket,
        &token,
        "list_streams",
        &json!({"parentStreamId": root, "topLevelOnly": true}),
    );
    assert_eq!(contradictory["result"]["isError"], true, "{contradictory}");

    // B: cross_stream_reads OFF, workflow_configuration ON -> list_workflow_targets MUST NOT leak outside streams.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = false;
        s.allow_workflow_configuration_mcp = true;
    });
    let targets_scoped = body(&tool(&socket, &token, "list_workflow_targets", &json!({})));
    let target_ids: Vec<&str> = targets_scoped["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["stream"]["id"].as_str().unwrap())
        .collect();
    assert!(target_ids.contains(&root.to_string().as_str()));
    assert!(target_ids.contains(&child.to_string().as_str()));
    assert!(target_ids.contains(&grandchild.to_string().as_str()));
    assert!(!target_ids.contains(&outside.to_string().as_str()));
    assert!(!target_ids.contains(&outside_child.to_string().as_str()));

    // C: cross_stream_reads ON, workflow_configuration OFF -> coordinator can still discover cross-repo streams!
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_workflow_configuration_mcp = false;
    });
    let targets_denied = tool(&socket, &token, "list_workflow_targets", &json!({}));
    assert_eq!(
        targets_denied["result"]["isError"], true,
        "{targets_denied}"
    );

    let cross_repo = body(&tool(&socket, &token, "list_streams", &json!({})));
    let cross_repo_ids: Vec<&str> = cross_repo["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(cross_repo_ids.contains(&root.to_string().as_str()));
    assert!(cross_repo_ids.contains(&outside.to_string().as_str()));
    assert!(cross_repo_ids.contains(&outside_child.to_string().as_str()));
    assert!(!cross_repo_ids.contains(&done_child.to_string().as_str()));

    let repo_b_only = body(&tool(
        &socket,
        &token,
        "list_streams",
        &json!({"repositoryId": repo_b.repository}),
    ));
    let repo_b_ids: Vec<&str> = repo_b_only["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(repo_b_ids.len(), 2);
    assert!(repo_b_ids.contains(&outside.to_string().as_str()));
    assert!(repo_b_ids.contains(&outside_child.to_string().as_str()));

    let repo_b_roots = body(&tool(
        &socket,
        &token,
        "list_streams",
        &json!({"repositoryId": repo_b.repository, "topLevelOnly": true}),
    ));
    let repo_b_root_ids: Vec<&str> = repo_b_roots["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(repo_b_root_ids, vec![outside.to_string().as_str()]);

    let limited = body(&tool(&socket, &token, "list_streams", &json!({"limit": 1})));
    assert_eq!(limited["streams"].as_array().unwrap().len(), 1);
    assert!(limited["total"].as_u64().unwrap() > 1);
    assert_eq!(limited["truncated"], true);

    // D: cross_stream_reads ON, workflow_configuration ON -> list_workflow_targets returns all streams.
    h.update_settings(|s| {
        s.allow_cross_stream_reads_mcp = true;
        s.allow_workflow_configuration_mcp = true;
    });
    let targets_all = body(&tool(&socket, &token, "list_workflow_targets", &json!({})));
    let targets_all_ids: Vec<&str> = targets_all["streams"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["stream"]["id"].as_str().unwrap())
        .collect();
    assert!(targets_all_ids.contains(&outside.to_string().as_str()));

    // WorktreeOnly sessions cannot list streams.
    let auto = start_worktree_only_session(&h, root);
    let auto_token = read_thread_token(&sessions::thread_start_params(&auto));
    let _idle_auto = h.wait_for_state(auto.id, SessionState::Idle);
    assert!(!tool_names(&socket, &auto_token).contains(&"list_streams".to_owned()));
    let auto_denied = tool(&socket, &auto_token, "list_streams", &json!({}));
    assert_eq!(auto_denied["result"]["isError"], true, "{auto_denied}");
}
