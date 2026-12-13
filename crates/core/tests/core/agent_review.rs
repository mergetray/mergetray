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
    stream: StreamId,
    number: u32,
    session: SessionId,
}

fn fixture(name: &str) -> Fixture {
    let mut h = harness();
    let database = h.worktrees.path().join("agent-review.sqlite");
    tasks::reopen(&mut h, &database);
    let fixture = h.register_clone(name);
    let stream = h.create("Gift cards", Some(fixture.repository), None);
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
        stream,
        number,
        session: SessionId::generate(),
    }
}

impl Fixture {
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
    let rule = |f: &Fixture| f.h.detail(f.stream).summary.readiness;
    assert_eq!(rule(&f).rule, RuleId::PrAgentReviewNeeded);
    let head = f.head();
    let _review = f.review(&head, &[]);

    let _report = f.h.core.sync_pull_requests();
    // Its approval counts while the head it reviewed is the head.
    let readiness = rule(&f);
    assert_eq!(
        (readiness.rule, readiness.next_action.as_str()),
        (
            RuleId::PrReadyToMerge,
            "#1 · agent approved, checks passing"
        )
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
