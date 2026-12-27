//! Live checks against the real Antigravity CLI inside MergeTray (`agy acp`).
//! They use your Antigravity sign-in (run `agy acp --login` once) and a few
//! small model turns, so they only run on request:
//! `cargo test -p mergetray-core --test live_antigravity -- --ignored`
//!
//! Antigravity's own default model is used unless
//! `MERGETRAY_LIVE_ANTIGRAVITY_MODEL` names one from its model list.
//! These checks confirm what the fake `agy` assumes: the model and thinking
//! level options, where a command's text arrives in a permission request,
//! which execution modes ACP accepts, and that prompt usage is per turn.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "Test and fixture matches select the variants relevant to each scenario."
)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests should fail loudly on unexpected state"
)]

mod live_support;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::ids::{RepositoryId, SessionId, StreamId};
use mergetray_core::metrics::MetricsQuery;
use mergetray_core::queries::SessionDetail;
use mergetray_core::sessions::{
    ApprovalDecision, ApprovalKind, ApprovalLevel, ApprovalStatus, ExecutionPolicy, Session,
    SessionProvider, SessionState,
};
use mergetray_core::signals::AgentSignals;
use mergetray_core::time::SystemClock;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::{Core, CoreDeps};

use live_support::{NoGitHub, make_clone};

fn setup(root: &Path) -> (Core, RepositoryId) {
    let clone = make_clone(root);
    let deps = CoreDeps {
        github: Arc::new(NoGitHub),
        clock: Arc::new(SystemClock),
        signals: Some(AgentSignals {
            socket: root.join("signals.control.sock"),
            forwarder: env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
            hook: Vec::new(),
        }),
        ..CoreDeps::system(ToolPaths::resolve(), root.join("worktrees"))
    };
    assert!(
        deps.tools.agy.is_some(),
        "agy not found on the login shell PATH"
    );
    let core = Core::open(&root.join("db.sqlite"), deps).unwrap();
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: clone.to_str().unwrap().to_owned(),
            },
        )
        .unwrap()
    else {
        panic!("expected a repository");
    };
    let _trusted = core
        .dispatch(
            Actor::Human,
            Action::SetRepositoryAgentConfigTrust {
                repository_id: repository.id,
                trusted: true,
            },
        )
        .unwrap();
    (core, repository.id)
}

fn stream(core: &Core, repository_id: RepositoryId, title: &str) -> StreamId {
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: title.to_owned(),
                intent: "Verify MergeTray can follow Antigravity through ACP.".to_owned(),
                repository_id: Some(repository_id),
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected a stream");
    };
    stream.id
}

fn start_session(
    core: &Core,
    stream_id: StreamId,
    prompt: &str,
    approval_level: Option<ApprovalLevel>,
) -> Result<Session, mergetray_core::error::CoreError> {
    match core.dispatch(
        Actor::Human,
        Action::StartSession {
            approval_level,
            execution_policy: ExecutionPolicy::Ordinary,
            provider: SessionProvider::Antigravity,
            stream_id,
            prompt: prompt.to_owned(),
            spoken: false,
            files: Vec::new(),
            model: std::env::var("MERGETRAY_LIVE_ANTIGRAVITY_MODEL").ok(),
            effort: None,
        },
    )? {
        ActionOutcome::SessionStarted { session, .. } => Ok(*session),
        other => panic!("unexpected outcome {other:?}"),
    }
}

fn wait_for(
    core: &Core,
    session_id: SessionId,
    what: &str,
    done: impl Fn(&SessionDetail) -> bool,
) -> SessionDetail {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let detail = core.session_detail(session_id).unwrap();
        if done(&detail) {
            return detail;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?} {:?}",
            detail.summary.session.state,
            detail.summary.session.state_detail
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn turns(count: usize) -> impl Fn(&SessionDetail) -> bool {
    move |detail| !detail.summary.session.state.is_active() && detail.turns.len() == count
}

fn follow_up(core: &Core, session_id: SessionId, text: &str) {
    let _sent = core
        .dispatch(
            Actor::Human,
            Action::SendFollowUp {
                approval_level: None,
                session_id,
                text: text.to_owned(),
                spoken: false,
                files: Vec::new(),
                model: None,
                effort: None,
            },
        )
        .unwrap();
}

#[test]
#[ignore = "uses the real Antigravity CLI (no model turn)"]
fn antigravity_lists_its_models_and_thinking_levels() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, _repository) = setup(&root);
    let models = core.list_models(SessionProvider::Antigravity).unwrap();
    assert!(!models.is_empty(), "Antigravity lists the account's models");
    assert_eq!(
        models.iter().filter(|model| model.is_default).count(),
        1,
        "{models:?}"
    );
    assert!(
        models.iter().all(|model| !model.efforts.is_empty()),
        "each model has thinking levels: {models:?}"
    );
    core.shutdown();
}

#[test]
#[ignore = "uses the real Antigravity CLI and model turns"]
fn antigravity_runs_inside_mergetray_over_acp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, repository) = setup(&root);
    let stream_id = stream(&core, repository, "Live Antigravity check");
    let session = start_session(&core, stream_id, "Reply with exactly: live ok", None).unwrap();
    let first = wait_for(&core, session.id, "the first turn", turns(1));
    assert_eq!(
        first.summary.session.state,
        SessionState::Idle,
        "{:?}",
        first.summary.session.state_detail
    );
    let answer = first.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("live ok"), "last message: {answer:?}");
    assert!(
        first.summary.session.model.is_some(),
        "the runtime reports its model"
    );
    let metrics = core
        .metrics(&MetricsQuery {
            days: 7,
            repository_id: None,
            utc_offset_minutes: 0,
            grain: None,
        })
        .unwrap();
    assert!(
        metrics.current.tokens.input > 0 && metrics.current.tokens.output > 0,
        "ACP prompt usage is recorded in metrics: {:?}",
        metrics.current.tokens
    );

    // A shell command asks first, and the card shows the command itself.
    follow_up(
        &core,
        session.id,
        "Run the shell command `ls -a` in the working folder, then reply with exactly: listed",
    );
    let waiting = wait_for(&core, session.id, "the approval request", |detail| {
        detail.summary.session.state == SessionState::WaitingForApproval
    });
    let approval = waiting
        .approvals
        .iter()
        .find(|approval| approval.status == ApprovalStatus::Pending)
        .unwrap();
    assert_eq!(
        approval.kind,
        ApprovalKind::Command,
        "{:?}",
        approval.request
    );
    let command = approval.request.command.clone().unwrap_or_default();
    assert!(command.contains("ls"), "{:?}", approval.request);
    let _approved = core
        .dispatch(
            Actor::Human,
            Action::ResolveApproval {
                approval_id: approval.id,
                decision: ApprovalDecision::Accept,
            },
        )
        .unwrap();
    let second = wait_for(&core, session.id, "the second turn", turns(2));
    assert_eq!(
        second.summary.session.state,
        SessionState::Idle,
        "{:?}",
        second.summary.session.state_detail
    );

    // Ending stops `agy`; a follow-up resumes the same conversation.
    let _ended = core
        .dispatch(
            Actor::Human,
            Action::EndSession {
                session_id: session.id,
            },
        )
        .unwrap();
    follow_up(
        &core,
        session.id,
        "What exact phrase did you reply with first? Reply with only that phrase.",
    );
    let third = wait_for(&core, session.id, "the resumed turn", turns(3));
    assert_eq!(
        third.summary.session.state,
        SessionState::Idle,
        "{:?}",
        third.summary.session.state_detail
    );
    assert_eq!(
        third.summary.session.provider_thread_id,
        first.summary.session.provider_thread_id
    );
    let answer = third.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("live ok"), "remembers: {answer:?}");
    core.shutdown();
}

/// `PromptResponse.usage` must be one turn's usage. Running totals would
/// charge every earlier turn again, and the second of two tiny turns would
/// cost about twice the first.
#[test]
#[ignore = "uses the real Antigravity CLI and model turns"]
fn antigravity_reports_usage_per_turn() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, repository) = setup(&root);
    let stream_id = stream(&core, repository, "Live Antigravity usage");
    let session = start_session(&core, stream_id, "Reply with exactly: one", None).unwrap();
    let _first = wait_for(&core, session.id, "the first turn", turns(1));
    follow_up(&core, session.id, "Reply with exactly: two");
    let second = wait_for(&core, session.id, "the second turn", turns(2));
    assert_eq!(
        second.summary.session.state,
        SessionState::Idle,
        "{:?}",
        second.summary.session.state_detail
    );
    core.shutdown();

    let conn = rusqlite::Connection::open(root.join("db.sqlite")).unwrap();
    let mut statement = conn
        .prepare(
            "SELECT SUM(u.input_tokens), SUM(u.cached_input_tokens), SUM(u.output_tokens)
             FROM session_usage u JOIN session_turns t
               ON t.session_id = u.session_id AND t.turn_id = u.turn_id
             WHERE u.session_id = ?1 GROUP BY u.turn_id ORDER BY MIN(t.started_at)",
        )
        .unwrap();
    let usage: Vec<(i64, i64, i64)> = statement
        .query_map(rusqlite::params![session.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let [
        (first_input, first_cached, _),
        (second_input, second_cached, _),
    ] = *usage.as_slice()
    else {
        panic!("usage for each turn: {usage:?}");
    };
    assert!(
        first_cached <= first_input && second_cached <= second_input,
        "input includes cached input once: {usage:?}"
    );
    assert!(
        second_input.saturating_mul(2) < first_input.saturating_mul(3),
        "a second tiny turn costs about what the first did, not their sum: {usage:?}"
    );
}

/// Each approval level MergeTray offers must be one ACP can set.
#[test]
#[ignore = "uses the real Antigravity CLI and model turns"]
fn antigravity_accepts_each_offered_mode() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (core, repository) = setup(&root);
    for (title, level) in [
        ("Live accept edits", ApprovalLevel::AntigravityAcceptEdits),
        ("Live plan", ApprovalLevel::AntigravityPlan),
    ] {
        let stream_id = stream(&core, repository, title);
        let session = start_session(&core, stream_id, "Reply with exactly: mode ok", Some(level))
            .unwrap_or_else(|error| panic!("{level:?}: {error}"));
        let done = wait_for(&core, session.id, title, turns(1));
        assert_eq!(
            done.summary.session.state,
            SessionState::Idle,
            "{level:?}: {:?}",
            done.summary.session.state_detail
        );
    }
    core.shutdown();
}

/// Automatic (`WorktreeOnly`) Antigravity sessions run in ACP `auto` mode and
/// allow MergeTray's own MCP tools unattended without prompting the person.
#[test]
#[ignore = "uses the real Antigravity CLI and model turns"]
fn antigravity_worktree_only_allows_mergetray_mcp_tools() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let clone = make_clone(&root);
    let deps = CoreDeps {
        github: Arc::new(NoGitHub),
        clock: Arc::new(SystemClock),
        signals: Some(AgentSignals {
            socket: root.join("db.control.sock"),
            forwarder: env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
            hook: Vec::new(),
        }),
        ..CoreDeps::system(ToolPaths::resolve(), root.join("worktrees"))
    };
    assert!(
        deps.tools.agy.is_some(),
        "agy not found on the login shell PATH"
    );
    let mut runtime =
        mergetray_core::runtime::Runtime::start(&root.join("db.sqlite"), deps, 0).unwrap();
    let core = Arc::clone(runtime.core());
    let ActionOutcome::RepositoryRegistered { repository } = core
        .dispatch(
            Actor::Human,
            Action::RegisterRepository {
                path: clone.to_str().unwrap().to_owned(),
            },
        )
        .unwrap()
    else {
        panic!("expected a repository");
    };
    let _trusted = core
        .dispatch(
            Actor::Human,
            Action::SetRepositoryAgentConfigTrust {
                repository_id: repository.id,
                trusted: true,
            },
        )
        .unwrap();
    let stream_id = stream(&core, repository.id, "Live automatic MCP");
    let ActionOutcome::SessionStarted { session, .. } = core
        .dispatch(
            Actor::Human,
            Action::StartSession {
                approval_level: None,
                execution_policy: ExecutionPolicy::WorktreeOnly,
                provider: SessionProvider::Antigravity,
                stream_id,
                prompt: "Call the MergeTray list_review_comments MCP tool, then reply with exactly: mcp ok"
                    .to_owned(),
                spoken: false,
                files: Vec::new(),
                model: std::env::var("MERGETRAY_LIVE_ANTIGRAVITY_MODEL").ok(),
                effort: None,
            },
        )
        .unwrap()
    else {
        panic!("expected a session");
    };
    let done = wait_for(&core, session.id, "automatic MCP turn", turns(1));
    assert_eq!(
        done.summary.session.state,
        SessionState::Idle,
        "{:?}",
        done.summary.session.state_detail
    );
    assert!(
        done.approvals.is_empty(),
        "automatic MCP calls should not prompt: {:?}",
        done.approvals
    );
    assert!(
        done.items.iter().any(|record| matches!(
            &record.item,
            mergetray_core::sessions::SessionItem::ToolCall {
                name,
                status: mergetray_core::sessions::ItemStatus::Completed,
                ..
            } if name == "mcp_mergetray_list_review_comments"
        )),
        "expected completed mcp_mergetray_list_review_comments call: {:?}",
        done.items
    );
    let answer = done.summary.last_message.clone().unwrap_or_default();
    assert!(answer.contains("mcp ok"), "last message: {answer:?}");
    runtime.shutdown();
}
