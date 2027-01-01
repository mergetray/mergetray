//! An agent's local review, posted to the stream's pull request as a real
//! GitHub review, and its re-review after a push.

use mergetray_core::actions::{ActionStatus, ActorKind};
use mergetray_core::ids::{CodeReviewId, ReviewCommentId, SessionId};
use mergetray_core::time::Clock;
use mergetray_core::tools::github::ReviewEvent;

use super::*;

struct Fixture {
    h: Harness,
    _clone: CloneFixture,
    database: PathBuf,
    repository: RepositoryId,
    stream: StreamId,
    number: u32,
    session: SessionId,
}

fn fixture(name: &str) -> Fixture {
    let mut h = harness();
    let database = h.worktrees.path().join("agent-review.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone(name);
    let repository = fixture.repository;
    let stream = h.create("Gift cards", Some(repository), None);
    let number = h.open_pr(stream, "Gift cards").unwrap().snapshot.number;
    let path = PathBuf::from(h.environment(stream).path);
    let head = git_output(&path, &["rev-parse", "HEAD"]);
    h.github
        .update_pull_request(number, |pr| pr.head_sha = head);
    let pull_request_id = h.detail(stream).pull_request.unwrap().id;
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest { pull_request_id })
        .unwrap();
    Fixture {
        h,
        _clone: fixture,
        database,
        repository,
        stream,
        number,
        session: SessionId::generate(),
    }
}

impl Fixture {
    fn repository(&self) -> mergetray_core::domain::Repository {
        self.h
            .core
            .list_repositories()
            .unwrap()
            .into_iter()
            .find(|view| view.repository.id == self.repository)
            .unwrap()
            .repository
    }

    fn set_github_review_posting(&self, enabled: bool) -> Result<ActionOutcome, CoreError> {
        self.h
            .dispatch(Action::SetRepositoryPostAgentReviewsToGithub {
                repository_id: self.repository,
                enabled,
            })
    }

    fn enable_github_review_posting(&self) {
        let _saved = self.set_github_review_posting(true).unwrap();
    }
    /// Records a completed review of `head` by the agent, as its session would
    /// have, with `findings` as (path, line, severity, body, status).
    fn review(&self, head: &str, findings: &[(&str, u32, &str, &str, &str)]) -> CodeReviewId {
        let conn = rusqlite::Connection::open(&self.database).unwrap();
        let review = CodeReviewId::generate();
        let now = self.h.clock.now();
        let path = PathBuf::from(self.h.environment(self.stream).path);
        let tree = git_output(&path, &["write-tree"]);
        let _inserted = conn
            .execute(
                "INSERT INTO code_reviews(id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported)
                 VALUES (?1, ?2, ?3, ?4, ?6, 'completed', ?5, ?5, 1)",
                rusqlite::params![review, self.stream, self.session, head, now, tree],
            )
            .unwrap();
        for (path, line, severity, body, status) in findings {
            let _inserted = conn
                .execute(
                    "INSERT INTO review_comments(id, stream_id, path, side, line, line_text, author_session_id, body, status, created_at, updated_at, severity, review_id)
                     VALUES (?1, ?2, ?3, 'new', ?4, 'code', ?5, ?6, ?7, ?8, ?8, ?9, ?10)",
                    rusqlite::params![ReviewCommentId::generate(), self.stream, path, line, self.session, body, status, now, severity, review],
                )
                .unwrap();
        }
        review
    }

    fn resolve_locally(&self, body: &str) {
        let conn = rusqlite::Connection::open(&self.database).unwrap();
        let _updated = conn
            .execute(
                "UPDATE review_comments SET status = 'resolved', resolved_by = ?2 WHERE body = ?1",
                rusqlite::params![body, self.session.to_string()],
            )
            .unwrap();
    }

    fn head(&self) -> String {
        self.h
            .detail(self.stream)
            .pull_request
            .unwrap()
            .snapshot
            .head_sha
    }

    fn post(&self) -> Result<ActionOutcome, CoreError> {
        self.h.dispatch(Action::PostAgentReview {
            stream_id: self.stream,
        })
    }

    /// Reviews posted, oldest first.
    fn posted(&self) -> Vec<(bool, String)> {
        let mut posted: Vec<_> = self
            .h
            .detail(self.stream)
            .events
            .iter()
            .filter_map(|event| match &event.payload {
                EventPayload::AgentReviewPosted {
                    approved, head_sha, ..
                } => Some((*approved, head_sha.clone())),
                _ => None,
            })
            .collect();
        // The stream's events are newest first.
        posted.reverse();
        posted
    }
}

#[test]
fn a_review_with_blocking_comments_requests_changes_inline() {
    let f = fixture("agent-review-changes");
    f.enable_github_review_posting();
    f.h.github
        .update_pull_request(f.number, |pr| pr.viewer_is_author = false);
    let head = f.head();
    let _review = f.review(
        &head,
        &[
            (
                "src/cards.ts",
                4,
                "blocking",
                "Check the balance first.",
                "open",
            ),
            ("src/cards.ts", 9, "nit", "Rename this.", "open"),
            ("src/old.ts", 2, "blocking", "Already fixed.", "resolved"),
        ],
    );
    let _posted = f.post().unwrap();

    let reviews = f.h.github.reviews.lock().unwrap().clone();
    let [(number, review)] = reviews.as_slice() else {
        panic!("expected one review, got {reviews:?}");
    };
    assert_eq!(*number, f.number);
    assert_eq!(review.commit_id, head);
    assert_eq!(review.event, ReviewEvent::RequestChanges);
    assert!(
        review.body.contains("2 open comments (1 blocking)"),
        "{}",
        review.body
    );
    let inline: Vec<_> = review
        .comments
        .iter()
        .map(|c| (c.path.as_str(), c.line, c.body.lines().next().unwrap()))
        .collect();
    assert_eq!(
        inline,
        [
            ("src/cards.ts", 4, "**Blocking:** Check the balance first."),
            ("src/cards.ts", 9, "**Nit:** Rename this."),
        ]
    );
    assert_eq!(f.posted(), [(false, head)]);
    let entry = f.h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        ("post_agent_review", ActionStatus::Succeeded)
    );
    // The review is on GitHub now, so the page shows its threads.
    assert_eq!(
        f.h.detail(f.stream)
            .pull_request
            .unwrap()
            .snapshot
            .review_threads
            .len(),
        2
    );

    // The same review isn't posted twice.
    let _retried = f.post().unwrap();
    assert_eq!(f.h.github.reviews.lock().unwrap().len(), 1);

    // Closing a local comment is not a re-review verifying the fix.
    f.resolve_locally("Check the balance first.");
    let _report = f.h.core.sync_pull_requests();
    assert_eq!(
        f.h.detail(f.stream)
            .pull_request
            .unwrap()
            .snapshot
            .unresolved_threads,
        2
    );
}

#[test]
fn a_re_review_after_a_push_resolves_fixed_threads_and_approves() {
    let f = fixture("agent-review-again");
    f.enable_github_review_posting();
    f.h.github
        .update_pull_request(f.number, |pr| pr.viewer_is_author = false);
    let first = f.head();
    let _review = f.review(
        &first,
        &[(
            "src/cards.ts",
            4,
            "blocking",
            "Check the balance first.",
            "open",
        )],
    );
    let _posted = f.post().unwrap();

    // The fix is pushed, and the agent's re-review verifies it.
    let path = PathBuf::from(f.h.environment(f.stream).path);
    git(&path, &["commit", "--allow-empty", "-m", "Fix findings"]);
    let fixed = git_output(&path, &["rev-parse", "HEAD"]);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&fixed));
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    f.resolve_locally("Check the balance first.");
    let _again = f.review(&fixed, &[]);
    *f.h.github.resolve_failure.lock().unwrap() = true;
    assert!(f.post().is_err());
    assert_eq!(f.posted(), [(false, first.clone()), (true, fixed.clone())]);
    assert_eq!(
        f.h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
    *f.h.github.resolve_failure.lock().unwrap() = false;
    let report = f.h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");

    let reviews = f.h.github.reviews.lock().unwrap().clone();
    assert_eq!(reviews.len(), 2);
    let (_, second) = reviews.last().unwrap();
    assert_eq!(second.event, ReviewEvent::Approve);
    assert!(second.comments.is_empty());
    assert!(second.body.contains("No open comments"), "{}", second.body);
    let snapshot = f.h.detail(f.stream).pull_request.unwrap().snapshot;
    assert!(snapshot.review_threads.iter().all(|thread| thread.resolved));
    assert_eq!(f.posted(), [(false, first), (true, fixed)]);
}

#[test]
fn your_own_pull_request_gets_a_comment_review_and_sync_posts_it() {
    use mergetray_core::readiness::RuleId;
    let f = fixture("agent-review-sync");
    f.enable_github_review_posting();
    let rule = |f: &Fixture| f.h.detail(f.stream).summary.readiness;
    assert_eq!(rule(&f).rule, RuleId::PrAgentReviewNeeded);
    let head = f.head();
    let _review = f.review(&head, &[]);

    let _report = f.h.core.sync_pull_requests();
    // Agent approved, but GitHub still requires a person's review and no one is asked.
    let readiness = rule(&f);
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (RuleId::PrReviewNotRequested, "Request review on #1")
    );

    let reviews = f.h.github.reviews.lock().unwrap().clone();
    let [(_, review)] = reviews.as_slice() else {
        panic!("expected one review, got {reviews:?}");
    };
    // GitHub refuses approving your own pull request; the verdict still counts.
    assert_eq!(review.event, ReviewEvent::Comment);
    assert!(review.body.contains("Approved"), "{}", review.body);
    assert_eq!(f.posted(), [(true, head)]);
    let entry =
        f.h.core
            .action_log(20)
            .unwrap()
            .into_iter()
            .find(|entry| entry.kind == "post_agent_review")
            .unwrap();
    assert_eq!(entry.actor, ActorKind::Sync);

    // Nothing new to post on the next pass.
    let _report = f.h.core.sync_pull_requests();
    assert_eq!(f.h.github.reviews.lock().unwrap().len(), 1);

    // A push clears it.
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha = "pushed".to_owned());
    let _report = f.h.core.sync_pull_requests();
    assert_eq!(
        rule(&f).next_action,
        format!("Re-review #{} with the agent", f.number)
    );
}

#[test]
fn resolving_one_finding_keeps_same_text_at_another_line_open() {
    let f = fixture("audit-thread-identity");
    f.enable_github_review_posting();
    let head = f.head();
    let _first = f.review(
        &head,
        &[
            (
                "src/cards.ts",
                4,
                "blocking",
                "Validate this value.",
                "open",
            ),
            (
                "src/cards.ts",
                9,
                "blocking",
                "Validate this value.",
                "open",
            ),
        ],
    );
    let conn = rusqlite::Connection::open(&f.database).unwrap();
    let _anchors = conn
        .execute(
            "UPDATE review_comments SET line_text = CAST(line AS TEXT)",
            [],
        )
        .unwrap();
    let _posted = f.post().unwrap();
    // Moving a thread's line must preserve identity; an unmarked human
    // comment with the same text must never be resolved automatically.
    f.h.github.update_pull_request(f.number, |pr| {
        let mut unrelated = pr.review_threads.first().unwrap().clone();
        unrelated.id = Some("human-thread".to_owned());
        unrelated.body = "**Blocking:** Validate this value.".to_owned();
        pr.review_threads.first_mut().unwrap().line = Some(40);
        pr.review_threads.push(unrelated);
        pr.unresolved_threads += 1;
    });
    let _changed = conn
        .execute(
            "UPDATE review_comments SET status = 'resolved', resolved_by = ?1 WHERE line = 4",
            [f.session.to_string()],
        )
        .unwrap();
    let _second = f.review(&head, &[]);
    let _posted = f.post().unwrap();
    let snapshot = f.h.detail(f.stream).pull_request.unwrap().snapshot;
    assert_eq!(
        snapshot
            .review_threads
            .iter()
            .filter(|thread| !thread.resolved)
            .count(),
        2,
        "the other finding and the human thread must stay open"
    );
    assert!(
        snapshot
            .review_threads
            .iter()
            .find(|thread| thread.line == Some(40))
            .unwrap()
            .resolved
    );
    assert!(
        !snapshot
            .review_threads
            .iter()
            .find(|thread| thread.id.as_deref() == Some("human-thread"))
            .unwrap()
            .resolved
    );
}

fn reopen_with_git_counter(f: &mut Fixture) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let log = f.h.worktrees.path().join("git-invocations.log");
    let bin_dir = f.h.worktrees.path().join("counting-bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let wrapper = bin_dir.join("git");
    let mut core_deps = deps(f.h.github.clone(), f.h.clock.clone(), f.h.worktrees.path());
    let real_git = core_deps.tools.git_path().unwrap().to_path_buf();
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real_git.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path_env = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap());
    let mut wrapped_tools = ToolPaths::from_path_env(&path_env, PathSource::Fallback, None);
    wrapped_tools.isolate_git_config();
    wrapped_tools.gh = None;
    wrapped_tools.codex.clone_from(&core_deps.tools.codex);
    wrapped_tools.claude.clone_from(&core_deps.tools.claude);
    wrapped_tools.agy.clone_from(&core_deps.tools.agy);
    wrapped_tools.pi.clone_from(&core_deps.tools.pi);
    wrapped_tools.tailscale = None;
    core_deps.tools = wrapped_tools;
    tasks::release(&mut f.h);
    f.h.core = Arc::new(Core::open(&f.database, core_deps).unwrap());
    log
}

fn git_invocation_count(log: &Path) -> usize {
    std::fs::read_to_string(log).map_or(0, |s| s.lines().count())
}

#[test]
fn unpushed_local_review_does_not_recheck_git_tree_every_sync_tick() {
    let mut f = fixture("agent-review-unpushed");
    f.enable_github_review_posting();
    let log = reopen_with_git_counter(&mut f);
    let path = PathBuf::from(f.h.environment(f.stream).path);

    // Make a local unpushed commit that changes the tree, then record a
    // completed local review of that unpushed tree.
    std::fs::write(path.join("local-fix.txt"), "unpushed fix\n").unwrap();
    git(&path, &["add", "local-fix.txt"]);
    git(&path, &["commit", "-m", "Local unpushed fix"]);
    let head2 = git_output(&path, &["rev-parse", "HEAD"]);
    let _review = f.review(&head2, &[]);

    // First sync_due checks the tree against head1, sees a mismatch, and waits quietly.
    let first = f.h.core.sync_due();
    assert!(first.errors.is_empty(), "{first:?}");
    assert!(f.h.github.reviews.lock().unwrap().is_empty());
    let first_git_calls = git_invocation_count(&log);
    assert!(
        first_git_calls >= 4,
        "expected first unpushed check to invoke git (got {first_git_calls})"
    );

    // Subsequent 5-second sync_due ticks for the same (review, head1) must not spawn git again.
    std::fs::write(&log, "").unwrap();
    let second = f.h.core.sync_due();
    let third = f.h.core.sync_due();
    assert!(second.errors.is_empty(), "{second:?}");
    assert!(third.errors.is_empty(), "{third:?}");
    assert!(f.h.github.reviews.lock().unwrap().is_empty());
    let idle_git_calls = git_invocation_count(&log);
    assert_eq!(
        idle_git_calls, 0,
        "repeated sync_due ticks for an unpushed review spawned git {idle_git_calls} times"
    );

    // Once the commit is pushed (GitHub head_sha updates to head2), the next sync posts it.
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head2));
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    let posted = f.h.core.sync_due();
    assert!(posted.errors.is_empty(), "{posted:?}");
    assert_eq!(f.h.github.reviews.lock().unwrap().len(), 1);
    assert_eq!(f.posted(), [(true, head2)]);
}

#[test]
fn new_local_review_on_same_head_is_checked_after_earlier_mismatch() {
    let f = fixture("agent-review-new-review-same-head");
    f.enable_github_review_posting();
    let head1 = f.head();
    let path = PathBuf::from(f.h.environment(f.stream).path);

    // First review was taken on a dirty/unpushed tree -> mismatches head1.
    std::fs::write(path.join("unpushed.txt"), "draft\n").unwrap();
    git(&path, &["add", "unpushed.txt"]);
    let _mismatched = f.review(&head1, &[]);
    let first = f.h.core.sync_due();
    assert!(first.errors.is_empty(), "{first:?}");
    assert!(f.h.github.reviews.lock().unwrap().is_empty());

    // Revert the unpushed change and complete a fresh review of head1's actual tree.
    git(&path, &["reset", "--hard", "HEAD"]);
    f.h.clock.advance_millis(1_000);
    let _matching = f.review(&head1, &[]);
    let second = f.h.core.sync_due();
    assert!(second.errors.is_empty(), "{second:?}");
    assert_eq!(f.h.github.reviews.lock().unwrap().len(), 1);
    assert_eq!(f.posted(), [(true, head1)]);
}

/// "Re-review #N with the agent" always has its button: the shipped workflows
/// lead with Re-review once the head moves past the agent's review, and don't
/// offer it while the review still covers the head.
#[test]
fn shipped_workflows_lead_with_re_review_only_once_the_head_moves() {
    use mergetray_core::readiness::RuleId;
    use mergetray_core::workflows::{StreamActionSource, StreamWorkflowAction};
    for name in ["Manual", "Semi-automatic"] {
        let f = fixture(&format!("re-review-button-{}", name.to_lowercase()));
        let workflow_id =
            f.h.core
                .attached_workflows()
                .unwrap()
                .into_iter()
                .find(|workflow| workflow.definition.name == name)
                .unwrap()
                .definition
                .id;
        let _attached =
            f.h.dispatch(Action::AttachWorkflow {
                stream_id: f.stream,
                workflow_id,
            })
            .unwrap();
        let _pass = f.h.core.run_workflows();
        let re_review = || -> Option<StreamWorkflowAction> {
            f.h.detail(f.stream)
                .attached_workflow
                .actions
                .into_iter()
                .find(|action| {
                    matches!(
                        action.source,
                        StreamActionSource::StateAction {
                            state: RuleId::PrAgentReReviewNeeded,
                            ..
                        }
                    )
                })
        };
        assert!(re_review().is_none(), "{name}: nothing reviewed yet");

        let _review = f.review(&f.head(), &[]);
        let _report = f.h.core.sync_pull_requests();
        assert!(
            f.posted().is_empty(),
            "{name}: default must not post to GitHub"
        );
        assert!(
            f.h.github.reviews.lock().unwrap().is_empty(),
            "{name}: default must not submit a GitHub review"
        );
        assert!(re_review().is_none(), "{name}: the review covers the head");

        // Resolving conflicts pushes a merge commit the review hasn't seen.
        f.h.github
            .update_pull_request(f.number, |pr| pr.head_sha = "merge-commit".to_owned());
        let _report = f.h.core.sync_pull_requests();
        assert_eq!(
            f.h.detail(f.stream).summary.readiness.rule,
            RuleId::PrAgentReReviewNeeded,
            "{name}"
        );
        let action = re_review().unwrap_or_else(|| panic!("{name} has no Re-review button"));
        assert_eq!(
            (action.label.as_str(), action.primary, action.unavailable),
            ("Re-review", true, None),
            "{name}"
        );

        // With failing checks too, the fix leads and Re-review stays beside it.
        f.h.github.update_pull_request(f.number, |pr| {
            pr.checks.state = ChecksState::Failing;
        });
        let _report = f.h.core.sync_pull_requests();
        let action = re_review().unwrap_or_else(|| panic!("{name} dropped Re-review"));
        assert!(!action.primary, "{name}");
    }
}

#[test]
fn an_automatic_re_review_waits_until_the_head_moves() {
    use mergetray_core::readiness::RuleId;
    use mergetray_core::workflows::NodeBody;
    let f = fixture("re-review-automatic");
    let mut definition =
        f.h.core
            .attached_workflows()
            .unwrap()
            .into_iter()
            .find(|workflow| workflow.definition.name == "Manual")
            .unwrap()
            .definition;
    for rule in &mut definition.attached.as_mut().unwrap().state_actions {
        if rule.state == RuleId::PrAgentReReviewNeeded {
            rule.automatic = true;
            if let NodeBody::AgentTask { instructions, .. } = &mut rule.node.body {
                "reply reviewed".clone_into(instructions);
            }
        }
    }
    let workflow_id = definition.id;
    f.h.edit_current(definition);
    let revision = f.h.core.workflow(workflow_id).unwrap().workflow.revision;
    let _approved =
        f.h.dispatch(Action::ApproveWorkflow {
            workflow_id,
            revision,
        })
        .unwrap();
    let _review = f.review(&f.head(), &[]);
    let _report = f.h.core.sync_pull_requests();
    let _attached =
        f.h.dispatch(Action::AttachWorkflow {
            stream_id: f.stream,
            workflow_id,
        })
        .unwrap();
    let steps = || {
        let run = f.h.detail(f.stream).attached_workflow.run.unwrap();
        run.steps
            .iter()
            .filter(|step| step.node_id == "pr-agent-re-review")
            .count()
    };
    for _ in 0..3 {
        let _pass = f.h.core.run_workflows();
    }
    assert_eq!(steps(), 0, "the review covers the head");

    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha = "pushed".to_owned());
    let _report = f.h.core.sync_pull_requests();
    assert!(f.h.github.reviews.lock().unwrap().is_empty());
    wait_until("the automatic re-review starts", || {
        let _pass = f.h.core.run_workflows();
        steps() == 1
    });
}

#[test]
fn local_agent_reviews_do_not_post_to_github_by_default_and_satisfy_pr_readiness() {
    use mergetray_core::readiness::RuleId;

    let f = fixture("agent-review-default-off");
    let repo = f.repository();
    assert!(
        !repo.post_agent_reviews_to_github,
        "repositories must default to not posting local agent reviews to GitHub"
    );

    let rule = |f: &Fixture| f.h.detail(f.stream).summary.readiness;
    assert_eq!(rule(&f).rule, RuleId::PrAgentReviewNeeded);

    let head = f.head();
    let _review = f.review(&head, &[]);

    let report = f.h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    let due_report = f.h.core.sync_due();
    assert!(due_report.errors.is_empty(), "{due_report:?}");
    assert!(f.h.github.reviews.lock().unwrap().is_empty());
    assert!(f.posted().is_empty());

    // Direct posting is also refused while disabled for the repository.
    let err = f.post().unwrap_err();
    assert!(
        err.to_string().contains("turned off"),
        "expected disabled message, got {err}"
    );
    let entry = f.h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        ("post_agent_review", ActionStatus::Failed)
    );

    // Local review still satisfies PR readiness without posting to GitHub.
    let readiness = rule(&f);
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (RuleId::PrReviewNotRequested, "Request review on #1")
    );

    // When checks pass and the PR is mergeable, local approval counts.
    f.h.github.update_pull_request(f.number, |pr| {
        pr.checks.state = ChecksState::Passing;
        pr.merge_state = "clean".to_owned();
        pr.review_decision = None;
    });
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    let readiness = rule(&f);
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (
            RuleId::PrReadyToMerge,
            "#1 · agent approved, checks passing"
        )
    );

    // A push past the locally-reviewed head asks for a re-review, still without posting.
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha = "pushed".to_owned());
    let _report = f.h.core.sync_pull_requests();
    let readiness = rule(&f);
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (RuleId::PrAgentReReviewNeeded, "Re-review #1 with the agent")
    );
    assert!(f.h.github.reviews.lock().unwrap().is_empty());
}

#[test]
fn dirty_local_review_committed_and_pushed_satisfies_pr_readiness_without_posting() {
    use mergetray_core::readiness::RuleId;

    let f = fixture("agent-review-dirty-pushed");
    let path = PathBuf::from(f.h.environment(f.stream).path);
    let head1 = f.head();

    // Review uncommitted work (review.head = head1, review.snapshot = dirty tree).
    std::fs::write(path.join("notes.txt"), "ready to ship\n").unwrap();
    git(&path, &["add", "notes.txt"]);
    let _review = f.review(&head1, &[]);

    // Commit and push those exact reviewed changes as head2.
    git(&path, &["commit", "-m", "Add notes"]);
    let head2 = git_output(&path, &["rev-parse", "HEAD"]);
    assert_ne!(head1, head2);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head2));
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();

    let readiness = f.h.detail(f.stream).summary.readiness;
    assert_eq!(
        readiness.rule,
        RuleId::PrReviewNotRequested,
        "committed & pushed reviewed tree should satisfy agent review without asking for re-review"
    );
    assert!(f.h.github.reviews.lock().unwrap().is_empty());

    // Reverting to head1 (whose tree differs from the reviewed snapshot) does not count as reviewed.
    git(&path, &["reset", "--hard", &head1]);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head1));
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    let readiness = f.h.detail(f.stream).summary.readiness;
    assert_eq!(
        readiness.rule,
        RuleId::PrAgentReReviewNeeded,
        "dirty review whose snapshot differs from head1 must not count as covering head1"
    );
}

#[test]
fn enabling_and_disabling_repository_github_review_posting_controls_sync_and_logs_actions() {
    let f = fixture("agent-review-toggle");

    // Non-human actor cannot change the repository setting.
    let refused = f.h.core.dispatch(
        Actor::Sync,
        Action::SetRepositoryPostAgentReviewsToGithub {
            repository_id: f.repository,
            enabled: true,
        },
    );
    assert!(refused.is_err());

    // Unknown repository fails and logs a failed action.
    let missing = f.h.dispatch(Action::SetRepositoryPostAgentReviewsToGithub {
        repository_id: RepositoryId::generate(),
        enabled: true,
    });
    assert!(missing.is_err());
    let failed_entry = f.h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (failed_entry.kind.as_str(), failed_entry.status),
        (
            "set_repository_post_agent_reviews_to_github",
            ActionStatus::Failed
        )
    );

    let head = f.head();
    let _first = f.review(
        &head,
        &[(
            "src/cards.ts",
            4,
            "blocking",
            "Check the balance first.",
            "open",
        )],
    );
    let _report = f.h.core.sync_pull_requests();
    assert!(f.h.github.reviews.lock().unwrap().is_empty());

    // Turning it on persists the flag, logs the action, and lets sync post the review.
    let outcome = f.set_github_review_posting(true).unwrap();
    match outcome {
        ActionOutcome::RepositoryPostAgentReviewsToGithubSaved { repository } => {
            assert!(repository.post_agent_reviews_to_github);
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    let entry = f.h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        (
            "set_repository_post_agent_reviews_to_github",
            ActionStatus::Succeeded
        )
    );

    let report = f.h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(f.h.github.reviews.lock().unwrap().len(), 1);

    // Turning it back off prevents subsequent re-reviews from posting or auto-resolving threads.
    let _disabled = f.set_github_review_posting(false).unwrap();
    assert!(!f.repository().post_agent_reviews_to_github);

    let path = PathBuf::from(f.h.environment(f.stream).path);
    git(&path, &["commit", "--allow-empty", "-m", "Fix finding"]);
    let head2 = git_output(&path, &["rev-parse", "HEAD"]);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head2));
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    f.resolve_locally("Check the balance first.");
    f.h.clock.advance_millis(1_000);
    let _second = f.review(&head2, &[]);

    let report = f.h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        f.h.github.reviews.lock().unwrap().len(),
        1,
        "disabling the repo setting must stop posting later re-reviews"
    );
    let snapshot = f.h.detail(f.stream).pull_request.unwrap().snapshot;
    assert_eq!(
        snapshot.unresolved_threads, 1,
        "disabling the repo setting must stop background sync from resolving threads"
    );
}

#[test]
fn disabling_github_review_posting_does_not_trap_closed_agent_threads_in_rereview_needed() {
    use mergetray_core::readiness::RuleId;

    let f = fixture("agent-review-disabled-closed-thread");
    let _enabled = f.set_github_review_posting(true).unwrap();
    let head = f.head();
    let _first = f.review(
        &head,
        &[(
            "src/cards.ts",
            4,
            "blocking",
            "Check the balance first.",
            "open",
        )],
    );
    let report = f.h.core.sync_pull_requests();
    assert!(report.errors.is_empty(), "{report:?}");
    assert_eq!(
        f.h.detail(f.stream)
            .pull_request
            .unwrap()
            .snapshot
            .unresolved_threads,
        1
    );

    let _disabled = f.set_github_review_posting(false).unwrap();
    f.resolve_locally("Check the balance first.");

    let readiness = f.h.detail(f.stream).summary.readiness;
    assert!(
        !readiness
            .explanation
            .candidates
            .iter()
            .any(|candidate| candidate.rule == RuleId::PrAgentReReviewNeeded),
        "closed agent thread must not ask to re-review for GitHub resolution while posting is off: {readiness:?}"
    );

    // For a pure marker-matched thread (without a linked github_thread_id), disabling
    // posting must also keep the unresolved GitHub thread visible instead of hiding it.
    let conn = rusqlite::Connection::open(&f.database).unwrap();
    let _cleared = conn
        .execute(
            "UPDATE review_comments SET github_thread_id = NULL, github_resolved = NULL WHERE stream_id = ?1",
            rusqlite::params![f.stream],
        )
        .unwrap();
    let readiness = f.h.detail(f.stream).summary.readiness;
    assert_eq!(
        readiness.rule,
        RuleId::PrReviewCommentsOpen,
        "unresolved GitHub thread should stay visible as PrReviewCommentsOpen when posting is off: {readiness:?}"
    );

    let _reenabled = f.set_github_review_posting(true).unwrap();
    let readiness = f.h.detail(f.stream).summary.readiness;
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (
            RuleId::PrAgentReReviewNeeded,
            "Re-review #1 to resolve 1 fixed comment on GitHub"
        )
    );
}

#[test]
fn automatic_re_review_respects_probed_head_trees_for_dirty_local_review() {
    use mergetray_core::readiness::RuleId;
    use mergetray_core::workflows::NodeBody;

    let f = fixture("re-review-automatic-dirty-probed");
    let mut definition =
        f.h.core
            .attached_workflows()
            .unwrap()
            .into_iter()
            .find(|workflow| workflow.definition.name == "Manual")
            .unwrap()
            .definition;
    for rule in &mut definition.attached.as_mut().unwrap().state_actions {
        if rule.state == RuleId::PrAgentReReviewNeeded {
            rule.automatic = true;
            if let NodeBody::AgentTask { instructions, .. } = &mut rule.node.body {
                "reply reviewed".clone_into(instructions);
            }
        }
    }
    let workflow_id = definition.id;
    f.h.edit_current(definition);
    let revision = f.h.core.workflow(workflow_id).unwrap().workflow.revision;
    let _approved =
        f.h.dispatch(Action::ApproveWorkflow {
            workflow_id,
            revision,
        })
        .unwrap();

    let path = PathBuf::from(f.h.environment(f.stream).path);
    let head1 = f.head();

    // Dirty local review at head1, then commit those exact changes as head2 and push.
    std::fs::write(path.join("notes.txt"), "ready to ship\n").unwrap();
    git(&path, &["add", "notes.txt"]);
    let _review = f.review(&head1, &[]);
    git(&path, &["commit", "-m", "Add notes"]);
    let head2 = git_output(&path, &["rev-parse", "HEAD"]);
    assert_ne!(head1, head2);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head2));
    let pull_request_id = f.h.detail(f.stream).pull_request.unwrap().id;
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    // Populate cached git observation for head2.
    assert_eq!(
        f.h.detail(f.stream).summary.readiness.rule,
        RuleId::PrReviewNotRequested
    );

    let _attached =
        f.h.dispatch(Action::AttachWorkflow {
            stream_id: f.stream,
            workflow_id,
        })
        .unwrap();
    let steps = || {
        let run = f.h.detail(f.stream).attached_workflow.run.unwrap();
        run.steps
            .iter()
            .filter(|step| step.node_id == "pr-agent-re-review")
            .count()
    };
    for _ in 0..3 {
        let _pass = f.h.core.run_workflows();
    }
    assert_eq!(
        steps(),
        0,
        "committed & pushed reviewed tree should not start a redundant automatic re-review"
    );

    // Reverting to head1 (whose tree differs from the reviewed dirty snapshot) should trigger re-review.
    git(&path, &["reset", "--hard", &head1]);
    f.h.github
        .update_pull_request(f.number, |pr| pr.head_sha.clone_from(&head1));
    let _refreshed =
        f.h.dispatch(Action::RefreshPullRequest { pull_request_id })
            .unwrap();
    // Refresh cached git observation for head1.
    assert_eq!(
        f.h.detail(f.stream).summary.readiness.rule,
        RuleId::PrAgentReReviewNeeded
    );
    wait_until("automatic re-review starts for mismatched head1", || {
        let _pass = f.h.core.run_workflows();
        steps() == 1
    });
}
