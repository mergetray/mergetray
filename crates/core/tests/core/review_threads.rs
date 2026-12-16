//! Review threads on the stream's pull request, kept or resolved one at a
//! time, and an agent addressing only the kept ones.

use mergetray_core::actions::ActionStatus;
use mergetray_core::ids::PullRequestId;
use mergetray_core::pulls::ReviewThread;
use mergetray_core::sessions::{SessionProvider, SessionState};

use super::*;

/// A pull request with three threads from a bot: two open, one resolved.
fn threaded(name: &str) -> (Harness, CloneFixture, StreamId, PullRequestId) {
    let h = harness();
    let fixture = h.register_clone(name);
    let stream = h.create("Threads", Some(fixture.repository), None);
    let pr = h.open_pr(stream, "Threads").unwrap();
    h.github
        .update_pull_request(pr.snapshot.number, |snapshot| {
            snapshot.unresolved_threads = 2;
            snapshot.review_threads = [
                ("PRRT_a", false, "Guard against a null balance."),
                ("PRRT_b", false, "Consider renaming `x`."),
                ("PRRT_c", true, "Typo in the comment."),
            ]
            .into_iter()
            .map(|(id, resolved, body)| ReviewThread {
                id: Some(id.to_owned()),
                resolved,
                outdated: false,
                path: Some("src/cards.ts".to_owned()),
                line: Some(12),
                side: None,
                author: Some("coderabbitai".to_owned()),
                body: body.to_owned(),
                url: Some(format!("https://github.com/acme/widgets/pull/1#{id}")),
                created_at: "2026-09-01T00:00:00Z".to_owned(),
                comments: 1,
                thread_comments: Vec::new(),
                comments_complete: true,
                review_id: None,
                diff_hunk: String::new(),
            })
            .collect();
        });
    let _refreshed = h
        .dispatch(Action::RefreshPullRequest {
            pull_request_id: pr.id,
        })
        .unwrap();
    (h, fixture, stream, pr.id)
}

fn open_threads(h: &Harness, stream: StreamId) -> Vec<String> {
    h.detail(stream)
        .pull_request
        .unwrap()
        .snapshot
        .review_threads
        .into_iter()
        .filter(|thread| !thread.resolved)
        .filter_map(|thread| thread.id)
        .collect()
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

#[test]
fn resolving_picked_threads_leaves_the_others_open() {
    let (h, _fixture, stream, _) = threaded("threads-resolve");

    let _resolved = h
        .dispatch(Action::ResolveReviewThreads {
            stream_id: stream,
            thread_ids: ids(&["PRRT_b"]),
        })
        .unwrap();
    assert_eq!(open_threads(&h, stream), ["PRRT_a"]);
    let entry = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        ("resolve_review_threads", ActionStatus::Succeeded)
    );

    // Already resolved, unknown, or none at all: refused, and nothing changes.
    for refused in [ids(&["PRRT_c"]), ids(&["PRRT_a", "PRRT_zzz"]), Vec::new()] {
        assert!(
            h.dispatch(Action::ResolveReviewThreads {
                stream_id: stream,
                thread_ids: refused,
            })
            .is_err()
        );
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
    }
    assert_eq!(open_threads(&h, stream), ["PRRT_a"]);
}

#[test]
fn addressing_kept_threads_tells_the_agent_only_about_those() {
    let (h, _fixture, stream, _) = threaded("threads-address");

    // Editing the shared Address review node applies to AddressPullRequestComments too,
    // even when prompt metadata is None and another AddressReview node exists.
    let shared = h
        .core
        .shared_nodes()
        .unwrap()
        .into_iter()
        .find(|view| view.node.settings.name == "Address review")
        .unwrap()
        .node;
    let mut decoy = shared.settings.clone();
    decoy.name = "Unused Address review decoy".to_owned();
    decoy.instructions = "Wrong decoy #{{pr_number}}".to_owned();
    let _decoy = h
        .dispatch(Action::SaveSharedNode {
            node_id: None,
            expected_revision: None,
            settings: decoy,
        })
        .unwrap();
    let mut updated = shared.settings.clone();
    updated.instructions = "Custom address #{{pr_number}} ({{pr_url}})".to_owned();
    let _saved = h
        .dispatch(Action::SaveSharedNode {
            node_id: Some(shared.id),
            expected_revision: Some(shared.revision),
            settings: updated,
        })
        .unwrap();

    let started = h
        .dispatch(Action::AddressPullRequestComments {
            stream_id: stream,
            thread_ids: ids(&["PRRT_a"]),
            provider: Some(SessionProvider::Codex),
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = started else {
        panic!("expected a session, got {started:?}");
    };
    let detail = h.wait_for_state(session.id, SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .find_map(|record| match &record.item {
            mergetray_core::sessions::SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        prompt.contains("Custom address #1 (https://github.com/acme/widgets/pull/1)"),
        "{prompt}"
    );
    assert!(!prompt.contains("{{pr_number}}"), "{prompt}");
    assert!(!prompt.contains("Wrong decoy"), "{prompt}");
    assert!(prompt.contains("Guard against a null balance."), "{prompt}");
    assert!(prompt.contains("src/cards.ts:12"), "{prompt}");
    assert!(!prompt.contains("Consider renaming"), "{prompt}");
    assert!(!prompt.contains("Typo in the comment."), "{prompt}");
    assert_eq!(
        session
            .task
            .as_ref()
            .map(mergetray_core::prompts::AgentTask::kind),
        Some(mergetray_core::prompts::AgentTaskKind::AddressReview)
    );

    // A resolved or unknown thread can't be addressed.
    for refused in [ids(&["PRRT_c"]), ids(&["PRRT_zzz"]), Vec::new()] {
        assert!(
            h.dispatch(Action::AddressPullRequestComments {
                stream_id: stream,
                thread_ids: refused,
                provider: Some(SessionProvider::Codex),
            })
            .is_err()
        );
        let entry = h.core.action_log(1).unwrap().remove(0);
        assert_eq!(
            (entry.kind.as_str(), entry.status),
            ("address_pull_request_comments", ActionStatus::Failed)
        );
    }
}
